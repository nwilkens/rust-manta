use manta_client::{MantaAuth, ClientError};

#[tokio::test]
async fn test_client_creation_without_env() {
    // This test verifies that the client creation fails gracefully
    // when environment variables are not set
    
    // Clear environment variables to ensure clean test
    std::env::remove_var("SSH_AUTH_SOCK");
    std::env::remove_var("MANTA_USER");
    std::env::remove_var("MANTA_KEY_ID");
    std::env::remove_var("MANTA_URL");
    
    // Try to create auth - should fail
    let auth_result = MantaAuth::from_env();
    assert!(auth_result.is_err(), "Should fail when environment variables are not set");
    
    // Verify error message contains expected information
    if let Err(error) = auth_result {
        assert!(error.to_string().contains("Environment variable not set"), 
               "Error should mention missing environment variable: {}", error);
    }
}

#[test]
fn test_client_error_display() {
    // Test that our error types display correctly
    let auth_error = manta_client::AuthError::EnvVar("TEST_VAR".to_string());
    let client_error = ClientError::Auth(auth_error);
    
    let error_msg = client_error.to_string();
    assert!(error_msg.contains("Authentication error"));
    assert!(error_msg.contains("Environment variable not set: TEST_VAR"));
}

// Integration test with real environment - uncomment to test with actual credentials
// #[tokio::test] 
// async fn test_with_real_env() {
//     use manta_client::MantaClient;
//     
//     let auth = MantaAuth::from_env().expect("Environment variables should be set for integration test");
//     let client = MantaClient::new(auth).await.expect("Should create client successfully");
//     
//     // Verify basic functionality
//     assert!(!client.base_url().await.is_empty());
//     assert!(!client.user().await.is_empty());
//     
//     // Verify we can access the underlying client
//     let _progenitor_client = client.client();
// }