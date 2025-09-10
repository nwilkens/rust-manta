//! # List Directory Example
//!
//! This example demonstrates how to list the contents of a Manta directory using
//! the rust-manta client library. It shows proper error handling, authentication
//! setup, and how to work with the generated client methods.
//!
//! ## Required Environment Variables
//!
//! Before running this example, ensure the following environment variables are set:
//!
//! - `SSH_AUTH_SOCK`: Path to SSH agent socket (usually set automatically)
//! - `MANTA_USER`: Your Manta account username
//! - `MANTA_KEY_ID`: SSH key fingerprint (MD5 or SHA256 format)
//! - `MANTA_URL`: Manta service base URL (e.g., "https://us-central.manta.mnx.io")
//!
//! ## Usage
//!
//! ```bash
//! # Set up environment variables
//! export MANTA_USER="your-username"
//! export MANTA_KEY_ID="SHA256:your-key-fingerprint-here"
//! export MANTA_URL="https://us-central.manta.mnx.io"
//! 
//! # Run the example
//! cargo run --example list_directory
//! ```
//!
//! ## Example Output
//!
//! ```text
//! Manta Directory Listing Example
//! ✓ Successfully authenticated with Manta
//! ✓ Listing contents of /your-username/stor/
//! 
//! Directory contents:
//! - logs/               (directory)
//! - data/              (directory) 
//! - README.txt         (object, 1.2 KB)
//! - backup.tar.gz      (object, 15.6 MB)
//! 
//! Found 2 directories and 2 objects
//! ```

use manta_client::{MantaAuth, MantaClient, ClientError};
use std::env;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("Manta Directory Listing Example");
    println!("==============================\n");
    
    // Get optional directory path from command line arguments
    let args: Vec<String> = env::args().collect();
    let directory_path = if args.len() > 1 {
        args[1].clone()
    } else {
        "stor".to_string() // Default to user's stor directory
    };
    
    // Set up authentication from environment variables
    let auth = match MantaAuth::from_env() {
        Ok(auth) => {
            println!("✓ Successfully authenticated with Manta");
            println!("  - User: {}", auth.manta_user());
            println!("  - Service URL: {}", auth.manta_url());
            auth
        }
        Err(e) => {
            eprintln!("✗ Authentication failed: {}", e);
            print_environment_help();
            return Err(e.into());
        }
    };
    
    // Create authenticated client
    let client = match MantaClient::new(auth).await {
        Ok(client) => {
            println!("✓ Successfully created authenticated client");
            client
        }
        Err(e) => {
            eprintln!("✗ Failed to create client: {}", e);
            return Err(e.into());
        }
    };
    
    // Get the full path for the directory listing
    let user = client.user().await;
    let full_path = if directory_path.starts_with('/') {
        directory_path.clone()
    } else {
        format!("/{}/{}", user, directory_path)
    };
    
    println!("✓ Listing contents of {}\n", full_path);
    
    // List directory contents
    match list_directory_contents(&client, &full_path).await {
        Ok((directories, objects)) => {
            println!("Directory contents:");
            
            // Display directories first
            for dir in &directories {
                println!("  📁 {}/", dir);
            }
            
            // Then display objects
            for obj in &objects {
                println!("  📄 {}", obj);
            }
            
            println!("\nSummary: {} directories, {} objects", directories.len(), objects.len());
        }
        Err(e) => {
            eprintln!("✗ Failed to list directory: {}", e);
            
            // Provide helpful error context
            if let Some(client_err) = e.downcast_ref::<ClientError>() {
                match client_err {
                    ClientError::Http(reqwest_err) => {
                        if let Some(status) = reqwest_err.status() {
                            match status.as_u16() {
                                404 => eprintln!("  → Directory '{}' does not exist", full_path),
                                403 => eprintln!("  → Access denied to directory '{}'", full_path),
                                401 => eprintln!("  → Authentication failed - check your credentials"),
                                _ => eprintln!("  → HTTP {} error", status),
                            }
                        }
                    }
                    ClientError::Auth(auth_err) => {
                        eprintln!("  → Authentication error: {}", auth_err);
                        print_auth_troubleshooting();
                    }
                    ClientError::Request(msg) => {
                        eprintln!("  → Request error: {}", msg);
                    }
                }
            }
            
            return Err(e);
        }
    }
    
    Ok(())
}

/// List directory contents and return separate vectors of directories and objects
async fn list_directory_contents(
    client: &MantaClient, 
    path: &str
) -> Result<(Vec<String>, Vec<String>), Box<dyn std::error::Error>> {
    
    // Extract account from path (first component after leading slash)
    let path_parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if path_parts.is_empty() {
        return Err("Invalid path: must contain account name".into());
    }
    
    let account = path_parts[0];
    
    // Note: The current API only supports listing the root stor directory
    // For this minimal API version, we can only list /{account}/stor
    if path_parts.len() > 2 || (path_parts.len() == 2 && path_parts[1] != "stor") {
        return Err(
            "Current API only supports listing the root stor directory. Try: /username/stor"
                .into()
        );
    }
    
    // Use the generated client to list directory contents
    let response = client
        .client()
        .list_directory()
        .account(account)
        .send()
        .await?;
    
    let entries = response.into_inner();
    let mut directories = Vec::new();
    let mut objects = Vec::new();
    
    // Separate directories from objects
    for entry in entries {
        match entry.type_ {
            manta_client::DirectoryEntryType::Directory => {
                directories.push(entry.name);
            }
            manta_client::DirectoryEntryType::Object => {
                objects.push(entry.name);
            }
        }
    }
    
    // Sort both vectors for consistent output
    directories.sort();
    objects.sort();
    
    Ok((directories, objects))
}

/// Print help information about required environment variables
fn print_environment_help() {
    eprintln!("\n📋 Required Environment Variables:");
    eprintln!("   SSH_AUTH_SOCK     Path to SSH agent socket (usually automatic)");
    eprintln!("   MANTA_USER        Your Manta account username");
    eprintln!("   MANTA_KEY_ID      SSH key fingerprint (MD5 or SHA256)");
    eprintln!("   MANTA_URL         Manta service URL");
    eprintln!("\n💡 Example setup:");
    eprintln!("   export MANTA_USER=\"myuser\"");
    eprintln!("   export MANTA_KEY_ID=\"SHA256:abcd1234...\"");
    eprintln!("   export MANTA_URL=\"https://us-central.manta.mnx.io\"");
}

/// Print authentication troubleshooting tips
fn print_auth_troubleshooting() {
    eprintln!("\n🔧 Authentication Troubleshooting:");
    eprintln!("   • Ensure SSH agent is running: ssh-add -l");
    eprintln!("   • Check key fingerprint: ssh-add -l -E sha256");
    eprintln!("   • Verify key is loaded: ssh-add /path/to/your/key");
    eprintln!("   • Test SSH agent: ssh-add -T ~/.ssh/id_rsa");
}