use crate::cli::common::{CliError, print_verbose};
use crate::{MantaClient, DirectoryEntry, DirectoryEntryType};
use super::FileInfo;
use urlencoding;

pub struct RemoteScanner {
    calculate_md5: bool,
    verbose: bool,
}

impl RemoteScanner {
    pub fn new(calculate_md5: bool, verbose: bool) -> Self {
        Self {
            calculate_md5,
            verbose,
        }
    }

    pub async fn scan(&self, client: &MantaClient, base_path: &str) -> Result<Vec<FileInfo>, CliError> {
        let account = client.user().await;
        let mut all_files = Vec::new();
        
        // Recursively scan the directory
        self.scan_directory(client, &account, base_path, "", &mut all_files).await?;
        
        Ok(all_files)
    }

    async fn scan_directory(
        &self,
        client: &MantaClient,
        account: &str,
        base_path: &str,
        relative_path: &str,
        files: &mut Vec<FileInfo>,
    ) -> Result<(), CliError> {
        let scan_path = if relative_path.is_empty() {
            base_path.to_string()
        } else {
            format!("{}/{}", base_path.trim_end_matches('/'), relative_path)
        };
        
        print_verbose(self.verbose, &format!("Scanning remote directory: {}", scan_path));
        
        // Build API path for listing
        let path_parts: Vec<&str> = scan_path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 2 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }
        
        let api_path = if path_parts.len() > 2 {
            let subpath = path_parts[2..].join("/");
            format!("/{}/stor/{}", urlencoding::encode(account), subpath)
        } else {
            format!("/{}/stor", urlencoding::encode(account))
        };
        
        // List directory contents
        let url_params = vec!["limit=1000".to_string()];
        let full_path = format!("{}?{}", api_path, url_params.join("&"));
        
        let response = client.authenticated_request("GET", &full_path).await?
            .send().await.map_err(|e| {
                CliError::Api(format!("Failed to list directory: {}", e))
            })?;

        // Handle 404 - directory doesn't exist, return empty list
        if response.status().as_u16() == 404 {
            print_verbose(self.verbose, &format!("Directory does not exist (404): {}", scan_path));
            return Ok(());
        }

        let response_text = response.text().await.map_err(|e| {
            CliError::Api(format!("Failed to read response: {}", e))
        })?;
        
        // Parse JSON Lines response
        for line in response_text.lines() {
            if !line.trim().is_empty() {
                // Check if this is an error response
                if line.contains("\"code\":") && line.contains("ResourceNotFound") {
                    print_verbose(self.verbose, &format!("Directory does not exist: {}", scan_path));
                    return Ok(());
                }
                
                let entry: DirectoryEntry = serde_json::from_str(line).map_err(|e| {
                    CliError::Api(format!("Failed to parse directory entry: {}\nLine: {}", e, line))
                })?;
                
                let file_relative_path = if relative_path.is_empty() {
                    entry.name.clone()
                } else {
                    format!("{}/{}", relative_path, entry.name)
                };
                
                match entry.type_ {
                    DirectoryEntryType::Directory => {
                        // Add directory entry
                        files.push(FileInfo {
                            path: file_relative_path.clone(),
                            size: 0,
                            modified: entry.mtime,
                            md5: None,
                            is_directory: true,
                        });
                        
                        // Recursively scan subdirectory
                        Box::pin(self.scan_directory(
                            client,
                            account,
                            base_path,
                            &file_relative_path,
                            files
                        )).await?;
                    }
                    DirectoryEntryType::Object => {
                        let mut file_info = FileInfo {
                            path: file_relative_path,
                            size: entry.size.unwrap_or(0) as u64,
                            modified: entry.mtime,
                            md5: None,
                            is_directory: false,
                        };
                        
                        if self.calculate_md5 {
                            // For MD5, we'd need to make a HEAD request to get the Content-MD5 header
                            file_info.md5 = self.get_object_md5(client, account, &scan_path, &entry.name).await.ok();
                        }
                        
                        files.push(file_info);
                    }
                }
            }
        }
        
        Ok(())
    }

    async fn get_object_md5(&self, client: &MantaClient, account: &str, base_path: &str, name: &str) -> Result<String, CliError> {
        let full_path = format!("{}/{}", base_path.trim_end_matches('/'), name);
        let path_parts: Vec<&str> = full_path.trim_start_matches('/').split('/').collect();
        
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }
        
        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);
        
        // Make HEAD request to get metadata
        let response = client.authenticated_request("HEAD", &api_path).await?
            .send().await.map_err(|e| {
                CliError::Api(format!("Failed to get object metadata: {}", e))
            })?;
        
        response.headers()
            .get("content-md5")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string())
            .ok_or_else(|| CliError::Api("No Content-MD5 header found".to_string()))
    }
}