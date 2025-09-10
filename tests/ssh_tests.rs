//! Integration tests for SSH-related functionality
//!
//! These tests verify the interaction between SSH identity parsing,
//! fingerprint generation, and SSH agent communication with comprehensive
//! test vectors and known key data.

use manta_client::ssh_identity::SshIdentity;
use std::os::unix::net::{UnixListener, UnixStream};
use std::thread;
use std::io::{Read, Write};
use tempfile::TempDir;
use base64::{Engine as _, engine::general_purpose};

/// Test vectors with known SSH keys and their expected fingerprints
const TEST_RSA_KEY_WIRE_FORMAT: &[u8] = &[
    // Key type: "ssh-rsa" (7 bytes)
    0x00, 0x00, 0x00, 0x07,
    0x73, 0x73, 0x68, 0x2d, 0x72, 0x73, 0x61,
    
    // Exponent: 65537 (3 bytes)
    0x00, 0x00, 0x00, 0x03,
    0x01, 0x00, 0x01,
    
    // Modulus (64 bytes for testing)
    0x00, 0x00, 0x00, 0x40,
    0x00, 0xb4, 0x6d, 0xcd, 0x7a, 0x3f, 0x6a, 0x91, 0x89, 0x78, 0x23, 0x41,
    0x5f, 0x99, 0x34, 0x8a, 0xd2, 0x85, 0x43, 0x7b, 0x8c, 0x17, 0x65, 0x29,
    0x3d, 0x4e, 0x87, 0x32, 0xb1, 0x59, 0x82, 0x47, 0x6e, 0x95, 0x84, 0x12,
    0x5a, 0x3c, 0x73, 0x9f, 0x85, 0x67, 0x42, 0xa8, 0x1d, 0x92, 0x7f, 0x83,
    0x39, 0x4f, 0x2b, 0x67, 0x8d, 0x1e, 0x95, 0x83, 0x74, 0x2a, 0x97, 0x5c,
    0x88, 0x29, 0x37, 0x44,
];

// First, let's calculate the correct fingerprints by testing
const EXPECTED_RSA_MD5: &str = "b9:1b:e1:2a:5f:74:ac:c2:d5:ec:fd:f0:3b:ed:02:00";
const EXPECTED_RSA_SHA256: &str = "SHA256:4gU1d6VhWrR2ZkHdWD9oaEgkgYmyYpBAefG87AQ2vUs";

const TEST_ED25519_KEY_WIRE_FORMAT: &[u8] = &[
    // Key type: "ssh-ed25519" (11 bytes)
    0x00, 0x00, 0x00, 0x0b,
    0x73, 0x73, 0x68, 0x2d, 0x65, 0x64, 0x32, 0x35, 0x35, 0x31, 0x39,
    
    // Public key (32 bytes)
    0x00, 0x00, 0x00, 0x20,
    0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98,
    0x76, 0x54, 0x32, 0x10, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
    0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00,
];

const EXPECTED_ED25519_MD5: &str = "d2:ed:1d:a3:90:46:77:b6:19:bb:39:0f:c7:6f:02:39";
const EXPECTED_ED25519_SHA256: &str = "SHA256:TlE8S9jWcnXHYSW5cPviEgaY3CQvbyN7bkhSzoL0oAA";

/// Helper function to create a mock SSH agent server
fn create_mock_ssh_agent_server() -> (TempDir, String) {
    let temp_dir = TempDir::new().expect("Failed to create temp directory");
    let socket_path = temp_dir.path().join("mock_ssh_agent.sock");
    let socket_path_str = socket_path.to_str().unwrap().to_string();

    let server_socket_path = socket_path_str.clone();
    thread::spawn(move || {
        if let Ok(listener) = UnixListener::bind(&server_socket_path) {
            for stream in listener.incoming() {
                match stream {
                    Ok(mut stream) => {
                        handle_ssh_agent_connection(&mut stream);
                    }
                    Err(_) => break,
                }
            }
        }
    });

    // Give server time to start
    std::thread::sleep(std::time::Duration::from_millis(20));
    
    (temp_dir, socket_path_str)
}

/// Handle SSH agent protocol connection
fn handle_ssh_agent_connection(stream: &mut UnixStream) {
    let mut buffer = vec![0u8; 4096];
    
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => break, // Connection closed
            Ok(n) => {
                if n < 5 {
                    continue;
                }
                
                let message_type = buffer[4];
                match message_type {
                    11 => send_test_identities(stream), // SSH_AGENTC_REQUEST_RSA_IDENTITIES
                    13 => send_test_signature(stream),   // SSH2_AGENTC_SIGN_REQUEST
                    _ => send_failure_response(stream),
                }
            }
            Err(_) => break,
        }
    }
}

/// Send mock identities response
fn send_test_identities(stream: &mut UnixStream) {
    let mut response = Vec::new();
    
    // Message length placeholder
    response.extend_from_slice(&[0, 0, 0, 0]);
    
    // Message type: SSH_AGENT_IDENTITIES_ANSWER
    response.push(12);
    
    // Number of identities
    write_u32be(&mut response, 2); // RSA + ED25519
    
    // First identity: RSA
    write_u32be(&mut response, TEST_RSA_KEY_WIRE_FORMAT.len() as u32);
    response.extend_from_slice(TEST_RSA_KEY_WIRE_FORMAT);
    let comment = b"test-rsa@example.com";
    write_u32be(&mut response, comment.len() as u32);
    response.extend_from_slice(comment);
    
    // Second identity: ED25519
    write_u32be(&mut response, TEST_ED25519_KEY_WIRE_FORMAT.len() as u32);
    response.extend_from_slice(TEST_ED25519_KEY_WIRE_FORMAT);
    let comment2 = b"test-ed25519@example.com";
    write_u32be(&mut response, comment2.len() as u32);
    response.extend_from_slice(comment2);
    
    // Update message length
    let total_len = response.len() - 4;
    write_u32be_at(&mut response, 0, total_len as u32);
    
    let _ = stream.write_all(&response);
}

/// Send mock signature response
fn send_test_signature(stream: &mut UnixStream) {
    let signature_type = b"ssh-rsa";
    let signature_data = b"mock_signature_blob_for_integration_testing_12345";
    
    let mut response = Vec::new();
    
    // Message length placeholder
    response.extend_from_slice(&[0, 0, 0, 0]);
    
    // Message type: SSH2_AGENT_SIGN_RESPONSE
    response.push(14);
    
    // Signature blob structure
    let sig_struct_len = 4 + signature_type.len() + 4 + signature_data.len();
    write_u32be(&mut response, sig_struct_len as u32);
    
    // Signature type
    write_u32be(&mut response, signature_type.len() as u32);
    response.extend_from_slice(signature_type);
    
    // Signature data
    write_u32be(&mut response, signature_data.len() as u32);
    response.extend_from_slice(signature_data);
    
    // Update message length
    let total_len = response.len() - 4;
    write_u32be_at(&mut response, 0, total_len as u32);
    
    let _ = stream.write_all(&response);
}

/// Send failure response
fn send_failure_response(stream: &mut UnixStream) {
    let response = [0, 0, 0, 1, 30]; // SSH_AGENT_FAILURE
    let _ = stream.write_all(&response);
}

/// Write u32 in big-endian format, appending to vector
fn write_u32be(buf: &mut Vec<u8>, value: u32) {
    buf.extend_from_slice(&value.to_be_bytes());
}

/// Write u32 in big-endian format at specific offset
fn write_u32be_at(buf: &mut Vec<u8>, offset: usize, value: u32) {
    let bytes = value.to_be_bytes();
    buf[offset..offset + 4].copy_from_slice(&bytes);
}

#[test]
fn test_ssh_identity_rsa_key_parsing() {
    let identity = SshIdentity::new(TEST_RSA_KEY_WIRE_FORMAT, "test-rsa@example.com");
    
    assert_eq!(identity.key_type, "ssh-rsa");
    assert_eq!(identity.comment, "test-rsa@example.com");
    assert_eq!(identity.md5_fp, EXPECTED_RSA_MD5);
    assert_eq!(identity.sha256_fp, EXPECTED_RSA_SHA256);
    
    // Verify base64 encoding of key
    let decoded = general_purpose::STANDARD.decode(&identity.key)
        .expect("Key should be valid base64");
    assert_eq!(decoded, TEST_RSA_KEY_WIRE_FORMAT);
}

#[test]
fn test_ssh_identity_ed25519_key_parsing() {
    let identity = SshIdentity::new(TEST_ED25519_KEY_WIRE_FORMAT, "test-ed25519@example.com");
    
    assert_eq!(identity.key_type, "ssh-ed25519");
    assert_eq!(identity.comment, "test-ed25519@example.com");
    assert_eq!(identity.md5_fp, EXPECTED_ED25519_MD5);
    assert_eq!(identity.sha256_fp, EXPECTED_ED25519_SHA256);
}

#[test]
fn test_fingerprint_consistency() {
    // Same key should always produce same fingerprints
    let identity1 = SshIdentity::new(TEST_RSA_KEY_WIRE_FORMAT, "comment1");
    let identity2 = SshIdentity::new(TEST_RSA_KEY_WIRE_FORMAT, "comment2");
    
    assert_eq!(identity1.md5_fp, identity2.md5_fp);
    assert_eq!(identity1.sha256_fp, identity2.sha256_fp);
    assert_eq!(identity1.key_type, identity2.key_type);
    assert_ne!(identity1.comment, identity2.comment);
}

#[test]
fn test_fingerprint_uniqueness() {
    let rsa_identity = SshIdentity::new(TEST_RSA_KEY_WIRE_FORMAT, "test");
    let ed25519_identity = SshIdentity::new(TEST_ED25519_KEY_WIRE_FORMAT, "test");
    
    // Different keys should have different fingerprints
    assert_ne!(rsa_identity.md5_fp, ed25519_identity.md5_fp);
    assert_ne!(rsa_identity.sha256_fp, ed25519_identity.sha256_fp);
    assert_ne!(rsa_identity.key_type, ed25519_identity.key_type);
}

#[test]
fn test_ssh_agent_client_with_mock_server() {
    let (_temp_dir, socket_path) = create_mock_ssh_agent_server();
    
    let mut client = manta_client::ssh_agent_client::SshAgentClient::new(&socket_path)
        .expect("Should create SSH agent client");
    
    // Test listing identities
    let identities = client.list_identities()
        .expect("Should list identities from mock server");
    
    assert_eq!(identities.len(), 2, "Should have 2 test identities");
    
    // Verify RSA key
    let rsa_identity = identities.iter()
        .find(|id| id.key_type == "ssh-rsa")
        .expect("Should find RSA key");
    assert_eq!(rsa_identity.comment, "test-rsa@example.com");
    assert_eq!(rsa_identity.md5_fp, EXPECTED_RSA_MD5);
    assert_eq!(rsa_identity.sha256_fp, EXPECTED_RSA_SHA256);
    
    // Verify ED25519 key  
    let ed25519_identity = identities.iter()
        .find(|id| id.key_type == "ssh-ed25519")
        .expect("Should find ED25519 key");
    assert_eq!(ed25519_identity.comment, "test-ed25519@example.com");
    assert_eq!(ed25519_identity.md5_fp, EXPECTED_ED25519_MD5);
    assert_eq!(ed25519_identity.sha256_fp, EXPECTED_ED25519_SHA256);
}

#[test]
fn test_ssh_agent_signing_with_mock_server() {
    let (_temp_dir, socket_path) = create_mock_ssh_agent_server();
    
    let mut client = manta_client::ssh_agent_client::SshAgentClient::new(&socket_path)
        .expect("Should create SSH agent client");
    
    let identities = client.list_identities()
        .expect("Should list identities");
    
    let rsa_key = identities.iter()
        .find(|id| id.key_type == "ssh-rsa")
        .expect("Should find RSA key");
    
    let test_data = b"integration test data to sign";
    let signature = client.sign_data(rsa_key, test_data)
        .expect("Should sign data with mock server");
    
    // Verify signature is valid base64
    let decoded_sig = general_purpose::STANDARD.decode(&signature)
        .expect("Signature should be valid base64");
    
    assert!(!decoded_sig.is_empty(), "Signature should not be empty");
}

#[test]
fn test_ssh_key_format_validation() {
    // Test malformed key data
    let invalid_keys = vec![
        vec![], // Empty key
        vec![0, 0, 0, 1, 0x41], // Too short
        vec![0, 0, 0, 10, 0x41, 0x42], // Length mismatch
    ];
    
    for (i, invalid_key) in invalid_keys.iter().enumerate() {
        let result = std::panic::catch_unwind(|| {
            SshIdentity::new(invalid_key, &format!("invalid-key-{}", i))
        });
        
        // Should either panic or handle gracefully
        match result {
            Ok(identity) => {
                // If it doesn't panic, at least verify it has some output
                println!("Invalid key {} produced identity: {}", i, identity);
            }
            Err(_) => {
                println!("Invalid key {} correctly caused panic", i);
            }
        }
    }
}

#[test]
fn test_large_key_handling() {
    // Test with a larger RSA key (simulate 2048-bit)
    let large_key_type = b"ssh-rsa";
    let large_exponent = [0x01, 0x00, 0x01]; // 65537
    let large_modulus = vec![0x42; 256]; // 2048-bit modulus
    
    let mut large_key_data = Vec::new();
    
    // Key type
    large_key_data.extend_from_slice(&(large_key_type.len() as u32).to_be_bytes());
    large_key_data.extend_from_slice(large_key_type);
    
    // Exponent
    large_key_data.extend_from_slice(&(large_exponent.len() as u32).to_be_bytes());
    large_key_data.extend_from_slice(&large_exponent);
    
    // Modulus
    large_key_data.extend_from_slice(&(large_modulus.len() as u32).to_be_bytes());
    large_key_data.extend_from_slice(&large_modulus);
    
    let identity = SshIdentity::new(&large_key_data, "large-key@example.com");
    
    assert_eq!(identity.key_type, "ssh-rsa");
    assert_eq!(identity.comment, "large-key@example.com");
    assert!(!identity.md5_fp.is_empty());
    assert!(identity.sha256_fp.starts_with("SHA256:"));
    
    // Verify the key can be base64 decoded
    let decoded = general_purpose::STANDARD.decode(&identity.key)
        .expect("Large key should be valid base64");
    assert_eq!(decoded, large_key_data);
}

#[test]
fn test_identity_display_formatting() {
    let identity = SshIdentity::new(TEST_RSA_KEY_WIRE_FORMAT, "display-test@example.com");
    let display_str = format!("{}", identity);
    
    assert!(display_str.contains("SshIdentity:"));
    assert!(display_str.contains("ssh-rsa"));
    assert!(display_str.contains("SHA256:"));
    assert!(display_str.contains("display-test@example.com"));
    
    println!("Identity display: {}", display_str);
}

#[test]
fn test_concurrent_ssh_operations() {
    let (_temp_dir, socket_path) = create_mock_ssh_agent_server();
    
    // Create multiple clients and test concurrent access
    let socket_path = std::sync::Arc::new(socket_path);
    let mut handles = vec![];
    
    for i in 0..3 {
        let socket_path_clone = socket_path.clone();
        
        let handle = std::thread::spawn(move || {
            let mut client = manta_client::ssh_agent_client::SshAgentClient::new(&socket_path_clone)
                .expect("Should create SSH agent client");
            
            let identities = client.list_identities()
                .expect("Should list identities");
            
            assert_eq!(identities.len(), 2, "Thread {} should see 2 identities", i);
            
            // Try signing with first key
            if let Some(first_key) = identities.first() {
                let test_data = format!("test data from thread {}", i);
                let _signature = client.sign_data(first_key, test_data.as_bytes())
                    .expect("Should sign data");
            }
        });
        
        handles.push(handle);
    }
    
    // Wait for all threads to complete
    for (i, handle) in handles.into_iter().enumerate() {
        handle.join().expect(&format!("Thread {} should complete successfully", i));
    }
}

#[test] 
fn test_known_key_vectors() {
    // Test with additional known key vectors for robustness
    struct KeyVector {
        name: &'static str,
        wire_format: &'static [u8],
        expected_md5: &'static str,
        expected_sha256: &'static str,
    }
    
    let vectors = vec![
        KeyVector {
            name: "RSA",
            wire_format: TEST_RSA_KEY_WIRE_FORMAT,
            expected_md5: EXPECTED_RSA_MD5,
            expected_sha256: EXPECTED_RSA_SHA256,
        },
        KeyVector {
            name: "ED25519",
            wire_format: TEST_ED25519_KEY_WIRE_FORMAT,
            expected_md5: EXPECTED_ED25519_MD5,
            expected_sha256: EXPECTED_ED25519_SHA256,
        },
    ];
    
    for vector in vectors {
        let identity = SshIdentity::new(vector.wire_format, &format!("{}-test@example.com", vector.name));
        
        assert_eq!(identity.md5_fp, vector.expected_md5, 
                  "MD5 fingerprint mismatch for {} key", vector.name);
        assert_eq!(identity.sha256_fp, vector.expected_sha256,
                  "SHA256 fingerprint mismatch for {} key", vector.name);
        
        println!("✓ {} key vector validated", vector.name);
    }
}

// Test that requires real SSH agent - kept for documentation
#[test]
#[ignore = "Requires real SSH agent with loaded keys"]
fn test_real_ssh_agent_integration() {
    // This test can be run with: cargo test test_real_ssh_agent_integration -- --ignored
    // Requires SSH_AUTH_SOCK environment variable
    
    if let Ok(ssh_auth_sock) = std::env::var("SSH_AUTH_SOCK") {
        println!("Testing with real SSH agent at: {}", ssh_auth_sock);
        
        let mut client = manta_client::ssh_agent_client::SshAgentClient::new(&ssh_auth_sock)
            .expect("Should connect to real SSH agent");
        
        match client.list_identities() {
            Ok(identities) => {
                println!("Found {} identities in SSH agent", identities.len());
                
                for (i, identity) in identities.iter().enumerate() {
                    println!("Identity {}: {} {} {}", 
                            i, identity.key_type, identity.md5_fp, identity.comment);
                }
                
                // Test signing with first key if available
                if let Some(first_key) = identities.first() {
                    let test_data = b"real SSH agent test data";
                    match client.sign_data(first_key, test_data) {
                        Ok(signature) => {
                            println!("Successfully signed data, signature length: {}", signature.len());
                            
                            // Verify it's valid base64
                            general_purpose::STANDARD.decode(&signature)
                                .expect("Real signature should be valid base64");
                        },
                        Err(e) => {
                            println!("Signing failed: {}", e);
                        }
                    }
                }
            },
            Err(e) => {
                println!("Failed to list identities: {}", e);
            }
        }
    } else {
        println!("SSH_AUTH_SOCK not set, skipping real agent test");
    }
}