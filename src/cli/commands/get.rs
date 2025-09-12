use clap::Parser;
use std::io::Write;
use std::path::Path;
use tokio::fs::File;
use tokio::io::AsyncWriteExt;
use futures::StreamExt;
use urlencoding;

use crate::cli::common::{CommonOptions, CliError, PathUtils, print_error, print_verbose};
use crate::MantaClient;

#[derive(Parser, Debug)]
#[command(name = "mget")]
#[command(about = "Download files from Manta")]
pub struct GetCommand {
    #[command(flatten)]
    pub common: CommonOptions,

    /// Output file path (use '-' for stdout)
    #[clap(long, short = 'o')]
    pub output: Option<String>,

    /// Preserve metadata (timestamps)
    #[clap(long, short = 'p')]
    pub preserve: bool,

    /// Overwrite existing files
    #[clap(long, short = 'f')]
    pub force: bool,

    /// Show progress indicator
    #[clap(long)]
    pub progress: bool,

    /// Disable progress indicator
    #[clap(long, short = 'q')]
    pub quiet: bool,

    /// Manta paths to download
    #[clap(required = true)]
    pub paths: Vec<String>,
}

impl GetCommand {
    pub async fn execute(&self) -> Result<(), CliError> {
        self.common.configure_colors();

        let client = self.common.create_client().await?;
        let account = client.user().await;

        // Validate arguments
        if self.paths.len() > 1 && self.output.is_some() && self.output.as_ref().unwrap() != "-" {
            return Err(CliError::Path("Cannot specify output file for multiple paths".to_string()));
        }

        // Process each path
        for path in &self.paths {
            if let Err(e) = self.download_path(&client, &account, path).await {
                print_error(&format!("Failed to download {}: {}", path, e));
                continue;
            }
        }

        Ok(())
    }

    async fn download_path(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        let normalized_path = PathUtils::normalize_path(path, account)?;
        print_verbose(self.common.verbose, &format!("Downloading: {}", normalized_path));

        // Extract object path for API call
        let path_parts: Vec<&str> = normalized_path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }

        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);
        
        print_verbose(self.common.verbose, &format!("Using API path: {}", api_path));

        // Make authenticated request to download the object
        let response = client.authenticated_request("GET", &api_path).await?
            .send().await.map_err(|e| {
                let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
                match status_code {
                    404 => CliError::NotFound,
                    403 => CliError::Api(format!("HTTP 403: Access forbidden - check path and permissions")),
                    _ => CliError::Api(format!("Download failed: HTTP {}: {}", status_code, e)),
                }
            })?;

        let content_length = response.content_length();
        let content_type = response.headers()
            .get("content-type")
            .and_then(|ct| ct.to_str().ok())
            .unwrap_or("application/octet-stream");

        print_verbose(self.common.verbose, &format!(
            "Content-Type: {}, Content-Length: {:?}", 
            content_type, content_length
        ));

        // Determine output destination
        let output_path = self.determine_output_path(path, &object_path)?;

        // Download the content
        if output_path == "-" {
            // Write to stdout
            self.write_to_stdout(response).await?;
        } else {
            // Write to file
            self.write_to_file(response, &output_path, content_length).await?;
            
            if !self.quiet {
                println!("Downloaded {} to {}", normalized_path, output_path);
            }
        }

        Ok(())
    }

    async fn write_to_stdout(&self, response: reqwest::Response) -> Result<(), CliError> {
        let mut stream = response.bytes_stream();
        let mut stdout = std::io::stdout();

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| CliError::Api(format!("Stream error: {}", e)))?;
            stdout.write_all(&chunk).map_err(CliError::Io)?;
        }
        stdout.flush().map_err(CliError::Io)?;

        Ok(())
    }

    async fn write_to_file(
        &self, 
        response: reqwest::Response, 
        output_path: &str,
        content_length: Option<u64>
    ) -> Result<(), CliError> {
        // Check if file exists and --force not specified
        if !self.force && Path::new(output_path).exists() {
            return Err(CliError::Path(format!(
                "File exists: {} (use --force to overwrite)", 
                output_path
            )));
        }

        // Create parent directories if needed
        if let Some(parent) = Path::new(output_path).parent() {
            tokio::fs::create_dir_all(parent).await.map_err(CliError::Io)?;
        }

        // Create the output file
        let mut file = File::create(output_path).await.map_err(CliError::Io)?;
        let mut stream = response.bytes_stream();
        
        let mut downloaded = 0u64;
        let show_progress = !self.quiet && self.progress && content_length.is_some();
        
        if show_progress {
            eprintln!("Downloading {} bytes...", content_length.unwrap());
        }

        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| CliError::Api(format!("Stream error: {}", e)))?;
            file.write_all(&chunk).await.map_err(CliError::Io)?;
            
            downloaded += chunk.len() as u64;
            
            if show_progress {
                let percent = (downloaded * 100) / content_length.unwrap();
                eprint!("\rProgress: {}% ({}/{} bytes)", percent, downloaded, content_length.unwrap());
            }
        }

        if show_progress {
            eprintln!("\nDownload complete!");
        }

        file.sync_all().await.map_err(CliError::Io)?;

        Ok(())
    }

    fn determine_output_path(&self, _original_path: &str, object_path: &str) -> Result<String, CliError> {
        match &self.output {
            Some(output) => Ok(output.clone()),
            None => {
                // Use the filename from the object path
                let filename = object_path.split('/').last().unwrap_or("downloaded_file");
                Ok(filename.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_command_parsing() {
        let cmd = GetCommand::try_parse_from(vec!["mget", "/test/stor/file.txt"]).unwrap();
        assert_eq!(cmd.paths, vec!["/test/stor/file.txt"]);
        assert!(cmd.output.is_none());
        assert!(!cmd.force);
    }

    #[test]
    fn test_get_command_with_output() {
        let cmd = GetCommand::try_parse_from(vec!["mget", "-o", "local.txt", "/test/stor/file.txt"]).unwrap();
        assert_eq!(cmd.output.as_deref(), Some("local.txt"));
    }

    #[test]
    fn test_get_command_flags() {
        let cmd = GetCommand::try_parse_from(vec!["mget", "-f", "-p", "--progress", "/test/stor/file.txt"]).unwrap();
        assert!(cmd.force);
        assert!(cmd.preserve);
        assert!(cmd.progress);
    }

    #[test]
    fn test_determine_output_path() {
        use crate::cli::common::CommonOptions;
        
        let cmd = GetCommand {
            common: CommonOptions {
                account: None,
                url: None,
                key_id: None,
                insecure: false,
                verbose: false,
                no_color: false,
            },
            output: None,
            preserve: false,
            force: false,
            progress: false,
            quiet: false,
            paths: vec![],
        };

        // Test default filename extraction
        assert_eq!(
            cmd.determine_output_path("/test/stor/foo/bar.txt", "foo/bar.txt").unwrap(),
            "bar.txt"
        );

        // Test with explicit output
        let cmd_with_output = GetCommand {
            output: Some("custom.txt".to_string()),
            ..cmd
        };
        assert_eq!(
            cmd_with_output.determine_output_path("/test/stor/file.txt", "file.txt").unwrap(),
            "custom.txt"
        );
    }
}