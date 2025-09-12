use clap::Parser;
use std::fs;
use std::path::Path;
use tokio::fs::File;
use tokio::io::AsyncReadExt;
use urlencoding;

use crate::cli::common::{CommonOptions, CliError, PathUtils, print_verbose};
use crate::MantaClient;

#[derive(Parser, Debug)]
#[command(name = "mput")]
#[command(about = "Upload files to Manta")]
pub struct PutCommand {
    #[command(flatten)]
    pub common: CommonOptions,

    /// Local file to upload
    #[clap(long, short = 'f')]
    pub file: Option<String>,

    /// Create parent directories as needed
    #[clap(long, short = 'p')]
    pub parents: bool,

    /// Calculate MD5 and then upload (requires -f/--file)
    #[clap(long, short = 'm')]
    pub md5: bool,

    /// Number of copies to make
    #[clap(long, short = 'c', default_value = "2")]
    pub copies: u32,

    /// HTTP headers to include (format: key:value)
    #[clap(long, short = 'H', action = clap::ArgAction::Append)]
    pub header: Vec<String>,

    /// Role tags to apply to the created object
    #[clap(long, value_delimiter = ',')]
    pub role_tag: Vec<String>,

    /// Disable the progress bar
    #[clap(long, short = 'q')]
    pub quiet: bool,

    /// Force the progress bar to draw, even when stderr redirected
    #[clap(long)]
    pub progress: bool,

    /// Manta path where to upload the file(s)
    #[clap(required = true)]
    pub path: Vec<String>,
}

impl PutCommand {
    pub async fn execute(&self) -> Result<(), CliError> {
        self.common.configure_colors();
        
        let client = self.common.create_client().await?;
        let account = client.user().await;

        // Validate arguments
        if self.md5 && self.file.is_none() {
            return Err(CliError::Path("--md5 requires --file option".to_string()));
        }

        if self.path.len() > 1 && self.file.is_some() {
            return Err(CliError::Path("Cannot specify multiple paths with --file option".to_string()));
        }

        // Process each path
        for path in &self.path {
            if let Some(file_path) = &self.file {
                // Upload from specific file
                self.upload_file(&client, &account, file_path, path).await?;
            } else {
                // Upload from stdin or current path logic
                self.upload_from_stdin(&client, &account, path).await?;
            }
        }

        Ok(())
    }

    async fn upload_file(&self, client: &MantaClient, account: &str, local_file: &str, manta_path: &str) -> Result<(), CliError> {
        let local_path = Path::new(local_file);
        
        if !local_path.exists() {
            return Err(CliError::Path(format!("Local file does not exist: {}", local_file)));
        }

        if !local_path.is_file() {
            return Err(CliError::Path(format!("Path is not a file: {}", local_file)));
        }

        // Read file content
        let mut file = File::open(local_path).await.map_err(CliError::Io)?;
        let mut contents = Vec::new();
        file.read_to_end(&mut contents).await.map_err(CliError::Io)?;

        print_verbose(self.common.verbose, &format!("Read {} bytes from {}", contents.len(), local_file));

        // Calculate MD5 if requested
        let content_md5 = if self.md5 {
            use md5::{Md5, Digest};
            use base64::Engine as _;
            let mut hasher = Md5::new();
            hasher.update(&contents);
            let result = hasher.finalize();
            Some(base64::engine::general_purpose::STANDARD.encode(result))
        } else {
            None
        };

        // Determine content type
        let content_type = self.determine_content_type(local_path, &contents);
        
        // Normalize the Manta path
        let normalized_path = PathUtils::normalize_path(manta_path, account)?;
        print_verbose(self.common.verbose, &format!("Normalized Manta path: {}", normalized_path));

        // Create parent directories if requested
        if self.parents {
            self.create_parent_dirs(client, account, &normalized_path).await?;
        }

        // Build the API path for upload
        let path_parts: Vec<&str> = normalized_path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }
        
        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);
        
        print_verbose(self.common.verbose, &format!("Uploading to API path: {}", api_path));

        // Prepare request body
        let body = reqwest::Body::from(contents);

        // Execute the upload
        let mut request = client.authenticated_request("PUT", &api_path).await?;
        
        // Add content-type header
        request = request.header("content-type", &content_type);
        
        // Add content-length header
        let file_size = fs::metadata(local_path).map_err(CliError::Io)?.len();
        request = request.header("content-length", file_size.to_string());

        // Add MD5 header if calculated
        if let Some(md5) = content_md5 {
            request = request.header("content-md5", md5);
            print_verbose(self.common.verbose, "Added Content-MD5 header");
        }

        // Add custom headers
        for header in &self.header {
            if let Some((key, value)) = header.split_once(':') {
                request = request.header(key.trim(), value.trim());
                print_verbose(self.common.verbose, &format!("Added custom header: {}: {}", key.trim(), value.trim()));
            } else {
                return Err(CliError::Path(format!("Invalid header format '{}', expected 'key:value'", header)));
            }
        }

        // Add durability header for copies
        if self.copies != 2 {
            request = request.header("durability-level", self.copies.to_string());
            print_verbose(self.common.verbose, &format!("Set durability level: {}", self.copies));
        }

        // Set request body
        request = request.body(body);

        // Send the request
        let response = request.send().await.map_err(|e| {
            print_verbose(self.common.verbose, &format!("Upload error: {}", e));
            let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
            match status_code {
                404 => CliError::NotFound,
                409 => CliError::Path("Parent directory does not exist (use -p/--parents to create)".to_string()),
                _ => CliError::Api(format!("Upload failed: HTTP {}: {}", status_code, e)),
            }
        })?;

        print_verbose(self.common.verbose, &format!("Upload successful: {}", response.status()));
        
        if !self.quiet {
            println!("Uploaded {} to {}", local_file, normalized_path);
        }

        Ok(())
    }

    async fn upload_from_stdin(&self, client: &MantaClient, account: &str, manta_path: &str) -> Result<(), CliError> {
        // Read from stdin
        let mut stdin_contents = Vec::new();
        tokio::io::stdin().read_to_end(&mut stdin_contents).await.map_err(CliError::Io)?;

        print_verbose(self.common.verbose, &format!("Read {} bytes from stdin", stdin_contents.len()));

        // Normalize the Manta path
        let normalized_path = PathUtils::normalize_path(manta_path, account)?;
        print_verbose(self.common.verbose, &format!("Normalized Manta path: {}", normalized_path));

        // Create parent directories if requested
        if self.parents {
            self.create_parent_dirs(client, account, &normalized_path).await?;
        }

        // Build the API path for upload
        let path_parts: Vec<&str> = normalized_path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }
        
        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);
        
        print_verbose(self.common.verbose, &format!("Uploading to API path: {}", api_path));

        // Prepare request
        let mut request = client.authenticated_request("PUT", &api_path).await?;
        
        // Default content type for stdin
        let content_type = "application/octet-stream";
        request = request.header("content-type", content_type);
        request = request.header("content-length", stdin_contents.len().to_string());

        // Add custom headers
        for header in &self.header {
            if let Some((key, value)) = header.split_once(':') {
                request = request.header(key.trim(), value.trim());
            } else {
                return Err(CliError::Path(format!("Invalid header format '{}', expected 'key:value'", header)));
            }
        }

        // Add durability header for copies
        if self.copies != 2 {
            request = request.header("durability-level", self.copies.to_string());
        }

        // Set request body
        let body = reqwest::Body::from(stdin_contents);
        request = request.body(body);

        // Send the request
        let response = request.send().await.map_err(|e| {
            let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
            match status_code {
                404 => CliError::NotFound,
                409 => CliError::Path("Parent directory does not exist (use -p/--parents to create)".to_string()),
                _ => CliError::Api(format!("Upload failed: HTTP {}: {}", status_code, e)),
            }
        })?;

        print_verbose(self.common.verbose, &format!("Upload successful: {}", response.status()));
        
        if !self.quiet {
            println!("Uploaded {} bytes to {}", response.content_length().unwrap_or(0), normalized_path);
        }

        Ok(())
    }

    async fn create_parent_dirs(&self, client: &MantaClient, account: &str, manta_path: &str) -> Result<(), CliError> {
        if let Some(parent) = PathUtils::parent_path(manta_path) {
            if parent != format!("/{}/stor", account) && parent != "/" {
                print_verbose(self.common.verbose, &format!("Creating parent directory: {}", parent));
                
                // Create parent's parent first (recursive)
                Box::pin(self.create_parent_dirs(client, account, &parent)).await?;
                
                // Try to create this directory
                let path_parts: Vec<&str> = parent.trim_start_matches('/').split('/').collect();
                if path_parts.len() >= 3 && path_parts[1] == "stor" {
                    let dir_path = path_parts[2..].join("/");
                    let api_path = format!("/{}/stor/{}", urlencoding::encode(account), dir_path);
                    
                    // Use PUT with content-type application/json; type=directory for directory creation
                    let request = client.authenticated_request("PUT", &api_path).await?
                        .header("content-type", "application/json; type=directory")
                        .header("content-length", "0");
                    
                    let _response = request.send().await.map_err(|e| {
                        let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
                        CliError::Api(format!("Failed to create directory {}: HTTP {}: {}", parent, status_code, e))
                    })?;
                    
                    print_verbose(self.common.verbose, &format!("Created directory: {}", parent));
                }
            }
        }
        Ok(())
    }

    fn determine_content_type(&self, file_path: &Path, _contents: &[u8]) -> String {
        // Simple content type detection based on file extension
        if let Some(extension) = file_path.extension().and_then(|s| s.to_str()) {
            match extension.to_lowercase().as_str() {
                "txt" | "md" => "text/plain".to_string(),
                "html" | "htm" => "text/html".to_string(),
                "json" => "application/json".to_string(),
                "js" => "application/javascript".to_string(),
                "css" => "text/css".to_string(),
                "png" => "image/png".to_string(),
                "jpg" | "jpeg" => "image/jpeg".to_string(),
                "gif" => "image/gif".to_string(),
                "pdf" => "application/pdf".to_string(),
                "zip" => "application/zip".to_string(),
                "tar" => "application/x-tar".to_string(),
                "gz" => "application/gzip".to_string(),
                _ => "application/octet-stream".to_string(),
            }
        } else {
            "application/octet-stream".to_string()
        }
    }
}