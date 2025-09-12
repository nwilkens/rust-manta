use clap::Parser;
use std::io::{self, Write};
use serde_json;
use urlencoding;

use crate::cli::common::{CommonOptions, CliError, PathUtils, print_error, print_verbose};
use crate::{MantaClient, DirectoryEntry, DirectoryEntryType};

#[derive(Parser, Debug)]
#[command(name = "mrm")]
#[command(about = "Remove files and directories from Manta")]
pub struct RmCommand {
    #[command(flatten)]
    pub common: CommonOptions,

    /// Remove directories and their contents recursively
    #[clap(long, short = 'r')]
    pub recursive: bool,

    /// Force removal without prompting for confirmation
    #[clap(long, short = 'f')]
    pub force: bool,

    /// Interactive mode - prompt before removing each file
    #[clap(long, short = 'i')]
    pub interactive: bool,

    /// Verbose output - show each file/directory as it's removed
    #[clap(long)]
    pub verbose_rm: bool,

    /// Manta paths to remove
    #[clap(required = true)]
    pub paths: Vec<String>,
}

impl RmCommand {
    pub async fn execute(&self) -> Result<(), CliError> {
        self.common.configure_colors();

        let client = self.common.create_client().await?;
        let account = client.user().await;

        // Process each path
        for path in &self.paths {
            if let Err(e) = self.remove_path(&client, &account, path).await {
                if !self.force {
                    print_error(&format!("Failed to remove {}: {}", path, e));
                }
                continue;
            }
        }

        Ok(())
    }

    async fn remove_path(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        let normalized_path = PathUtils::normalize_path(path, account)?;
        print_verbose(self.common.verbose || self.verbose_rm, &format!("Removing: {}", normalized_path));

        // First, determine if this is a file or directory by attempting to list it
        match self.check_path_type(client, account, &normalized_path).await {
            Ok(Some(DirectoryEntryType::Directory)) => {
                if self.recursive {
                    self.remove_directory_recursive(client, account, &normalized_path).await
                } else {
                    Err(CliError::Path(format!(
                        "Cannot remove directory '{}': is a directory (use -r/--recursive)", 
                        normalized_path
                    )))
                }
            }
            Ok(Some(DirectoryEntryType::Object)) => {
                self.remove_object(client, account, &normalized_path).await
            }
            Ok(None) => {
                // Path doesn't exist
                if !self.force {
                    Err(CliError::NotFound)
                } else {
                    Ok(()) // With -f, silently ignore non-existent files
                }
            }
            Err(e) => {
                // Try to remove anyway - might be a path that exists but we can't determine its type
                print_verbose(self.common.verbose, &format!("Could not determine path type, attempting removal: {}", e));
                self.remove_object(client, account, &normalized_path).await
            }
        }
    }

    async fn check_path_type(&self, client: &MantaClient, account: &str, path: &str) -> Result<Option<DirectoryEntryType>, CliError> {
        // Extract path components
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 2 {
            return Err(CliError::Path("Invalid path format".to_string()));
        }

        // First try to list as a directory
        if let Ok(entries) = self.try_list_as_directory(client, account, path).await {
            if !entries.is_empty() || self.can_list_directory(client, account, path).await {
                return Ok(Some(DirectoryEntryType::Directory));
            }
        }

        // Try to get object metadata
        if let Ok(exists) = self.try_head_object(client, account, path).await {
            if exists {
                return Ok(Some(DirectoryEntryType::Object));
            }
        }

        Ok(None)
    }

    async fn try_list_as_directory(&self, client: &MantaClient, account: &str, path: &str) -> Result<Vec<DirectoryEntry>, CliError> {
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let api_path = if path_parts.len() > 2 && path_parts[1] == "stor" {
            let subpath = path_parts[2..].join("/");
            if subpath.is_empty() {
                format!("/{}/stor", urlencoding::encode(account))
            } else {
                format!("/{}/stor/{}?limit=1", urlencoding::encode(account), subpath)
            }
        } else {
            format!("/{}/stor", urlencoding::encode(account))
        };

        let response = client.authenticated_request("GET", &api_path).await?
            .send().await.map_err(|_| CliError::NotFound)?;

        if !response.status().is_success() {
            return Err(CliError::NotFound);
        }

        let response_text = response.text().await.map_err(|e| {
            CliError::Api(format!("Failed to read response: {}", e))
        })?;

        let mut entries: Vec<DirectoryEntry> = Vec::new();
        for line in response_text.lines() {
            if !line.trim().is_empty() {
                let entry: DirectoryEntry = serde_json::from_str(line).map_err(|e| {
                    CliError::Api(format!("Failed to parse directory entry: {}", e))
                })?;
                entries.push(entry);
            }
        }

        Ok(entries)
    }

    async fn can_list_directory(&self, client: &MantaClient, account: &str, path: &str) -> bool {
        // Make a HEAD request to see if the path exists as a directory
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let api_path = if path_parts.len() > 2 && path_parts[1] == "stor" {
            let subpath = path_parts[2..].join("/");
            format!("/{}/stor/{}", urlencoding::encode(account), subpath)
        } else {
            format!("/{}/stor", urlencoding::encode(account))
        };

        if let Ok(request) = client.authenticated_request("HEAD", &api_path).await {
            if let Ok(response) = request.send().await {
                if let Some(content_type) = response.headers().get("content-type") {
                    if let Ok(ct_str) = content_type.to_str() {
                        return ct_str.contains("type=directory");
                    }
                }
            }
        }
        false
    }

    async fn try_head_object(&self, client: &MantaClient, account: &str, path: &str) -> Result<bool, CliError> {
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Ok(false);
        }

        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);

        match client.authenticated_request("HEAD", &api_path).await {
            Ok(request) => {
                match request.send().await {
                    Ok(response) => Ok(response.status().is_success()),
                    Err(_) => Ok(false),
                }
            }
            Err(_) => Ok(false),
        }
    }

    async fn remove_directory_recursive(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        print_verbose(self.common.verbose, &format!("Recursively removing directory: {}", path));

        // First, list all entries in the directory
        let entries = self.try_list_as_directory(client, account, path).await?;

        // Remove all entries first
        for entry in &entries {
            let entry_path = if path.ends_with('/') {
                format!("{}{}", path, entry.name)
            } else {
                format!("{}/{}", path, entry.name)
            };

            match entry.type_ {
                DirectoryEntryType::Directory => {
                    // Recursively remove subdirectory
                    Box::pin(self.remove_directory_recursive(client, account, &entry_path)).await?;
                }
                DirectoryEntryType::Object => {
                    // Remove object
                    self.remove_object(client, account, &entry_path).await?;
                }
            }
        }

        // Finally, remove the directory itself
        self.remove_object(client, account, path).await
    }

    async fn remove_object(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        // Confirm removal if interactive mode
        if self.interactive && !self.confirm_removal(path)? {
            return Ok(());
        }

        // Extract object path for API call
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }

        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);
        
        print_verbose(self.common.verbose, &format!("Using API path for deletion: {}", api_path));

        // Make authenticated DELETE request
        let request = client.authenticated_request("DELETE", &api_path).await?;

        let response = request.send().await.map_err(|e| {
            let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
            match status_code {
                404 => {
                    if self.force {
                        return CliError::NotFound; // Will be handled silently
                    } else {
                        CliError::NotFound
                    }
                }
                403 => CliError::Api("HTTP 403: Access forbidden - check path and permissions".to_string()),
                _ => CliError::Api(format!("Removal failed: HTTP {}: {}", status_code, e)),
            }
        })?;

        if response.status().is_success() {
            if self.verbose_rm || self.common.verbose {
                println!("Removed: {}", path);
            }
        } else if response.status().as_u16() == 404 && self.force {
            // With -f, silently ignore non-existent files
        } else {
            return Err(CliError::Api(format!("Removal failed: HTTP {}", response.status())));
        }

        Ok(())
    }

    fn confirm_removal(&self, path: &str) -> Result<bool, CliError> {
        if self.force {
            return Ok(true);
        }

        print!("Remove '{}'? (y/N): ", path);
        io::stdout().flush().map_err(CliError::Io)?;

        let mut input = String::new();
        io::stdin().read_line(&mut input).map_err(CliError::Io)?;

        let answer = input.trim().to_lowercase();
        Ok(answer == "y" || answer == "yes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rm_command_parsing() {
        let cmd = RmCommand::try_parse_from(vec!["mrm", "/test/stor/file.txt"]).unwrap();
        assert_eq!(cmd.paths, vec!["/test/stor/file.txt"]);
        assert!(!cmd.recursive);
        assert!(!cmd.force);
        assert!(!cmd.interactive);
    }

    #[test]
    fn test_rm_command_recursive() {
        let cmd = RmCommand::try_parse_from(vec!["mrm", "-r", "/test/stor/directory"]).unwrap();
        assert!(cmd.recursive);
    }

    #[test]
    fn test_rm_command_flags() {
        let cmd = RmCommand::try_parse_from(vec!["mrm", "-rf", "/test/stor/path"]).unwrap();
        assert!(cmd.recursive);
        assert!(cmd.force);
    }

    #[test]
    fn test_rm_command_interactive() {
        let cmd = RmCommand::try_parse_from(vec!["mrm", "-i", "/test/stor/file.txt"]).unwrap();
        assert!(cmd.interactive);
    }

    #[test]
    fn test_rm_command_verbose() {
        let cmd = RmCommand::try_parse_from(vec!["mrm", "--verbose-rm", "/test/stor/file.txt"]).unwrap();
        assert!(cmd.verbose_rm);
    }

    #[test]
    fn test_rm_command_multiple_paths() {
        let cmd = RmCommand::try_parse_from(vec!["mrm", "/test/stor/file1", "/test/stor/file2"]).unwrap();
        assert_eq!(cmd.paths, vec!["/test/stor/file1", "/test/stor/file2"]);
    }
}