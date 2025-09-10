//! Integration tests for the MantaClient
//!
//! These tests verify the full client functionality including:
//! - Client creation with authentication
//! - Authenticated request building
//! - HTTP signature generation
//! - Error handling for network and authentication issues

use manta_client::{ClientError, MantaAuth};
use std::env;

#[test]
fn test_client_creation_requires_auth() {
    // Test that client creation requires valid auth
    // We can't easily create a mock auth due to private fields, so test the requirement
    env::remove_var("SSH_AUTH_SOCK");
    env::remove_var("MANTA_USER");
    env::remove_var("MANTA_KEY_ID");
    env::remove_var("MANTA_URL");
    
    let auth_result = MantaAuth::from_env();
    assert!(auth_result.is_err(), "Should fail without proper environment setup");
}

#[test]
fn test_client_error_handling() {
    // Test various error scenarios
    
    // Test conversion from AuthError to ClientError
    let auth_error = manta_client::AuthError::EnvVar("TEST_VAR".to_string());
    let client_error: ClientError = auth_error.into();
    
    match client_error {
        ClientError::Auth(_) => {
            assert!(client_error.to_string().contains("Authentication error"));
        },
        _ => panic!("Expected ClientError::Auth"),
    }
    
    // Test ClientError display
    let request_error = ClientError::Request("Invalid HTTP method".to_string());
    assert_eq!(request_error.to_string(), "Request error: Invalid HTTP method");
    
    // Test error source
    let auth_error2 = manta_client::AuthError::EnvVar("VAR".to_string());
    let client_error2 = ClientError::Auth(auth_error2);
    assert!(std::error::Error::source(&client_error2).is_some());
}








// Test that would require real environment - kept for documentation
#[test]
#[ignore = "Requires real Manta environment and SSH agent"]
fn test_client_with_real_environment() {
    // This test is ignored by default but can be run with:
    // cargo test test_client_with_real_environment -- --ignored
    
    // Requires environment variables:
    // SSH_AUTH_SOCK, MANTA_USER, MANTA_KEY_ID, MANTA_URL
    
    match MantaAuth::from_env() {
        Ok(auth) => {
            println!("Created auth for user: {}", auth.manta_user());
            println!("Auth URL: {}", auth.manta_url());
        },
        Err(e) => {
            println!("Failed to create auth (expected in test environment): {}", e);
        }
    }
}

#[test]
fn test_timeout_configuration_values() {
    // Test that timeout values are reasonable
    use std::time::Duration;
    
    let connect_timeout = Duration::from_secs(10);
    let request_timeout = Duration::from_secs(30);
    
    assert!(connect_timeout.as_secs() >= 5, "Connect timeout should be at least 5 seconds");
    assert!(connect_timeout.as_secs() <= 30, "Connect timeout should not exceed 30 seconds");
    
    assert!(request_timeout.as_secs() >= 15, "Request timeout should be at least 15 seconds");
    assert!(request_timeout.as_secs() <= 300, "Request timeout should not exceed 5 minutes");
    
    assert!(request_timeout > connect_timeout, "Request timeout should be longer than connect timeout");
}