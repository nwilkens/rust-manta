use clap::Parser;
use urlencoding;

use crate::cli::common::{CommonOptions, CliError, PathUtils, print_error, print_verbose};
use crate::MantaClient;

#[derive(Parser, Debug)]
#[command(name = "mmkdir")]
#[command(about = "Create directories in Manta")]
pub struct MkdirCommand {
    #[command(flatten)]
    pub common: CommonOptions,

    /// Create parent directories as needed
    #[clap(long, short = 'p')]
    pub parents: bool,

    /// Set directory permissions (mode - not implemented in this version)
    #[clap(long, short = 'm')]
    pub mode: Option<String>,

    /// Verbose output - show each directory created
    #[clap(long)]
    pub verbose_mkdir: bool,

    /// Manta directory paths to create
    #[clap(required = true)]
    pub paths: Vec<String>,
}

impl MkdirCommand {
    pub async fn execute(&self) -> Result<(), CliError> {
        self.common.configure_colors();

        let client = self.common.create_client().await?;
        let account = client.user().await;

        // Process each path
        for path in &self.paths {
            if let Err(e) = self.create_directory(&client, &account, path).await {
                print_error(&format!("Failed to create directory {}: {}", path, e));
                continue;
            }
        }

        Ok(())
    }

    async fn create_directory(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        let normalized_path = PathUtils::normalize_path(path, account)?;
        
        // Ensure path ends with / to indicate it's a directory
        let dir_path = if normalized_path.ends_with('/') {
            normalized_path
        } else {
            format!("{}/", normalized_path)
        };

        print_verbose(self.common.verbose || self.verbose_mkdir, &format!("Creating directory: {}", dir_path));

        if self.parents {
            self.create_directory_recursive(client, account, &dir_path).await
        } else {
            self.create_single_directory(client, account, &dir_path).await
        }
    }

    async fn create_directory_recursive(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        // Create parent directories first
        if let Some(parent) = PathUtils::parent_path(path) {
            if parent != format!("/{}/stor", account) && parent != "/" {
                Box::pin(self.create_directory_recursive(client, account, &format!("{}/", parent))).await?;
            }
        }

        // Create this directory
        self.create_single_directory(client, account, path).await
    }

    async fn create_single_directory(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        // Extract directory path for API call
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta directory path format".to_string()));
        }

        let dir_path = path_parts[2..path_parts.len()-1].join("/"); // Remove empty last part from trailing /
        let api_path = if dir_path.is_empty() {
            format!("/{}/stor", urlencoding::encode(account))
        } else {
            format!("/{}/stor/{}", urlencoding::encode(account), dir_path)
        };
        
        print_verbose(self.common.verbose, &format!("Using API path: {}", api_path));

        // Check if directory already exists first
        match self.check_directory_exists(client, &api_path).await {
            Ok(true) => {
                if !self.parents {
                    return Err(CliError::Path(format!("Directory already exists: {}", path)));
                } else {
                    // With -p flag, don't error if directory exists
                    print_verbose(self.common.verbose || self.verbose_mkdir, &format!("Directory already exists: {}", path));
                    return Ok(());
                }
            }
            Ok(false) => {
                // Directory doesn't exist, continue to create
            }
            Err(_) => {
                // Error checking (might be parent doesn't exist), continue to create attempt
            }
        }

        // Create the directory using authenticated PUT request
        let request = client.authenticated_request("PUT", &api_path).await?
            .header("content-type", "application/json; type=directory")
            .header("content-length", "0");

        let response = request.send().await.map_err(|e| {
            let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
            match status_code {
                409 => {
                    if self.parents {
                        CliError::Path("Parent directory does not exist".to_string())
                    } else {
                        CliError::Path("Parent directory does not exist (use -p/--parents to create)".to_string())
                    }
                }
                403 => CliError::Api("HTTP 403: Access forbidden - check path and permissions".to_string()),
                _ => CliError::Api(format!("Failed to create directory: HTTP {}: {}", status_code, e)),
            }
        })?;

        if response.status().is_success() {
            if self.verbose_mkdir || self.common.verbose {
                println!("Created directory: {}", path);
            }
        } else {
            return Err(CliError::Api(format!("Failed to create directory: HTTP {}", response.status())));
        }

        Ok(())
    }

    async fn check_directory_exists(&self, client: &MantaClient, api_path: &str) -> Result<bool, CliError> {
        // Try to make a HEAD request to see if directory exists
        let request = client.authenticated_request("HEAD", api_path).await?;
        
        match request.send().await {
            Ok(response) => {
                if response.status().is_success() {
                    // Check if it's a directory by looking at content-type
                    if let Some(content_type) = response.headers().get("content-type") {
                        if let Ok(ct_str) = content_type.to_str() {
                            return Ok(ct_str.contains("type=directory"));
                        }
                    }
                    // If no content-type header, assume it exists but might be a file
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            Err(_) => Ok(false), // Assume doesn't exist if HEAD request fails
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mkdir_command_parsing() {
        let cmd = MkdirCommand::try_parse_from(vec!["mmkdir", "/test/stor/newdir"]).unwrap();
        assert_eq!(cmd.paths, vec!["/test/stor/newdir"]);
        assert!(!cmd.parents);
        assert!(!cmd.verbose_mkdir);
    }

    #[test]
    fn test_mkdir_command_with_parents() {
        let cmd = MkdirCommand::try_parse_from(vec!["mmkdir", "-p", "/test/stor/deep/nested/dir"]).unwrap();
        assert!(cmd.parents);
    }

    #[test]
    fn test_mkdir_command_verbose() {
        let cmd = MkdirCommand::try_parse_from(vec!["mmkdir", "--verbose-mkdir", "/test/stor/dir"]).unwrap();
        assert!(cmd.verbose_mkdir);
    }

    #[test]
    fn test_mkdir_command_multiple_paths() {
        let cmd = MkdirCommand::try_parse_from(vec!["mmkdir", "/test/stor/dir1", "/test/stor/dir2"]).unwrap();
        assert_eq!(cmd.paths, vec!["/test/stor/dir1", "/test/stor/dir2"]);
    }

    #[test]
    fn test_mkdir_command_mode() {
        let cmd = MkdirCommand::try_parse_from(vec!["mmkdir", "-m", "755", "/test/stor/dir"]).unwrap();
        assert_eq!(cmd.mode.as_deref(), Some("755"));
    }
}