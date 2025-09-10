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

impl std::error::Error for AuthError {}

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