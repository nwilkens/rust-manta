use clap::Parser;
use chrono::{DateTime, Utc};
use serde_json::{self, Map, Value};
use std::collections::HashMap;
use urlencoding;
use humansize::BINARY;

use crate::cli::common::{CommonOptions, CliError, PathUtils, print_error, print_verbose};
use crate::MantaClient;

#[derive(Parser, Debug)]
#[command(name = "minfo")]
#[command(about = "Get object/directory metadata from Manta")]
pub struct InfoCommand {
    #[command(flatten)]
    pub common: CommonOptions,

    /// Output in JSON format
    #[clap(long, short = 'j')]
    pub json: bool,

    /// Output in JSON format with all headers
    #[clap(long)]
    pub fulljson: bool,

    /// Human-readable file sizes
    #[clap(long, short = 'H')]
    pub human_readable: bool,

    /// Show only specific header (can be used multiple times)
    #[clap(long, action = clap::ArgAction::Append)]
    pub header: Vec<String>,

    /// Manta paths to get info for
    #[clap(required = true)]
    pub paths: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ObjectMetadata {
    pub path: String,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub last_modified: Option<DateTime<Utc>>,
    pub etag: Option<String>,
    pub md5: Option<String>,
    pub durability_level: Option<u32>,
    pub is_directory: bool,
    pub all_headers: HashMap<String, String>,
}

impl InfoCommand {
    pub async fn execute(&self) -> Result<(), CliError> {
        self.common.configure_colors();

        let client = self.common.create_client().await?;
        let account = client.user().await;

        // Process each path
        for path in &self.paths {
            if let Err(e) = self.get_object_info(&client, &account, path).await {
                print_error(&format!("Failed to get info for {}: {}", path, e));
                continue;
            }
        }

        Ok(())
    }

    async fn get_object_info(&self, client: &MantaClient, account: &str, path: &str) -> Result<(), CliError> {
        let normalized_path = PathUtils::normalize_path(path, account)?;
        print_verbose(self.common.verbose, &format!("Getting info for: {}", normalized_path));

        // Extract object path for API call
        let path_parts: Vec<&str> = normalized_path.trim_start_matches('/').split('/').collect();
        if path_parts.len() < 3 || path_parts[1] != "stor" {
            return Err(CliError::Path("Invalid Manta path format".to_string()));
        }

        let object_path = path_parts[2..].join("/");
        let api_path = format!("/{}/stor/{}", urlencoding::encode(account), object_path);
        
        print_verbose(self.common.verbose, &format!("Using API path: {}", api_path));

        // Make authenticated HEAD request to get metadata
        let response = client.authenticated_request("HEAD", &api_path).await?
            .send().await.map_err(|e| {
                let status_code = e.status().map(|s| s.as_u16()).unwrap_or(0);
                match status_code {
                    404 => CliError::NotFound,
                    403 => CliError::Api("HTTP 403: Access forbidden - check path and permissions".to_string()),
                    _ => CliError::Api(format!("Info request failed: HTTP {}: {}", status_code, e)),
                }
            })?;

        // Parse the response headers into metadata
        let metadata = self.parse_response_headers(&normalized_path, &response)?;

        // Output the metadata
        self.output_metadata(&metadata)?;

        Ok(())
    }

    fn parse_response_headers(&self, path: &str, response: &reqwest::Response) -> Result<ObjectMetadata, CliError> {
        let headers = response.headers();
        let mut all_headers = HashMap::new();
        
        // Collect all headers
        for (name, value) in headers.iter() {
            if let Ok(value_str) = value.to_str() {
                all_headers.insert(name.to_string(), value_str.to_string());
            }
        }

        // Parse specific headers
        let content_type = headers.get("content-type")
            .and_then(|ct| ct.to_str().ok())
            .map(|s| s.to_string());

        let is_directory = content_type
            .as_ref()
            .map(|ct| ct.contains("type=directory"))
            .unwrap_or(false);

        let content_length = headers.get("content-length")
            .and_then(|cl| cl.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());

        let last_modified = headers.get("last-modified")
            .and_then(|lm| lm.to_str().ok())
            .and_then(|s| DateTime::parse_from_rfc2822(s).ok())
            .map(|dt| dt.with_timezone(&Utc));

        let etag = headers.get("etag")
            .and_then(|etag| etag.to_str().ok())
            .map(|s| s.trim_matches('"').to_string());

        let md5 = headers.get("content-md5")
            .and_then(|md5| md5.to_str().ok())
            .map(|s| s.to_string());

        let durability_level = headers.get("durability-level")
            .and_then(|dl| dl.to_str().ok())
            .and_then(|s| s.parse::<u32>().ok());

        Ok(ObjectMetadata {
            path: path.to_string(),
            content_type,
            content_length,
            last_modified,
            etag,
            md5,
            durability_level,
            is_directory,
            all_headers,
        })
    }

    fn output_metadata(&self, metadata: &ObjectMetadata) -> Result<(), CliError> {
        if self.json || self.fulljson {
            self.output_json(metadata)?;
        } else if !self.header.is_empty() {
            self.output_specific_headers(metadata)?;
        } else {
            self.output_human_readable(metadata)?;
        }
        Ok(())
    }

    fn output_json(&self, metadata: &ObjectMetadata) -> Result<(), CliError> {
        let mut json_obj = Map::new();
        
        json_obj.insert("path".to_string(), Value::String(metadata.path.clone()));
        json_obj.insert("is_directory".to_string(), Value::Bool(metadata.is_directory));

        if let Some(ref content_type) = metadata.content_type {
            json_obj.insert("content_type".to_string(), Value::String(content_type.clone()));
        }

        if let Some(content_length) = metadata.content_length {
            json_obj.insert("content_length".to_string(), Value::Number(content_length.into()));
        }

        if let Some(ref last_modified) = metadata.last_modified {
            json_obj.insert("last_modified".to_string(), Value::String(last_modified.to_rfc3339()));
        }

        if let Some(ref etag) = metadata.etag {
            json_obj.insert("etag".to_string(), Value::String(etag.clone()));
        }

        if let Some(ref md5) = metadata.md5 {
            json_obj.insert("md5".to_string(), Value::String(md5.clone()));
        }

        if let Some(durability_level) = metadata.durability_level {
            json_obj.insert("durability_level".to_string(), Value::Number(durability_level.into()));
        }

        if self.fulljson {
            // Include all headers
            let mut headers_obj = Map::new();
            for (name, value) in &metadata.all_headers {
                headers_obj.insert(name.clone(), Value::String(value.clone()));
            }
            json_obj.insert("headers".to_string(), Value::Object(headers_obj));
        }

        let json_value = Value::Object(json_obj);
        println!("{}", serde_json::to_string_pretty(&json_value)?);
        Ok(())
    }

    fn output_specific_headers(&self, metadata: &ObjectMetadata) -> Result<(), CliError> {
        for header_name in &self.header {
            let lowercase_name = header_name.to_lowercase();
            if let Some(value) = metadata.all_headers.get(&lowercase_name) {
                println!("{}: {}", header_name, value);
            } else {
                println!("{}: (not present)", header_name);
            }
        }
        Ok(())
    }

    fn output_human_readable(&self, metadata: &ObjectMetadata) -> Result<(), CliError> {
        println!("Path: {}", metadata.path);
        
        if metadata.is_directory {
            println!("Type: directory");
        } else {
            println!("Type: object");
        }

        if let Some(ref content_type) = metadata.content_type {
            println!("Content-Type: {}", content_type);
        }

        if let Some(content_length) = metadata.content_length {
            if self.human_readable {
                println!("Size: {} ({})", humansize::format_size(content_length, BINARY), content_length);
            } else {
                println!("Size: {}", content_length);
            }
        }

        if let Some(ref last_modified) = metadata.last_modified {
            // Format the time in a human-readable way
            let now = Utc::now();
            let time_format = if now.signed_duration_since(*last_modified).num_days() < 180 {
                "%b %d %H:%M:%S %Y"
            } else {
                "%b %d %Y"
            };
            println!("Last-Modified: {}", last_modified.format(time_format));
        }

        if let Some(ref etag) = metadata.etag {
            println!("ETag: {}", etag);
        }

        if let Some(ref md5) = metadata.md5 {
            println!("Content-MD5: {}", md5);
        }

        if let Some(durability_level) = metadata.durability_level {
            println!("Durability: {} copies", durability_level);
        }

        // Show additional interesting headers
        let interesting_headers = [
            "cache-control",
            "expires", 
            "x-manta-*",
            "server"
        ];

        for (name, value) in &metadata.all_headers {
            let should_show = interesting_headers.iter().any(|pattern| {
                if pattern.ends_with('*') {
                    let prefix = &pattern[..pattern.len()-1];
                    name.starts_with(prefix)
                } else {
                    name == pattern
                }
            });

            if should_show {
                println!("{}: {}", name.to_uppercase(), value);
            }
        }

        println!(); // Empty line for separation when processing multiple files
        Ok(())
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_info_command_parsing() {
        let cmd = InfoCommand::try_parse_from(vec!["minfo", "/test/stor/file.txt"]).unwrap();
        assert_eq!(cmd.paths, vec!["/test/stor/file.txt"]);
        assert!(!cmd.json);
        assert!(!cmd.fulljson);
    }

    #[test]
    fn test_info_command_json() {
        let cmd = InfoCommand::try_parse_from(vec!["minfo", "-j", "/test/stor/file.txt"]).unwrap();
        assert!(cmd.json);
    }

    #[test]
    fn test_info_command_fulljson() {
        let cmd = InfoCommand::try_parse_from(vec!["minfo", "--fulljson", "/test/stor/file.txt"]).unwrap();
        assert!(cmd.fulljson);
    }

    #[test]
    fn test_info_command_human_readable() {
        let cmd = InfoCommand::try_parse_from(vec!["minfo", "-H", "/test/stor/file.txt"]).unwrap();
        assert!(cmd.human_readable);
    }

    #[test]
    fn test_info_command_specific_headers() {
        let cmd = InfoCommand::try_parse_from(vec!["minfo", "--header", "content-type", "--header", "etag", "/test/stor/file.txt"]).unwrap();
        assert_eq!(cmd.header, vec!["content-type", "etag"]);
    }

    #[test]
    fn test_info_command_multiple_paths() {
        let cmd = InfoCommand::try_parse_from(vec!["minfo", "/test/stor/file1", "/test/stor/file2"]).unwrap();
        assert_eq!(cmd.paths, vec!["/test/stor/file1", "/test/stor/file2"]);
    }
}