use clap::{Parser, ValueEnum};
use chrono::{DateTime, Utc};
use humansize::BINARY;
use serde_json;
use urlencoding;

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
    #[clap(long, short = 'H')]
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

    async fn list_path(&self, client: &MantaClient, path: &str) -> Result<(), CliError> {
        print_verbose(self.common.verbose, &format!("Listing path: {}", path));

        // Extract account from path for API call
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 2 {
            return Err(CliError::Path("Invalid path format".to_string()));
        }

        let account = path_parts[0];
        
        // Try to list as directory first
        match self.try_list_directory(client, account, path).await {
            Ok(()) => Ok(()),
            Err(CliError::NotFound) => {
                // If directory not found, try as single object
                self.try_get_object_info(client, account, path).await
            }
            Err(e) => Err(e),
        }
    }

    async fn try_list_directory(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        print_verbose(self.common.verbose, &format!("Attempting to list directory: {}", path));

        // Let Progenitor handle URL encoding automatically
        print_verbose(self.common.verbose, &format!("Using account: '{}'", account));

        // Build authenticated request for listing directory
        // Extract the subpath after /account/stor/
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        let api_path = if path_parts.len() > 2 && path_parts[1] == "stor" {
            // We have a subdirectory path like /account/stor/subdir
            let subpath = path_parts[2..].join("/");
            if subpath.is_empty() {
                format!("/{}/stor", urlencoding::encode(account))
            } else {
                format!("/{}/stor/{}", urlencoding::encode(account), subpath)
            }
        } else {
            // Default to root stor directory
            format!("/{}/stor", urlencoding::encode(account))
        };
        
        let mut url_params = vec![];
        
        // Add limit if specified
        if self.limit > 0 {
            url_params.push(format!("limit={}", self.limit));
        }
        
        // Note: --marker pagination is not currently supported by the minimal API
        if self.marker.is_some() {
            print_verbose(self.common.verbose, "Warning: --marker flag is not supported by current API");
        }
        
        let full_path = if url_params.is_empty() {
            api_path
        } else {
            format!("{}?{}", api_path, url_params.join("&"))
        };
        
        print_verbose(self.common.verbose, &format!("Making authenticated request to: {}", full_path));

        // Execute the authenticated API call
        let base_url = client.base_url().await;
        let response = client.authenticated_request("GET", &full_path).await?
            .send().await.map_err(|e| {
            print_verbose(self.common.verbose, &format!("API error: {}", e));
            let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
            if status_code == 404 {
                CliError::NotFound
            } else if status_code == 403 {
                let error_msg = format!("HTTP {}: Forbidden - User authenticated but not authorized to access this resource. This may be due to:\n  • Incorrect username (usernames with special characters like '@' must be properly encoded)\n  • Path does not exist or user lacks permissions\n  • URL: {} (account: '{}', raw path: '{}')", 
                    status_code, 
                    format!("{}{}", base_url, &full_path),
                    account, 
                    path);
                CliError::Api(error_msg)
            } else {
                CliError::Api(format!("HTTP {}: {}", status_code, e))
            }
        })?;

        // Get response text
        let response_text = response.text().await.map_err(|e| {
            CliError::Api(format!("Failed to read response: {}", e))
        })?;
        
        // Parse JSON Lines response (each line is a separate JSON object)
        let mut entries: Vec<DirectoryEntry> = Vec::new();
        for line in response_text.lines() {
            if !line.trim().is_empty() {
                let entry: DirectoryEntry = serde_json::from_str(line).map_err(|e| {
                    CliError::Api(format!("Failed to parse directory entry: {}\nLine: {}", e, line))
                })?;
                entries.push(entry);
            }
        }
        print_verbose(self.common.verbose, &format!("Retrieved {} entries", entries.len()));

        // Apply filtering
        if let Some(ref filter) = self.type_filter {
            entries.retain(|entry| match filter {
                TypeFilter::Directory => matches!(entry.type_, DirectoryEntryType::Directory),
                TypeFilter::Object => matches!(entry.type_, DirectoryEntryType::Object),
            });
        }

        // Apply sorting
        if self.time {
            // Sort by modification time
            entries.sort_by(|a, b| {
                let a_time = a.mtime.unwrap_or_else(|| DateTime::parse_from_rfc3339("1970-01-01T00:00:00Z").unwrap().with_timezone(&Utc));
                let b_time = b.mtime.unwrap_or_else(|| DateTime::parse_from_rfc3339("1970-01-01T00:00:00Z").unwrap().with_timezone(&Utc));
                if self.reverse { b_time.cmp(&a_time) } else { a_time.cmp(&b_time) }
            });
        } else {
            // Sort by name (default)
            entries.sort_by(|a, b| {
                if self.reverse { b.name.cmp(&a.name) } else { a.name.cmp(&b.name) }
            });
        }

        // Output results
        self.print_entries(&entries, account).await
    }

    async fn try_get_object_info(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        print_verbose(self.common.verbose, &format!("Attempting to get object info: {}", path));

        // Extract object path (everything after /{account}/stor/)
        let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid object path format".to_string()));
        }
        let object_path = path_parts[2..].join("/");

        // Let Progenitor handle URL encoding automatically
        print_verbose(self.common.verbose, &format!("Using account for object: '{}'", account));

        // Try to get object (which will return metadata in headers)
        // Note: We use GET instead of HEAD because the current API doesn't expose HEAD
        // In production, this would ideally be a HEAD request to avoid downloading content
        let _response = client
            .client()
            .get_object()
            .account(account)
            .path(&object_path)
            .send()
            .await
            .map_err(|e| {
                print_verbose(self.common.verbose, &format!("Object API error: {}", e));
                match &e {
                    progenitor_client::Error::ErrorResponse(ref response_value) => {
                        let status_code = response_value.status().as_u16();
                        match status_code {
                            404 => CliError::NotFound,
                            _ => {
                                let error_msg = self.extract_error_message_from_response(&e, status_code);
                                CliError::Api(error_msg)
                            }
                        }
                    }
                    progenitor_client::Error::UnexpectedResponse(ref response) => {
                        let status_code = response.status().as_u16();
                        let error_msg = self.extract_error_message_from_response(&e, status_code);
                        CliError::Api(error_msg)
                    }
                    _ => CliError::Api(format!("Request failed: {}", e)),
                }
            })?;

        // Extract filename from path
        let name = path_parts.last().copied().unwrap_or(&object_path).to_string();
        
        // Try to extract metadata from response headers
        // In a real implementation, we'd extract Last-Modified, Content-Length, ETag, etc.
        let entry = DirectoryEntry {
            name,
            type_: DirectoryEntryType::Object,
            mtime: None, // TODO: Extract from Last-Modified header when available
            size: None,  // TODO: Extract from Content-Length header when available
            etag: None,  // TODO: Extract from ETag header when available
        };

        print_verbose(self.common.verbose, &format!("Successfully retrieved object metadata for: {}", object_path));
        
        // Output the single entry
        self.print_entries(&[entry], account).await
    }

    async fn print_entries(&self, entries: &[DirectoryEntry], account: &str) -> Result<(), CliError> {
        if self.json || self.fulljson {
            // JSON output format
            for entry in entries {
                println!("{}", serde_json::to_string_pretty(entry)?);
            }
        } else if self.long {
            // Long format output
            for entry in entries {
                let size = entry.size.unwrap_or(0) as u64;
                let mtime_str = entry.mtime
                    .map(|dt| dt.to_rfc3339())
                    .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string());
                self.print_long_entry(&entry.name, &entry.type_, size, &mtime_str, account)?;
            }
        } else {
            // Simple format
            for entry in entries {
                match entry.type_ {
                    DirectoryEntryType::Directory => println!("{}/", entry.name),
                    DirectoryEntryType::Object => println!("{}", entry.name),
                }
            }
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

    /// Extract meaningful error messages from API responses
    fn extract_error_message_from_response(&self, error: &progenitor_client::Error<()>, status_code: u16) -> String {
        // Provide specific and helpful error messages for common HTTP status codes
        // Since we can't easily extract the response body from progenitor errors,
        // we'll focus on providing meaningful messages based on status codes
        match error {
            progenitor_client::Error::ErrorResponse(_response_value) => {
                match status_code {
                    400 => format!("HTTP 400: Bad Request - The request could not be understood or was missing required parameters"),
                    401 => format!("HTTP 401: Unauthorized - Authentication failed or user does not have permission"),
                    403 => {
                        // For 403, provide more specific guidance about potential URL encoding issues
                        format!("HTTP 403: Forbidden - User authenticated but not authorized to access this resource. This may be due to:\n  • Incorrect username (usernames with special characters like '@' must be properly encoded)\n  • Path does not exist or user lacks permissions\n  • URL: {}", self.get_attempted_url_for_debug())
                    },
                    404 => format!("HTTP 404: Not Found - The requested resource could not be found"),
                    500 => format!("HTTP 500: Internal Server Error - The server encountered an unexpected condition"),
                    502 => format!("HTTP 502: Bad Gateway - Invalid response from upstream server"),
                    503 => format!("HTTP 503: Service Unavailable - The service is temporarily unavailable"),
                    _ => format!("HTTP {}: {}", status_code, error),
                }
            }
            progenitor_client::Error::UnexpectedResponse(_response) => {
                match status_code {
                    400 => format!("HTTP 400: Bad Request - The request could not be understood or was missing required parameters"),
                    401 => format!("HTTP 401: Unauthorized - Authentication failed or user does not have permission"),
                    403 => {
                        format!("HTTP 403: Forbidden - User authenticated but not authorized to access this resource. This may be due to:\n  • Incorrect username (usernames with special characters like '@' must be properly encoded)\n  • Path does not exist or user lacks permissions\n  • URL: {}", self.get_attempted_url_for_debug())
                    },
                    404 => format!("HTTP 404: Not Found - The requested resource could not be found"),
                    500 => format!("HTTP 500: Internal Server Error - The server encountered an unexpected condition"),
                    502 => format!("HTTP 502: Bad Gateway - Invalid response from upstream server"),
                    503 => format!("HTTP 503: Service Unavailable - The service is temporarily unavailable"),
                    _ => format!("HTTP {}: Unexpected response", status_code),
                }
            }
            _ => error.to_string(),
        }
    }

    /// Get debug information about the URL being attempted
    fn get_attempted_url_for_debug(&self) -> String {
        // This method provides debug information about what URL is being constructed
        // It's helpful for diagnosing URL encoding issues
        let account = if let Some(ref account) = self.common.account {
            account.clone()
        } else {
            std::env::var("MANTA_USER").unwrap_or_else(|_| "unknown-user".to_string())
        };

        let base_url = if let Some(ref url) = self.common.url {
            url.clone()
        } else {
            std::env::var("MANTA_URL").unwrap_or_else(|_| "unknown-url".to_string())
        };

        // Get the path and normalize it like the actual code does
        let raw_path = if !self.paths.is_empty() {
            self.paths[0].clone()
        } else {
            format!("/{}/stor", account)
        };

        // Normalize the path like the actual implementation
        let normalized_path = if let Ok(path) = crate::cli::common::PathUtils::normalize_path(&raw_path, &account) {
            path
        } else {
            raw_path.clone()
        };

        // URL encode the account part of the path for the debug display
        let encoded_path = normalized_path.replace(&account, &urlencoding::encode(&account));

        // Show both raw and what the encoded version should look like
        format!("{}{}?limit={} (account: '{}', raw path: '{}')", 
                base_url, 
                encoded_path,
                self.limit, 
                account, 
                raw_path)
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
        let cmd = LsCommand::try_parse_from(vec!["mls", "-l", "-j", "-H", "/test/stor"]).unwrap();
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

    #[test]
    fn test_ls_command_pagination_limit() {
        // Test limit setting
        let cmd = LsCommand::try_parse_from(vec!["mls", "--limit", "100", "/test/stor"]).unwrap();
        assert_eq!(cmd.limit, 100);
    }

    #[test]
    fn test_ls_command_marker_flag() {
        // Test marker flag parsing
        let cmd = LsCommand::try_parse_from(vec!["mls", "--marker", "test-marker", "/test/stor"]).unwrap();
        assert_eq!(cmd.marker.as_deref(), Some("test-marker"));
    }

    #[test]
    fn test_ls_command_type_filter() {
        // Test type filtering
        let cmd = LsCommand::try_parse_from(vec!["mls", "--type-filter", "d", "/test/stor"]).unwrap();
        assert!(matches!(cmd.type_filter, Some(TypeFilter::Directory)));
        
        let cmd = LsCommand::try_parse_from(vec!["mls", "--type-filter", "o", "/test/stor"]).unwrap();
        assert!(matches!(cmd.type_filter, Some(TypeFilter::Object)));
    }

    #[test]
    fn test_ls_command_sorting_options() {
        // Test sorting and reverse flags
        let cmd = LsCommand::try_parse_from(vec!["mls", "-t", "-r", "/test/stor"]).unwrap();
        assert!(cmd.time);
        assert!(cmd.reverse);
    }

    #[test]
    fn test_url_encoding_with_special_characters() {
        // Test URL encoding behavior with usernames containing special characters
        // We discovered that progenitor_client::encode_path doesn't encode @ symbols,
        // so we need to use urlencoding::encode ourselves
        
        // Test encoding of username with @ symbol
        let username_with_at = "nick.wilkens@mnxsolutions.com";
        let encoded = urlencoding::encode(username_with_at);
        
        // The @ symbol should be encoded as %40
        assert!(encoded.contains("%40"), "@ symbol should be URL encoded as %40, got: {}", encoded);
        assert!(!encoded.contains("@"), "Raw @ symbol should not appear in encoded URL, got: {}", encoded);
        
        // Test encoding of a regular username
        let regular_username = "testuser";
        let encoded_regular = urlencoding::encode(regular_username);
        assert_eq!(encoded_regular, "testuser", "Regular username should not be changed");
        
        // Test encoding of username with other special characters
        let complex_username = "user+name@domain.com";
        let encoded_complex = urlencoding::encode(complex_username);
        assert!(encoded_complex.contains("%40"), "@ symbol should be encoded");
        assert!(encoded_complex.contains("%2B"), "+ symbol should be encoded");
        
        // Test the specific case that was failing
        assert_eq!(urlencoding::encode("nick.wilkens@mnxsolutions.com"), "nick.wilkens%40mnxsolutions.com");
    }

    #[test]
    fn test_debug_url_construction() {
        // Test that the debug URL information shows properly encoded URLs
        use crate::cli::common::CommonOptions;
        
        let cmd = LsCommand {
            common: CommonOptions {
                account: Some("nick.wilkens@mnxsolutions.com".to_string()),
                url: Some("https://us-central.manta.mnx.io".to_string()),
                key_id: None,
                insecure: false,
                verbose: false,
                no_color: false,
            },
            format: OutputFormat::Human,
            long: false,
            json: false,
            fulljson: false,
            human_readable: false,
            marker: None,
            reverse: false,
            type_filter: None,
            time: false,
            limit: 256,
            paths: vec!["~~/stor".to_string()],
        };

        let debug_url = cmd.get_attempted_url_for_debug();
        
        // The debug URL should show the encoded version of the username
        assert!(debug_url.contains("%40"), "Debug URL should show encoded @ symbol: {}", debug_url);
        assert!(debug_url.contains("nick.wilkens%40mnxsolutions.com"), 
                "Debug URL should contain the encoded username: {}", debug_url);
        assert!(debug_url.contains("limit=256"), "Debug URL should show the limit parameter: {}", debug_url);
    }
}