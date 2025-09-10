use std::fmt;
use base64::{Engine as _, engine::general_purpose};
use sha2::{Digest, Sha256};
use md5::{Md5};

#[derive(Clone)]
pub struct SshIdentity {
    pub key_type: String,
    pub comment: String,
    pub md5_fp: String,
    pub sha256_fp: String,
    pub raw_key: Vec<u8>,
    #[allow(dead_code)]
    pub key: String,
}

impl SshIdentity {
    pub fn new(bytes: &[u8], comment: &str) -> SshIdentity {
        // The type of the key is held in the key itself.. extract it here
        let type_len = read_u32be(&bytes, 0) as usize;
        let t = read_string(&bytes, 4, type_len);

        // generate fingerprints
        let md5_fp = md5_fingerprint(&bytes);
        let sha256_fp = sha256_fingerprint(&bytes);

        SshIdentity {
            raw_key: bytes.to_vec(),
            key: general_purpose::STANDARD.encode(&bytes),
            key_type: t,
            comment: comment.to_string(),
            md5_fp: md5_fp,
            sha256_fp: sha256_fp,
        }
    }
}

impl fmt::Display for SshIdentity {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "SshIdentity: {} {} {}",
           self.key_type, self.sha256_fp, self.comment)
    }
}

fn read_string(buf: &[u8], offset: usize, len: usize) -> String {
    let slice = &buf[offset..(offset + len) as usize];
    String::from_utf8(slice.to_vec()).expect("Failed to read string")
}

fn sha256_fingerprint(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let sum = hasher.finalize();
    format!("SHA256:{}", general_purpose::STANDARD_NO_PAD.encode(&sum))
}

fn md5_fingerprint(bytes: &[u8]) -> String {
    let mut hasher = Md5::new();
    hasher.update(&bytes);
    let sum = hasher.finalize();
    let strs: Vec<String> = sum.iter()
        .map(|b| format!("{:02x}", b))
        .collect();
    strs.join(":")
}

fn read_u32be(buf: &[u8], offset: usize) -> u32 {
    ((buf[offset + 0] as u32) << 24) +
    ((buf[offset + 1] as u32) << 16) +
    ((buf[offset + 2] as u32) << 8) +
    ((buf[offset + 3] as u32) << 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test vectors for known SSH keys and their expected fingerprints
    const TEST_RSA_KEY_BYTES: &[u8] = &[
        0x00, 0x00, 0x00, 0x07, // length of key type
        0x73, 0x73, 0x68, 0x2d, 0x72, 0x73, 0x61, // "ssh-rsa"
        0x00, 0x00, 0x00, 0x03, // length of exponent
        0x01, 0x00, 0x01, // exponent (65537)
        0x00, 0x00, 0x00, 0x20, // length of modulus (32 bytes for test)
        // Test modulus (32 bytes)
        0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x11, 0x22,
        0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0x00,
        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0,
        0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef,
    ];
    
    const EXPECTED_MD5_FP: &str = "72:53:9c:56:5f:d1:dc:e5:64:a5:21:ed:2e:68:23:39";
    const EXPECTED_SHA256_FP: &str = "SHA256:FwFHQtRsSXjkhRIaVrUdpp0ButeypqI5n3MUx9tWHaU";

    #[test]
    fn test_ssh_identity_creation() {
        let identity = SshIdentity::new(TEST_RSA_KEY_BYTES, "test@example.com");
        
        assert_eq!(identity.key_type, "ssh-rsa");
        assert_eq!(identity.comment, "test@example.com");
        assert_eq!(identity.raw_key, TEST_RSA_KEY_BYTES);
        assert!(!identity.key.is_empty());
        assert!(!identity.md5_fp.is_empty());
        assert!(!identity.sha256_fp.is_empty());
    }

    #[test]
    fn test_md5_fingerprint_generation() {
        let fp = md5_fingerprint(TEST_RSA_KEY_BYTES);
        assert_eq!(fp, EXPECTED_MD5_FP);
    }

    #[test]
    fn test_sha256_fingerprint_generation() {
        let fp = sha256_fingerprint(TEST_RSA_KEY_BYTES);
        assert_eq!(fp, EXPECTED_SHA256_FP);
    }

    #[test]
    fn test_fingerprint_consistency() {
        let identity1 = SshIdentity::new(TEST_RSA_KEY_BYTES, "test1@example.com");
        let identity2 = SshIdentity::new(TEST_RSA_KEY_BYTES, "test2@example.com");
        
        // Same key should produce same fingerprints regardless of comment
        assert_eq!(identity1.md5_fp, identity2.md5_fp);
        assert_eq!(identity1.sha256_fp, identity2.sha256_fp);
        assert_ne!(identity1.comment, identity2.comment);
    }

    #[test]
    fn test_read_u32be() {
        let buf = [0x12, 0x34, 0x56, 0x78];
        assert_eq!(read_u32be(&buf, 0), 0x12345678);
        
        let buf2 = [0x00, 0x00, 0x00, 0x07];
        assert_eq!(read_u32be(&buf2, 0), 7);
    }

    #[test]
    fn test_read_string() {
        let buf = b"Hello, World!";
        let result = read_string(buf, 0, 5);
        assert_eq!(result, "Hello");
        
        let result2 = read_string(buf, 7, 6);
        assert_eq!(result2, "World!");
    }

    #[test]
    fn test_empty_comment() {
        let identity = SshIdentity::new(TEST_RSA_KEY_BYTES, "");
        assert_eq!(identity.comment, "");
        assert_eq!(identity.key_type, "ssh-rsa");
    }

    #[test]
    fn test_display_formatting() {
        let identity = SshIdentity::new(TEST_RSA_KEY_BYTES, "test@example.com");
        let display_str = format!("{}", identity);
        
        assert!(display_str.contains("SshIdentity:"));
        assert!(display_str.contains("ssh-rsa"));
        assert!(display_str.contains("SHA256:"));
        assert!(display_str.contains("test@example.com"));
    }

    #[test]
    fn test_different_key_types() {
        // Test ED25519 key format
        let ed25519_key = [
            0x00, 0x00, 0x00, 0x0b, // length of key type
            0x73, 0x73, 0x68, 0x2d, 0x65, 0x64, 0x32, 0x35, 0x35, 0x31, 0x39, // "ssh-ed25519"
            0x00, 0x00, 0x00, 0x20, // length of public key (32 bytes)
            // Test public key (32 bytes)
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08,
            0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10,
            0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18,
            0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20,
        ];
        
        let identity = SshIdentity::new(&ed25519_key, "ed25519@example.com");
        assert_eq!(identity.key_type, "ssh-ed25519");
        assert_eq!(identity.comment, "ed25519@example.com");
    }
}