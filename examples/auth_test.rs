//! # Authentication Test Example
//!
//! This example provides comprehensive authentication testing and verification for the
//! rust-manta client library. It's designed to help debug authentication issues and
//! verify that all components of the authentication chain are working correctly.
//!
//! This example is particularly useful when setting up the client for the first time
//! or when troubleshooting authentication problems in production environments.
//!
//! ## Features
//!
//! - Tests SSH agent connectivity
//! - Verifies SSH key availability and fingerprints
//! - Validates environment variable configuration
//! - Shows detailed authentication setup process
//! - Provides specific troubleshooting guidance
//!
//! ## Required Environment Variables
//!
//! - `SSH_AUTH_SOCK`: Path to SSH agent socket
//! - `MANTA_USER`: Your Manta account username
//! - `MANTA_KEY_ID`: SSH key fingerprint (MD5 or SHA256 format)
//! - `MANTA_URL`: Manta service base URL
//!
//! ## Usage
//!
//! ```bash
//! # Run with debug output for maximum detail
//! RUST_LOG=debug cargo run --example auth_test
//! 
//! # Or run normally
//! cargo run --example auth_test
//! ```
//!
//! ## Example Output
//!
//! ```text
//! Manta Authentication Test
//! ========================
//! 
//! ✓ SSH_AUTH_SOCK found: /tmp/ssh-agent.socket
//! ✓ SSH agent is responding
//! ✓ Found 2 identities in SSH agent
//! ✓ Target key found: SHA256:abc123... (rsa-2048)
//! ✓ Environment variables configured correctly
//! ✓ Authentication setup successful
//! ✓ Client creation successful
//! 
//! 🎉 All authentication tests passed!
//! ```

use manta_client::{MantaAuth, MantaClient, ClientError};
use std::env;
use std::process::{Command, Stdio};
use std::error::Error as StdError;

#[tokio::main]
async fn main() -> Result<(), Box<dyn StdError>> {
    println!("Manta Authentication Test");
    println!("========================\n");
    
    // Run comprehensive authentication tests
    run_environment_tests()?;
    run_ssh_agent_tests()?;
    run_authentication_tests().await?;
    run_client_tests().await?;
    
    println!("\n🎉 All authentication tests passed!");
    println!("Your Manta client is properly configured and ready to use.");
    
    Ok(())
}

/// Test environment variable configuration
fn run_environment_tests() -> Result<(), Box<dyn StdError>> {
    println!("🔍 Testing environment configuration...");
    
    let required_vars = [
        ("SSH_AUTH_SOCK", "Path to SSH agent socket"),
        ("MANTA_USER", "Manta account username"),
        ("MANTA_KEY_ID", "SSH key fingerprint"),
        ("MANTA_URL", "Manta service URL"),
    ];
    
    let mut missing_vars = Vec::new();
    
    for (var_name, description) in &required_vars {
        match env::var(var_name) {
            Ok(value) => {
                if value.is_empty() {
                    println!("⚠️  {} is set but empty", var_name);
                    missing_vars.push(*var_name);
                } else {
                    println!("✓ {}: {} ({})", var_name, 
                            if var_name == &"MANTA_KEY_ID" && value.len() > 20 {
                                format!("{}...", &value[..20])
                            } else {
                                value
                            }, description);
                }
            }
            Err(_) => {
                println!("✗ {} not set ({})", var_name, description);
                missing_vars.push(*var_name);
            }
        }
    }
    
    if !missing_vars.is_empty() {
        println!("\n❌ Missing required environment variables: {:?}", missing_vars);
        print_environment_setup_guide();
        return Err("Environment configuration incomplete".into());
    }
    
    println!("✓ All required environment variables are set\n");
    Ok(())
}

/// Test SSH agent connectivity and key availability
fn run_ssh_agent_tests() -> Result<(), Box<dyn StdError>> {
    println!("🔑 Testing SSH agent connectivity...");
    
    // Check if SSH_AUTH_SOCK points to a valid socket
    let ssh_auth_sock = env::var("SSH_AUTH_SOCK")?;
    println!("✓ SSH_AUTH_SOCK found: {}", ssh_auth_sock);
    
    // Test SSH agent with ssh-add -l
    match Command::new("ssh-add")
        .arg("-l")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output() {
        Ok(output) => {
            if output.status.success() {
                let stdout = String::from_utf8_lossy(&output.stdout);
                if stdout.trim().is_empty() || stdout.contains("no identities") {
                    println!("⚠️  SSH agent is running but has no identities loaded");
                    print_ssh_key_loading_guide();
                    return Err("No SSH identities available".into());
                }
                
                println!("✓ SSH agent is responding");
                
                // Count and display identities
                let identity_count = stdout.lines().count();
                println!("✓ Found {} identities in SSH agent", identity_count);
                
                // Show identities (truncated for security)
                for (i, line) in stdout.lines().enumerate() {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 3 {
                        let key_size = parts[0];
                        let fingerprint = if parts[1].len() > 16 {
                            format!("{}...{}", &parts[1][..8], &parts[1][parts[1].len()-8..])
                        } else {
                            parts[1].to_string()
                        };
                        let key_type = parts[2];
                        println!("  {}. {} {} ({})", i + 1, fingerprint, key_size, key_type);
                    }
                }
                
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr);
                println!("✗ SSH agent error: {}", stderr.trim());
                print_ssh_agent_troubleshooting();
                return Err("SSH agent not accessible".into());
            }
        }
        Err(e) => {
            println!("✗ Failed to run ssh-add: {}", e);
            println!("  Make sure OpenSSH client tools are installed");
            return Err(e.into());
        }
    }
    
    // Test for specific key
    let manta_key_id = env::var("MANTA_KEY_ID")?;
    test_specific_key(&manta_key_id)?;
    
    println!("✓ SSH agent tests completed successfully\n");
    Ok(())
}

/// Test for a specific SSH key in the agent
fn test_specific_key(key_id: &str) -> Result<(), Box<dyn StdError>> {
    println!("🎯 Looking for target key: {}...", 
            if key_id.len() > 20 { &key_id[..20] } else { key_id });
    
    // Get fingerprints in different formats
    let outputs = [
        ("MD5", Command::new("ssh-add").arg("-l").arg("-E").arg("md5").output()),
        ("SHA256", Command::new("ssh-add").arg("-l").arg("-E").arg("sha256").output()),
    ];
    
    for (format, result) in outputs {
        match result {
            Ok(output) if output.status.success() => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                for line in stdout.lines() {
                    if line.contains(key_id) {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 3 {
                            println!("✓ Target key found: {} ({} {})", 
                                   key_id, parts[2], parts[0]);
                            return Ok(());
                        }
                    }
                }
            }
            Ok(_) => {
                println!("⚠️  Could not list {} fingerprints", format);
            }
            Err(e) => {
                println!("⚠️  Error getting {} fingerprints: {}", format, e);
            }
        }
    }
    
    println!("✗ Target key '{}' not found in SSH agent", key_id);
    println!("  Available keys are listed above. Make sure:");
    println!("  1. The key is loaded: ssh-add /path/to/your/key");
    println!("  2. MANTA_KEY_ID matches exactly (including SHA256: prefix if present)");
    return Err("Target SSH key not found".into());
}

/// Test Manta authentication setup
async fn run_authentication_tests() -> Result<MantaAuth, Box<dyn StdError>> {
    println!("🔐 Testing Manta authentication setup...");
    
    match MantaAuth::from_env() {
        Ok(auth) => {
            println!("✓ Authentication setup successful");
            println!("  • User: {}", auth.manta_user());
            println!("  • Service: {}", auth.manta_url());
            println!("✓ SSH key validation passed");
            println!("✓ Authentication configuration is valid\n");
            Ok(auth)
        }
        Err(e) => {
            println!("✗ Authentication setup failed: {}", e);
            
            match &e {
                manta_client::AuthError::SshAgent(io_err) => {
                    println!("  → SSH agent communication error: {}", io_err);
                    print_ssh_agent_troubleshooting();
                }
                manta_client::AuthError::KeyNotFound(key_id) => {
                    println!("  → SSH key '{}' not found in agent", key_id);
                    print_ssh_key_loading_guide();
                }
                manta_client::AuthError::EnvVar(var_name) => {
                    println!("  → Environment variable '{}' not set", var_name);
                    print_environment_setup_guide();
                }
                manta_client::AuthError::SigningError(sign_err) => {
                    println!("  → Signing error: {}", sign_err);
                    println!("  → This usually indicates SSH agent communication issues");
                }
            }
            
            Err(e.into())
        }
    }
}

/// Test client creation
async fn run_client_tests() -> Result<(), Box<dyn StdError>> {
    println!("🌐 Testing client creation...");
    
    let auth = MantaAuth::from_env()?;
    
    match MantaClient::new(auth).await {
        Ok(client) => {
            println!("✓ Client creation successful");
            println!("  • Base URL: {}", client.base_url().await);
            println!("  • User: {}", client.user().await);
            
            // Test request builder creation
            let user = client.user().await;
            let test_path = format!("/{}/stor", user);
            
            match client.authenticated_request("GET", &test_path).await {
                Ok(_) => {
                    println!("✓ Authenticated request builder created successfully");
                    println!("  • Request signing is working");
                }
                Err(e) => {
                    println!("⚠️  Request builder creation failed: {}", e);
                    println!("  • Authentication may work but request signing has issues");
                }
            }
            
            Ok(())
        }
        Err(e) => {
            println!("✗ Client creation failed: {}", e);
            
            if let ClientError::Auth(auth_err) = &e {
                println!("  → Authentication error during client creation: {}", auth_err);
            }
            
            Err(e.into())
        }
    }
}

/// Print comprehensive environment setup guide
fn print_environment_setup_guide() {
    println!("\n📋 Environment Setup Guide:");
    println!("   Required environment variables for Manta client:");
    println!();
    println!("   1. SSH_AUTH_SOCK (usually set automatically)");
    println!("      • Points to SSH agent socket");
    println!("      • Check with: echo $SSH_AUTH_SOCK");
    println!();
    println!("   2. MANTA_USER");
    println!("      • Your Manta account username");
    println!("      • Example: export MANTA_USER=\"john.doe\"");
    println!();
    println!("   3. MANTA_KEY_ID");
    println!("      • SSH key fingerprint (MD5 or SHA256)");
    println!("      • Get with: ssh-add -l -E sha256");
    println!("      • Example: export MANTA_KEY_ID=\"SHA256:AAAB3NzaC1yc2E...\"");
    println!();
    println!("   4. MANTA_URL");
    println!("      • Manta service endpoint");
    println!("      • Example: export MANTA_URL=\"https://us-central.manta.mnx.io\"");
}

/// Print SSH agent troubleshooting guide
fn print_ssh_agent_troubleshooting() {
    println!("\n🔧 SSH Agent Troubleshooting:");
    println!("   1. Check if SSH agent is running:");
    println!("      ps aux | grep ssh-agent");
    println!();
    println!("   2. Start SSH agent if not running:");
    println!("      eval $(ssh-agent -s)");
    println!();
    println!("   3. Check SSH_AUTH_SOCK variable:");
    println!("      echo $SSH_AUTH_SOCK");
    println!();
    println!("   4. Test agent connectivity:");
    println!("      ssh-add -l");
}

/// Print SSH key loading guide
fn print_ssh_key_loading_guide() {
    println!("\n🗝️ SSH Key Loading Guide:");
    println!("   1. List current keys:");
    println!("      ssh-add -l");
    println!();
    println!("   2. Add your private key:");
    println!("      ssh-add ~/.ssh/id_rsa");
    println!("      ssh-add ~/.ssh/id_ed25519");
    println!();
    println!("   3. List keys with fingerprints:");
    println!("      ssh-add -l -E sha256");
    println!("      ssh-add -l -E md5");
    println!();
    println!("   4. Make sure MANTA_KEY_ID matches exactly:");
    println!("      export MANTA_KEY_ID=\"SHA256:...\" (copy from ssh-add -l -E sha256)");
}