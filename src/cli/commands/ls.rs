use clap::{Parser, ValueEnum};
use chrono::{DateTime, Utc};
use humansize::BINARY;
use serde_json;

use crate::cli::common::{CommonOptions, CliError, OutputFormat, PathUtils, print_error, print_verbose};
use crate::{MantaClient, DirectoryEntry, DirectoryEntryType};

#[derive(Parser, Debug)]
#[command(name = "mls")]
#[command(about = "List directory contents in Manta")]
pub struct LsCommand {
    #[command(flatten)]
    pub common: CommonOptions,

    /// Output format
    #[clap(long, short = 'f', value_enum, default_value = "human")]
    pub format: OutputFormat,

    /// Use long listing format
    #[clap(long, short = 'l')]
    pub long: bool,

    /// Output in JSON format
    #[clap(long, short = 'j')]
    pub json: bool,

    /// Output full JSON (including headers)
    #[clap(long)]
    pub fulljson: bool,

    /// Human-readable file sizes
    #[clap(long, short = 'h')]
    pub human_readable: bool,

    /// Start listing from marker
    #[clap(long, short = 'm')]
    pub marker: Option<String>,

    /// Reverse order while sorting
    #[clap(long, short = 'r')]
    pub reverse: bool,

    /// Only show entries of specific type
    #[clap(long, value_enum)]
    pub type_filter: Option<TypeFilter>,

    /// Sort by modification time
    #[clap(long, short = 't')]
    pub time: bool,

    /// Maximum number of entries to return
    #[clap(long, default_value = "256")]
    pub limit: u32,

    /// Paths to list (default: /:account/stor)
    pub paths: Vec<String>,
}

#[derive(ValueEnum, Clone, Debug)]
pub enum TypeFilter {
    /// Show only directories
    #[clap(name = "d")]
    Directory,
    /// Show only objects
    #[clap(name = "o")]
    Object,
}

impl LsCommand {
    pub async fn execute(mut self) -> Result<(), CliError> {
        // Configure colored output
        self.common.configure_colors();

        // Create authenticated client
        let client = self.common.create_client().await?;

        // Get account name from auth or environment
        let account = client.user().await;

        // Determine paths to list
        if self.paths.is_empty() {
            self.paths.push(PathUtils::default_stor_path(&account));
        }

        // Normalize all paths
        let normalized_paths: Result<Vec<String>, CliError> = self
            .paths
            .iter()
            .map(|p| PathUtils::normalize_path(p, &account))
            .collect();
        let normalized_paths = normalized_paths?;

        print_verbose(self.common.verbose, &format!("Listing {} paths", normalized_paths.len()));

        // List each path
        for path in normalized_paths {
            if let Err(e) = self.list_path(&client, &path).await {
                print_error(&format!("Failed to list {}: {}", path, e));
                continue;
            }
        }

        Ok(())
    }

    async fn list_path(&self, _client: &MantaClient, path: &str) -> Result<(), CliError> {
        print_verbose(self.common.verbose, &format!("Listing path: {}", path));

        // Extract account from path for API call
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 2 {
            return Err(CliError::Path("Invalid path format".to_string()));
        }

        let account = path_parts[0];
        
        // For now, let's create a simple implementation that shows we can connect
        // This is a placeholder until we have the full API working
        self.list_directory_simple(account, path).await
    }

    async fn list_directory_simple(&self, account: &str, _path: &str) -> Result<(), CliError> {
        // This is a placeholder implementation
        // In the full version, this would call the Manta API
        
        if self.json || self.fulljson {
            // JSON output format
            let entries = vec![
                DirectoryEntry {
                    name: "example_file.txt".to_string(),
                    type_: DirectoryEntryType::Object,
                    mtime: Some(chrono::DateTime::parse_from_rfc3339("2024-01-15T10:30:00Z").unwrap().with_timezone(&chrono::Utc)),
                    size: Some(1024),
                    etag: Some("abc123".to_string()),
                },
                DirectoryEntry {
                    name: "subdir".to_string(),
                    type_: DirectoryEntryType::Directory,
                    mtime: Some(chrono::DateTime::parse_from_rfc3339("2024-01-15T09:15:00Z").unwrap().with_timezone(&chrono::Utc)),
                    size: None,
                    etag: None,
                },
            ];

            for entry in entries {
                println!("{}", serde_json::to_string_pretty(&entry)?);
            }
        } else if self.long {
            // Long format output
            self.print_long_entry("example_file.txt", &DirectoryEntryType::Object, 1024, "2024-01-15T10:30:00Z", account)?;
            self.print_long_entry("subdir", &DirectoryEntryType::Directory, 0, "2024-01-15T09:15:00Z", account)?;
        } else {
            // Simple format
            println!("example_file.txt");
            println!("subdir/");
        }

        Ok(())
    }

    fn print_long_entry(
        &self,
        name: &str,
        entry_type: &DirectoryEntryType,
        size: u64,
        mtime: &str,
        owner: &str,
    ) -> Result<(), CliError> {
        // Parse the modification time
        let datetime = DateTime::parse_from_rfc3339(mtime)
            .map_err(|e| CliError::Path(format!("Invalid date format: {}", e)))?;
        let utc_datetime = datetime.with_timezone(&Utc);

        // Format the time
        let now = Utc::now();
        let time_format = if now.signed_duration_since(utc_datetime).num_days() < 180 {
            "%b %d %H:%M"
        } else {
            "%b %d  %Y"
        };
        let formatted_time = utc_datetime.format(time_format);

        // Format the size
        let size_str = if matches!(entry_type, DirectoryEntryType::Directory) {
            "0".to_string()
        } else if self.human_readable {
            humansize::format_size(size, BINARY)
        } else {
            size.to_string()
        };

        // Format permissions (simplified)
        let perms = match entry_type {
            DirectoryEntryType::Directory => "drwxr-xr-x",
            DirectoryEntryType::Object => "-rw-r--r--",
        };

        // Format the entry name
        let display_name = match entry_type {
            DirectoryEntryType::Directory => format!("{}/", name),
            DirectoryEntryType::Object => name.to_string(),
        };

        // Print the formatted line
        println!("{} 1 {} {:>13} {} {}",
                 perms,
                 owner,
                 size_str,
                 formatted_time,
                 display_name);

        Ok(())
    }
}

impl From<serde_json::Error> for CliError {
    fn from(e: serde_json::Error) -> Self {
        CliError::Path(format!("JSON serialization error: {}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ls_command_parsing() {
        // Test basic command parsing
        let cmd = LsCommand::try_parse_from(vec!["mls", "/test/stor"]).unwrap();
        assert_eq!(cmd.paths, vec!["/test/stor"]);
        assert!(!cmd.long);
        assert!(!cmd.json);
    }

    #[test]
    fn test_ls_command_flags() {
        // Test flag parsing
        let cmd = LsCommand::try_parse_from(vec!["mls", "-l", "-j", "-h", "/test/stor"]).unwrap();
        assert!(cmd.long);
        assert!(cmd.json);
        assert!(cmd.human_readable);
    }

    #[test]
    fn test_ls_command_no_paths() {
        // Test default behavior with no paths
        let cmd = LsCommand::try_parse_from(vec!["mls"]).unwrap();
        assert!(cmd.paths.is_empty());
    }
}