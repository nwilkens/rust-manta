//! # Basic Usage Example
//!
//! This example demonstrates the fundamental usage patterns of the rust-manta client library.
//! It covers authentication setup, client creation, error handling, and making a simple 
//! authenticated request.
//!
//! This serves as the primary getting-started example and shows patterns that should be
//! followed in real applications.
//!
//! ## Required Environment Variables
//!
//! - `SSH_AUTH_SOCK`: Path to SSH agent socket (usually set automatically)
//! - `MANTA_USER`: Your Manta account username
//! - `MANTA_KEY_ID`: SSH key fingerprint (MD5 or SHA256 format)
//! - `MANTA_URL`: Manta service base URL
//!
//! ## Usage
//!
//! ```bash
//! cargo run --example basic_usage
//! ```

use manta_client::{MantaAuth, MantaClient, ClientError};
use std::error::Error as StdError;

#[tokio::main]
async fn main() -> Result<(), Box<dyn StdError>> {
    println!("Manta Client Basic Usage Example");
    println!("================================\n");
    
    // Step 1: Set up authentication from environment variables
    let auth = create_auth().await?;
    
    // Step 2: Create authenticated client
    let client = create_client(auth).await?;
    
    // Step 3: Demonstrate basic client usage
    demonstrate_client_usage(&client).await?;
    
    // Step 4: Show how to make a custom authenticated request
    demonstrate_custom_request(&client).await?;
    
    println!("\n✅ Example completed successfully!");
    println!("The client is ready for use in your application.");
    
    Ok(())
}

/// Create and validate authentication from environment variables
async fn create_auth() -> Result<MantaAuth, Box<dyn StdError>> {
    println!("🔐 Setting up authentication...");
    
    match MantaAuth::from_env() {
        Ok(auth) => {
            println!("✓ Successfully loaded authentication from environment");
            println!("  • Manta URL: {}", auth.manta_url());
            println!("  • Manta User: {}", auth.manta_user());
            Ok(auth)
        }
        Err(e) => {
            eprintln!("✗ Authentication setup failed: {}", e);
            print_setup_help();
            Err(e.into())
        }
    }
}

/// Create the authenticated Manta client
async fn create_client(auth: MantaAuth) -> Result<MantaClient, Box<dyn StdError>> {
    println!("\n🌐 Creating authenticated client...");
    
    match MantaClient::new(auth).await {
        Ok(client) => {
            println!("✓ Successfully created authenticated Manta client");
            println!("  • Base URL: {}", client.base_url().await);
            println!("  • User: {}", client.user().await);
            Ok(client)
        }
        Err(e) => {
            eprintln!("✗ Failed to create Manta client: {}", e);
            
            // Provide specific error guidance
            if let ClientError::Auth(auth_err) = &e {
                eprintln!("  → This is an authentication error: {}", auth_err);
                print_auth_troubleshooting();
            }
            
            Err(e.into())
        }
    }
}

/// Demonstrate basic client functionality
async fn demonstrate_client_usage(client: &MantaClient) -> Result<(), Box<dyn StdError>> {
    println!("\n📚 Demonstrating client capabilities...");
    
    // Access the underlying generated client
    let _progenitor_client = client.client();
    println!("✓ Generated Progenitor client is accessible");
    
    // Show client information
    println!("✓ Client ready with the following configuration:");
    println!("  • Service URL: {}", client.base_url().await);
    println!("  • Authenticated User: {}", client.user().await);
    
    Ok(())
}

/// Demonstrate how to make custom authenticated requests
async fn demonstrate_custom_request(client: &MantaClient) -> Result<(), Box<dyn StdError>> {
    println!("\n🔧 Demonstrating custom authenticated requests...");
    
    // Example of creating a custom authenticated request builder
    // Note: We're not actually sending this request to avoid requiring specific directories
    let user = client.user().await;
    let test_path = format!("/{}/stor", user);
    
    match client.authenticated_request("GET", &test_path).await {
        Ok(_request_builder) => {
            println!("✓ Successfully created authenticated request builder for: {}", test_path);
            println!("  • Method: GET");
            println!("  • Path: {}", test_path);
            println!("  • Authentication headers: Auto-added");
            println!("  • Ready to call .send().await to execute");
        }
        Err(e) => {
            eprintln!("✗ Failed to create authenticated request: {}", e);
            return Err(e.into());
        }
    }
    
    Ok(())
}

/// Print helpful setup information
fn print_setup_help() {
    eprintln!("\n📋 Environment Setup Required:");
    eprintln!("  The Manta client requires these environment variables:");
    eprintln!();
    eprintln!("  SSH_AUTH_SOCK     Path to SSH agent socket");
    eprintln!("                    (Usually set automatically by your shell)");
    eprintln!();
    eprintln!("  MANTA_USER        Your Manta account username");
    eprintln!("                    Example: export MANTA_USER=\"john.doe\"");
    eprintln!();
    eprintln!("  MANTA_KEY_ID      Your SSH key fingerprint");
    eprintln!("                    Get with: ssh-add -l -E sha256");
    eprintln!("                    Example: export MANTA_KEY_ID=\"SHA256:ABC123...\"");
    eprintln!();
    eprintln!("  MANTA_URL         Manta service endpoint URL");
    eprintln!("                    Example: export MANTA_URL=\"https://us-central.manta.mnx.io\"");
    eprintln!();
}

/// Print authentication troubleshooting information
fn print_auth_troubleshooting() {
    eprintln!("\n🔧 Authentication Troubleshooting:");
    eprintln!("  1. Check if SSH agent is running:");
    eprintln!("     ssh-add -l");
    eprintln!();
    eprintln!("  2. List keys with fingerprints:");
    eprintln!("     ssh-add -l -E sha256");
    eprintln!();
    eprintln!("  3. Add your key if missing:");
    eprintln!("     ssh-add ~/.ssh/id_rsa");
    eprintln!();
    eprintln!("  4. Verify environment variables:");
    eprintln!("     echo $MANTA_USER");
    eprintln!("     echo $MANTA_KEY_ID");
    eprintln!("     echo $MANTA_URL");
}