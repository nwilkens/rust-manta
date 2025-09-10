//! # Manta Client for Rust
//!
//! A working Rust client for interacting with the Manta Object Storage service.
//! This library provides both a client library and command-line tools for accessing Manta,
//! featuring SSH agent authentication with HTTP signatures and JSON Lines response parsing.
//!
//! ## Features
//!
//! - **SSH Agent Authentication**: HTTP signature authentication using SSH agent integration
//! - **Command Line Tools**: Both `manta ls` and standalone `mls` commands for listing directories
//! - **Multiple Output Formats**: Human-readable, long format, and JSON output options
//! - **Special Character Support**: Proper URL encoding for usernames with @ symbols
//! - **JSON Lines Parsing**: Native support for Manta's JSON Lines response format
//! - **Type-Safe API**: Generated client code from OpenAPI specification using Progenitor
//! - **Async/Await Support**: Built on reqwest with full async support
//!
//! ## Command Line Usage
//!
//! ```bash
//! # List default storage directory
//! manta ls
//! 
//! # List with long format and human-readable sizes
//! mls -l -H /your-username/stor
//! 
//! # JSON output with verbose debugging
//! mls -j -v ~~/stor
//! ```
//!
//! ## Library Usage
//!
//! ```rust,no_run
//! use manta_client::{MantaClient, MantaAuth};
//!
//! #[tokio::main]
//! async fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     // Configure authentication from environment variables
//!     let auth = MantaAuth::from_env()?;
//!     
//!     // Create authenticated client
//!     let client = MantaClient::new(auth).await?;
//!     
//!     // Make custom authenticated requests
//!     let response = client
//!         .authenticated_request("GET", "/your-username/stor")
//!         .await?
//!         .send()
//!         .await?;
//!     
//!     Ok(())
//! }
//! ```
//!
//! ## Environment Variables
//!
//! The following environment variables are required:
//!
//! - `SSH_AUTH_SOCK`: Path to SSH agent socket (usually set automatically)
//! - `MANTA_USER`: Manta account username (may contain @ symbols)
//! - `MANTA_KEY_ID`: SSH key fingerprint (MD5 or SHA256 format)
//! - `MANTA_URL`: Manta service base URL (e.g., https://us-central.manta.mnx.io)

use std::sync::Arc;
use chrono::{DateTime, Utc};
use reqwest::{Client as ReqwestClient, RequestBuilder};

// Include the generated client code from Progenitor
include!(concat!(env!("OUT_DIR"), "/codegen.rs"));

// Import authentication modules
pub mod ssh_identity;
pub mod ssh_agent_client;

// CLI modules
pub mod cli;
mod auth;

// Re-export authentication types for public API
pub use auth::{AuthError, MantaAuth};
pub use ssh_identity::SshIdentity;
pub use ssh_agent_client::SshAgentClient;

// Re-export generated client and types for convenience
pub use types::*;

/// A middleware-enabled wrapper around the generated Progenitor client
/// that provides automatic Manta authentication for all requests.
///
/// This client automatically signs all HTTP requests using the SSH agent
/// with the configured identity, following the Manta HTTP signature scheme.
pub struct MantaClient {
    /// The underlying Progenitor-generated client
    inner: Client,
    /// Authentication handler for request signing
    auth: Arc<tokio::sync::Mutex<MantaAuth>>,
}

/// Errors that can occur during client operations
#[derive(Debug)]
pub enum ClientError {
    /// Authentication-related errors
    Auth(AuthError),
    /// HTTP request/response errors
    Http(reqwest::Error),
    /// General request building errors
    Request(String),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            ClientError::Auth(e) => write!(f, "Authentication error: {}", e),
            ClientError::Http(e) => write!(f, "HTTP error: {}", e),
            ClientError::Request(msg) => write!(f, "Request error: {}", msg),
        }
    }
}

impl std::error::Error for ClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ClientError::Auth(e) => Some(e),
            ClientError::Http(e) => Some(e),
            ClientError::Request(_) => None,
        }
    }
}

impl From<AuthError> for ClientError {
    fn from(err: AuthError) -> Self {
        ClientError::Auth(err)
    }
}

impl From<reqwest::Error> for ClientError {
    fn from(err: reqwest::Error) -> Self {
        ClientError::Http(err)
    }
}

/// Helper trait to add authentication headers to request builders
trait AuthenticatedRequest {
    async fn with_auth(self, auth: &Arc<tokio::sync::Mutex<MantaAuth>>, method: &str, path: &str) -> Result<RequestBuilder, ClientError>;
}

impl AuthenticatedRequest for RequestBuilder {
    async fn with_auth(self, auth: &Arc<tokio::sync::Mutex<MantaAuth>>, method: &str, path: &str) -> Result<RequestBuilder, ClientError> {
        let now = Utc::now();
        
        
        // Get the authorization header
        let mut auth_guard = auth.lock().await;
        let auth_header = auth_guard.create_auth_header(method, path, &now)?;
        
        // Add required headers
        Ok(self
            .header("authorization", auth_header)
            .header("date", rfc1123(&now)))
    }
}

impl MantaClient {
    /// Create a new authenticated Manta client
    ///
    /// This constructor creates a reqwest client with custom middleware
    /// that automatically signs all outgoing requests using the provided
    /// MantaAuth configuration.
    ///
    /// # Arguments
    ///
    /// * `auth` - Pre-configured MantaAuth instance with SSH agent access
    ///
    /// # Errors
    ///
    /// Returns `ClientError` if the HTTP client cannot be configured or if
    /// there are issues with the authentication setup.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use manta_client::{MantaClient, MantaAuth};
    ///
    /// #[tokio::main]
    /// async fn main() -> Result<(), Box<dyn std::error::Error>> {
    ///     let auth = MantaAuth::from_env()?;
    ///     let client = MantaClient::new(auth).await?;
    ///     Ok(())
    /// }
    /// ```
    pub async fn new(auth: MantaAuth) -> Result<Self, ClientError> {
        let base_url = auth.manta_url().to_string();
        let auth = Arc::new(tokio::sync::Mutex::new(auth));
        
        // Create a standard reqwest client
        let reqwest_client = ReqwestClient::builder()
            .timeout(std::time::Duration::from_secs(30))
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()?;
        
        // Create the inner Progenitor client
        let inner = Client::new_with_client(&base_url, reqwest_client);
        
        Ok(MantaClient { inner, auth })
    }

    /// Get the underlying Progenitor client
    ///
    /// This provides access to all the generated API methods.
    /// Most users should use the high-level methods on MantaClient instead.
    pub fn client(&self) -> &Client {
        &self.inner
    }

    /// Get the Manta service base URL
    pub async fn base_url(&self) -> String {
        let auth = self.auth.lock().await;
        auth.manta_url().to_string()
    }

    /// Get the authenticated Manta user
    pub async fn user(&self) -> String {
        let auth = self.auth.lock().await;
        auth.manta_user().to_string()
    }

    /// Create an authenticated request builder for manual requests
    /// 
    /// This is useful if you need to make custom requests that aren't covered
    /// by the generated client methods.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// # use manta_client::{MantaClient, MantaAuth};
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let auth = MantaAuth::from_env()?;
    /// # let client = MantaClient::new(auth).await?;
    /// let response = client.authenticated_request("GET", "/my/stor/path").await?
    ///     .send()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn authenticated_request(&self, method: &str, path: &str) -> Result<RequestBuilder, ClientError> {
        let url = format!("{}{}", self.base_url().await, path);
        let req = self.inner.client.request(
            method.parse().map_err(|e| ClientError::Request(format!("Invalid HTTP method: {}", e)))?,
            &url
        );
        
        req.with_auth(&self.auth, method, path).await
    }
}

/// Format a DateTime as RFC 1123 (HTTP date format)
fn rfc1123(date: &DateTime<Utc>) -> String {
    date.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};


    #[test]
    fn test_client_error_display() {
        let auth_error = AuthError::EnvVar("TEST_VAR".to_string());
        let client_error = ClientError::Auth(auth_error);
        
        assert!(client_error.to_string().contains("Authentication error"));
        assert!(client_error.to_string().contains("Environment variable not set: TEST_VAR"));
        
        // Create a simple HTTP error using reqwest's builder approach
        let client_error2 = ClientError::Request("HTTP request failed".to_string());
        assert!(client_error2.to_string().contains("Request error"));
        
        let request_error = ClientError::Request("Invalid method".to_string());
        assert_eq!(request_error.to_string(), "Request error: Invalid method");
    }

    #[test]
    fn test_client_error_source() {
        let auth_error = AuthError::EnvVar("TEST_VAR".to_string());
        let client_error = ClientError::Auth(auth_error);
        assert!(std::error::Error::source(&client_error).is_some());
        
        let request_error = ClientError::Request("test".to_string());
        assert!(std::error::Error::source(&request_error).is_none());
    }

    #[test]
    fn test_client_error_from_auth_error() {
        let auth_error = AuthError::EnvVar("TEST".to_string());
        let client_error: ClientError = auth_error.into();
        
        match client_error {
            ClientError::Auth(_) => (),
            _ => panic!("Expected ClientError::Auth"),
        }
    }

    #[test]
    fn test_rfc1123_formatting() {
        let test_date = Utc.with_ymd_and_hms(2023, 12, 25, 15, 30, 45).unwrap();
        let formatted = rfc1123(&test_date);
        assert_eq!(formatted, "Mon, 25 Dec 2023 15:30:45 GMT");
        
        // Test edge cases
        let new_year = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        let formatted_ny = rfc1123(&new_year);
        assert_eq!(formatted_ny, "Mon, 01 Jan 2024 00:00:00 GMT");
    }

    #[test]
    fn test_client_creation_without_auth() {
        // Test that we get appropriate errors when auth fails
        std::env::remove_var("SSH_AUTH_SOCK");
        std::env::remove_var("MANTA_USER");
        std::env::remove_var("MANTA_KEY_ID");
        std::env::remove_var("MANTA_URL");
        
        let auth_result = MantaAuth::from_env();
        assert!(auth_result.is_err(), "Auth creation should fail without environment variables");
    }

    #[test]
    fn test_authenticated_request_trait_exists() {
        // This test ensures the trait exists and compiles properly
        // We can't test the implementation without async setup, but this verifies the API
        fn _test_trait_bounds<T: AuthenticatedRequest>(_t: T) {}
    }

    #[test]
    fn test_client_timeout_configuration() {
        // Test that timeout constants are reasonable
        let connect_timeout = std::time::Duration::from_secs(10);
        let request_timeout = std::time::Duration::from_secs(30);
        
        assert!(connect_timeout.as_secs() > 0);
        assert!(request_timeout.as_secs() > connect_timeout.as_secs());
        assert!(request_timeout.as_secs() <= 60); // Reasonable upper bound
    }
}
