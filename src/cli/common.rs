use std::env;
use std::path::Path;
use clap::{Parser, ValueEnum};
use colored::*;
use crate::{MantaAuth, MantaClient, ClientError};

#[derive(Debug)]
pub enum CliError {
    Auth(crate::AuthError),
    Client(ClientError),
    Path(String),
    Environment(String),
    Io(std::io::Error),
    NotFound,
    Api(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            CliError::Auth(e) => write!(f, "Authentication error: {}", e),
            CliError::Client(e) => write!(f, "Client error: {}", e),
            CliError::Path(msg) => write!(f, "Path error: {}", msg),
            CliError::Environment(msg) => write!(f, "Environment error: {}", msg),
            CliError::Io(e) => write!(f, "IO error: {}", e),
            CliError::NotFound => write!(f, "Path not found"),
            CliError::Api(msg) => write!(f, "API error: {}", msg),
        }
    }
}

impl std::error::Error for CliError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CliError::Auth(e) => Some(e),
            CliError::Client(e) => Some(e),
            CliError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<crate::AuthError> for CliError {
    fn from(e: crate::AuthError) -> Self {
        CliError::Auth(e)
    }
}

impl From<ClientError> for CliError {
    fn from(e: ClientError) -> Self {
        CliError::Client(e)
    }
}

impl From<std::io::Error> for CliError {
    fn from(e: std::io::Error) -> Self {
        CliError::Io(e)
    }
}

/// Common CLI options shared across all Manta commands
#[derive(Parser, Debug, Clone)]
pub struct CommonOptions {
    /// Manta account (username)
    #[clap(long, env = "MANTA_USER")]
    pub account: Option<String>,

    /// Manta service URL
    #[clap(long, env = "MANTA_URL")]
    pub url: Option<String>,

    /// SSH key ID (fingerprint)
    #[clap(long, env = "MANTA_KEY_ID")]
    pub key_id: Option<String>,

    /// Disable SSL certificate verification
    #[clap(long)]
    pub insecure: bool,

    /// Enable verbose output
    #[clap(long, short)]
    pub verbose: bool,

    /// Disable colored output
    #[clap(long)]
    pub no_color: bool,
}

impl CommonOptions {
    /// Create a MantaClient from the common options
    pub async fn create_client(&self) -> Result<MantaClient, CliError> {
        // Set up environment if provided via CLI args
        if let Some(account) = &self.account {
            env::set_var("MANTA_USER", account);
        }
        if let Some(url) = &self.url {
            env::set_var("MANTA_URL", url);
        }
        if let Some(key_id) = &self.key_id {
            env::set_var("MANTA_KEY_ID", key_id);
        }

        // Create auth from environment
        let auth = MantaAuth::from_env()?;
        
        // Create client
        let client = MantaClient::new(auth).await?;
        
        Ok(client)
    }

    /// Configure colored output based on options
    pub fn configure_colors(&self) {
        if self.no_color {
            colored::control::set_override(false);
        }
    }
}

/// Path normalization and validation utilities
pub struct PathUtils;

impl PathUtils {
    /// Normalize a Manta path, expanding ~~ to the current user
    pub fn normalize_path(path: &str, account: &str) -> Result<String, CliError> {
        let normalized = if path.starts_with("~~/") {
            format!("/{}/{}", account, &path[3..])
        } else if path.starts_with("~/") {
            format!("/{}/{}", account, &path[2..])
        } else if !path.starts_with('/') {
            // Relative path - prepend /account/stor/
            format!("/{}/stor/{}", account, path)
        } else {
            path.to_string()
        };

        // Validate path structure
        if !normalized.starts_with('/') {
            return Err(CliError::Path("Path must start with '/'".to_string()));
        }

        // Normalize path separators and remove double slashes
        let parts: Vec<&str> = normalized
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        
        if parts.is_empty() {
            return Err(CliError::Path("Invalid empty path".to_string()));
        }

        Ok(format!("/{}", parts.join("/")))
    }

    /// Get the default Manta storage path for a user
    pub fn default_stor_path(account: &str) -> String {
        format!("/{}/stor", account)
    }

    /// Check if a path is a directory path (ends with /)
    pub fn is_directory_path(path: &str) -> bool {
        path.ends_with('/')
    }

    /// Get the parent directory of a path
    pub fn parent_path(path: &str) -> Option<String> {
        let path = path.trim_end_matches('/');
        let parent = Path::new(path).parent()?;
        if parent == Path::new("/") {
            Some("/".to_string())
        } else {
            Some(parent.to_string_lossy().to_string())
        }
    }
}

/// Output formatting utilities
#[derive(ValueEnum, Clone, Debug)]
pub enum OutputFormat {
    /// Human-readable format (default)
    Human,
    /// JSON format
    Json,
    /// Long listing format (like ls -l)
    Long,
}

impl Default for OutputFormat {
    fn default() -> Self {
        OutputFormat::Human
    }
}

/// Print an error message to stderr with proper formatting
pub fn print_error(msg: &str) {
    eprintln!("{}: {}", "error".red().bold(), msg);
}

/// Print a warning message to stderr with proper formatting
pub fn print_warning(msg: &str) {
    eprintln!("{}: {}", "warning".yellow().bold(), msg);
}

/// Print verbose/debug information if verbose mode is enabled
pub fn print_verbose(verbose: bool, msg: &str) {
    if verbose {
        eprintln!("{}: {}", "verbose".blue().bold(), msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_path_tilde_expansion() {
        let account = "testuser";
        
        // Test ~~ expansion
        assert_eq!(
            PathUtils::normalize_path("~~/stor/foo", account).unwrap(),
            "/testuser/stor/foo"
        );
        
        // Test ~ expansion
        assert_eq!(
            PathUtils::normalize_path("~/stor/foo", account).unwrap(),
            "/testuser/stor/foo"
        );
    }

    #[test]
    fn test_normalize_path_relative() {
        let account = "testuser";
        
        // Test relative path
        assert_eq!(
            PathUtils::normalize_path("foo/bar", account).unwrap(),
            "/testuser/stor/foo/bar"
        );
    }

    #[test]
    fn test_normalize_path_absolute() {
        let account = "testuser";
        
        // Test absolute path
        assert_eq!(
            PathUtils::normalize_path("/testuser/stor/foo", account).unwrap(),
            "/testuser/stor/foo"
        );
    }

    #[test]
    fn test_default_stor_path() {
        assert_eq!(
            PathUtils::default_stor_path("testuser"),
            "/testuser/stor"
        );
    }

    #[test]
    fn test_is_directory_path() {
        assert!(PathUtils::is_directory_path("/foo/bar/"));
        assert!(!PathUtils::is_directory_path("/foo/bar"));
    }

    #[test]
    fn test_parent_path() {
        assert_eq!(
            PathUtils::parent_path("/foo/bar/baz").unwrap(),
            "/foo/bar"
        );
        assert_eq!(
            PathUtils::parent_path("/foo").unwrap(),
            "/"
        );
    }
}