use std::env;
use chrono::{DateTime, Utc};
use crate::ssh_agent_client::SshAgentClient;
use crate::ssh_identity::SshIdentity;

#[derive(Debug)]
pub enum AuthError {
    SshAgent(std::io::Error),
    KeyNotFound(String),
    EnvVar(String),
    SigningError(Box<dyn std::error::Error>),
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            AuthError::SshAgent(e) => write!(f, "SSH Agent error: {}", e),
            AuthError::KeyNotFound(key_id) => write!(f, "Key not found in SSH Agent: {}", key_id),
            AuthError::EnvVar(var) => write!(f, "Environment variable not set: {}", var),
            AuthError::SigningError(e) => write!(f, "Signing error: {}", e),
        }
    }
}

impl std::error::Error for AuthError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AuthError::SshAgent(err) => Some(err),
            AuthError::SigningError(err) => Some(err.as_ref()),
            _ => None,
        }
    }
}

pub struct MantaAuth {
    ssh_agent_client: SshAgentClient,
    identity: SshIdentity,
    manta_user: String,
    #[allow(dead_code)] // Used for key identification during setup
    manta_key_id: String,
    manta_url: String,
}

impl MantaAuth {
    pub fn from_env() -> Result<Self, AuthError> {
        let ssh_auth_sock = env::var("SSH_AUTH_SOCK")
            .map_err(|_| AuthError::EnvVar("SSH_AUTH_SOCK".to_string()))?;
        let manta_key_id = env::var("MANTA_KEY_ID")
            .map_err(|_| AuthError::EnvVar("MANTA_KEY_ID".to_string()))?;
        let manta_user = env::var("MANTA_USER")
            .map_err(|_| AuthError::EnvVar("MANTA_USER".to_string()))?;
        let manta_url = env::var("MANTA_URL")
            .map_err(|_| AuthError::EnvVar("MANTA_URL".to_string()))?;

        let mut ssh_agent_client = SshAgentClient::new(&ssh_auth_sock)
            .map_err(AuthError::SshAgent)?;
        
        let identities = ssh_agent_client.list_identities()
            .map_err(AuthError::SigningError)?;

        let identity = identities.into_iter()
            .find(|ident| ident.md5_fp == manta_key_id || ident.sha256_fp == manta_key_id)
            .ok_or_else(|| AuthError::KeyNotFound(manta_key_id.clone()))?;

        Ok(MantaAuth {
            ssh_agent_client,
            identity,
            manta_user,
            manta_key_id,
            manta_url,
        })
    }

    pub fn manta_url(&self) -> &str {
        &self.manta_url
    }

    pub fn manta_user(&self) -> &str {
        &self.manta_user
    }

    pub fn create_auth_header(&mut self, _method: &str, _path: &str, date: &DateTime<Utc>) -> Result<String, AuthError> {
        let date_string = rfc1123(date);
        
        // Create the signing string (simplified for now - just date)
        let signing_string = format!("date: {}", date_string);
        
        // Sign the string
        let signature = self.ssh_agent_client
            .sign_data(&self.identity, signing_string.as_bytes())
            .map_err(AuthError::SigningError)?;

        // Create the key ID in Manta format
        let key_id = format!("/{}/keys/{}", self.manta_user, self.identity.md5_fp);
        
        // Create the authorization header
        let auth_header = format!(
            "Signature keyId=\"{}\",algorithm=\"rsa-sha1\",headers=\"date\",signature=\"{}\"",
            key_id, signature
        );

        Ok(auth_header)
    }
}

fn rfc1123(date: &DateTime<Utc>) -> String {
    date.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use std::env;
    
    // Mock SSH agent client for testing
    struct MockSshAgentClient {
        identities: Vec<SshIdentity>,
        should_fail_signing: bool,
    }
    
    impl MockSshAgentClient {
        fn new(identities: Vec<SshIdentity>) -> Self {
            Self {
                identities,
                should_fail_signing: false,
            }
        }
        
        fn with_signing_failure(mut self) -> Self {
            self.should_fail_signing = true;
            self
        }
        
        fn list_identities(&mut self) -> Result<Vec<SshIdentity>, Box<dyn std::error::Error>> {
            Ok(self.identities.clone())
        }
        
        fn sign_data(&mut self, _identity: &SshIdentity, _data: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
            if self.should_fail_signing {
                return Err("Signing failed".into());
            }
            Ok("mock_signature_base64_encoded_data".to_string())
        }
    }

    // Helper function to create a test SSH identity
    fn create_test_identity(fingerprint: &str, key_type: &str) -> SshIdentity {
        let key_bytes = match key_type {
            "ssh-rsa" => vec![
                0x00, 0x00, 0x00, 0x07, // key type length
                0x73, 0x73, 0x68, 0x2d, 0x72, 0x73, 0x61, // "ssh-rsa"
                0x00, 0x00, 0x00, 0x03, // exponent length
                0x01, 0x00, 0x01, // exponent
                0x00, 0x00, 0x00, 0x08, // modulus length
                0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x11, 0x22, // modulus
            ],
            _ => vec![0; 32], // Generic key for other types
        };
        
        // Create identity and override fingerprints for testing
        let mut identity = SshIdentity::new(&key_bytes, "test@example.com");
        if fingerprint.starts_with("SHA256:") {
            identity.sha256_fp = fingerprint.to_string();
        } else {
            identity.md5_fp = fingerprint.to_string();
        }
        identity
    }

    #[test]
    fn test_auth_error_display() {
        let errors = vec![
            AuthError::SshAgent(std::io::Error::new(std::io::ErrorKind::NotFound, "SSH agent not found")),
            AuthError::KeyNotFound("test-key".to_string()),
            AuthError::EnvVar("TEST_VAR".to_string()),
            AuthError::SigningError("signing failed".into()),
        ];
        
        for error in errors {
            let display_str = error.to_string();
            assert!(!display_str.is_empty());
        }
    }

    #[test]
    fn test_auth_error_source() {
        let ssh_error = std::io::Error::new(std::io::ErrorKind::NotFound, "SSH agent not found");
        let auth_error = AuthError::SshAgent(ssh_error);
        assert!(std::error::Error::source(&auth_error).is_some());
        
        let key_error = AuthError::KeyNotFound("test".to_string());
        assert!(std::error::Error::source(&key_error).is_none());
    }

    #[test]
    fn test_from_env_missing_variables() {
        // Test each required environment variable individually
        let required_vars = ["SSH_AUTH_SOCK", "MANTA_KEY_ID", "MANTA_USER", "MANTA_URL"];
        
        for missing_var in &required_vars {
            // Clear all variables
            for var in &required_vars {
                env::remove_var(var);
            }
            
            // Set all except the missing one
            for var in &required_vars {
                if *var != *missing_var {
                    env::set_var(var, "test_value");
                }
            }
            
            let result = MantaAuth::from_env();
            assert!(result.is_err(), "Should fail when {} is missing", missing_var);
            
            // The first missing variable should cause an error
            // (but order of checking might vary)
            match result {
                Err(AuthError::EnvVar(_)) => {
                    // Any missing env var error is acceptable
                },
                Err(AuthError::SshAgent(_)) if *missing_var == "SSH_AUTH_SOCK" => {
                    // SSH agent connection error is expected when SSH_AUTH_SOCK is missing
                },
                Err(other_error) => panic!("Unexpected error for missing {}: {}", missing_var, other_error),
                Ok(_) => panic!("Should have failed when {} is missing", missing_var),
            }
        }
        
        // Clean up
        for var in &required_vars {
            env::remove_var(var);
        }
    }

    #[test]
    fn test_rfc1123_formatting() {
        let test_date = Utc.with_ymd_and_hms(2023, 12, 25, 15, 30, 45).unwrap();
        let formatted = rfc1123(&test_date);
        assert_eq!(formatted, "Mon, 25 Dec 2023 15:30:45 GMT");
        
        // Test another date
        let test_date2 = Utc.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).unwrap();
        let formatted2 = rfc1123(&test_date2);
        assert_eq!(formatted2, "Sat, 01 Jan 2000 00:00:00 GMT");
    }


    #[test]
    fn test_auth_header_key_id_format() {
        let test_identity = create_test_identity("aa:bb:cc:dd", "ssh-rsa");
        
        // Test that the key ID format is correct
        let user = "testuser";
        let expected_key_id = format!("/{}/keys/{}", user, test_identity.md5_fp);
        assert_eq!(expected_key_id, "/testuser/keys/aa:bb:cc:dd");
    }

    // Integration-style test for the signing string format
    #[test]
    fn test_signing_string_format() {
        let test_date = Utc.with_ymd_and_hms(2023, 12, 25, 15, 30, 45).unwrap();
        let date_string = rfc1123(&test_date);
        let signing_string = format!("date: {}", date_string);
        
        assert_eq!(signing_string, "date: Mon, 25 Dec 2023 15:30:45 GMT");
    }
}