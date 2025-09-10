# Manta Client for Rust

A Rust client library for interacting with the Manta Object Storage service. This library provides an authenticated HTTP client that integrates with SSH agent for request signing, with type-safe API bindings generated from OpenAPI specification using Progenitor.

## Features

- 🔐 **Automatic Authentication**: Seamless integration with SSH agent for request signing
- 🚀 **Type-Safe API**: Generated client code from OpenAPI specification using Progenitor
- ⚡ **Async/Await Support**: Built on reqwest with full async support
- 🛠️ **Easy Configuration**: Simple setup using environment variables
- 📚 **Comprehensive Documentation**: Full API documentation with examples
- 🔍 **Error Handling**: Detailed error types for different failure scenarios

## Quick Start

### Environment Setup

Set the following environment variables:

```bash
export SSH_AUTH_SOCK=/path/to/ssh-agent.sock  # Usually set automatically
export MANTA_USER=your_manta_username
export MANTA_KEY_ID=your_ssh_key_fingerprint  # MD5 or SHA256 format
export MANTA_URL=https://us-central.manta.mnx.io  # Your Manta endpoint
```

### Basic Usage

```rust
use manta_client::{MantaAuth, MantaClient};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Configure authentication from environment variables
    let auth = MantaAuth::from_env()?;
    
    // Create authenticated client
    let client = MantaClient::new(auth).await?;
    
    // Access the generated Progenitor client for API calls
    let progenitor_client = client.client();
    
    // Example: List directory contents (when API methods are available)
    // let response = progenitor_client.list_directory("~~/stor/").send().await?;
    
    println!("Client created successfully!");
    println!("Base URL: {}", client.base_url().await);
    println!("User: {}", client.user().await);
    
    Ok(())
}
```

### Custom Authenticated Requests

If you need to make custom requests not covered by the generated client:

```rust
use manta_client::{MantaAuth, MantaClient};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let auth = MantaAuth::from_env()?;
    let client = MantaClient::new(auth).await?;
    
    // Create a custom authenticated request
    let response = client
        .authenticated_request("GET", "/my/stor/path")
        .await?
        .send()
        .await?;
        
    println!("Response status: {}", response.status());
    
    Ok(())
}
```

## Architecture

This library consists of several key components:

### Authentication Layer (`auth.rs`)
- `MantaAuth`: Main authentication coordinator
- Manages SSH agent connection and key selection
- Handles HTTP signature generation following Manta's authentication scheme

### SSH Integration
- `ssh_agent_client.rs`: Low-level SSH agent protocol implementation
- `ssh_identity.rs`: SSH key identity management and fingerprint generation
- Supports both MD5 and SHA256 fingerprint formats

### HTTP Client (`lib.rs`)
- `MantaClient`: High-level authenticated client wrapper
- Integrates with Progenitor-generated client code
- Provides automatic request signing via helper traits
- Comprehensive error handling with `ClientError` type

### Generated API Client
- Progenitor-generated code from OpenAPI specification
- Type-safe request/response handling
- Builder pattern for request construction
- Automatic serialization/deserialization

## Error Handling

The library provides detailed error types:

```rust
use manta_client::{AuthError, ClientError};

// Authentication errors
match MantaAuth::from_env() {
    Err(AuthError::EnvVar(var)) => println!("Missing env var: {}", var),
    Err(AuthError::KeyNotFound(key_id)) => println!("SSH key not found: {}", key_id),
    Err(AuthError::SshAgent(e)) => println!("SSH agent error: {}", e),
    Err(AuthError::SigningError(e)) => println!("Signing error: {}", e),
    Ok(auth) => { /* success */ }
}

// Client errors  
match MantaClient::new(auth).await {
    Err(ClientError::Auth(e)) => println!("Auth error: {}", e),
    Err(ClientError::Http(e)) => println!("HTTP error: {}", e),
    Err(ClientError::Request(msg)) => println!("Request error: {}", msg),
    Ok(client) => { /* success */ }
}
```

## Development

### Building

```bash
cargo build
```

### Testing

```bash
# Run unit tests (no environment required)
cargo test

# Run example (requires environment variables)
cargo run --example basic_usage
```

### Security Audit

```bash
cargo audit
```

## Generated Code

The client code is generated at build time from `manta-minimal.yaml` using Progenitor. The generated code includes:

- Type definitions for all API objects
- Client methods for each API endpoint  
- Request builders with type-safe parameters
- Response handling with proper error types

## SSH Agent Integration

This library requires an active SSH agent with your Manta key loaded:

```bash
# Start SSH agent (if not already running)
ssh-agent -s

# Add your Manta key
ssh-add ~/.ssh/your_manta_key

# Verify key is loaded
ssh-add -l

# Get key fingerprint for MANTA_KEY_ID
ssh-add -l -E sha256  # or -E md5 for MD5 format
```

## Environment Variables

| Variable | Description | Example |
|----------|-------------|---------|
| `SSH_AUTH_SOCK` | Path to SSH agent socket | `/tmp/ssh-agent.sock` |
| `MANTA_USER` | Manta account username | `joyent_user` |
| `MANTA_KEY_ID` | SSH key fingerprint | `SHA256:abc123...` or `aa:bb:cc:...` |
| `MANTA_URL` | Manta service endpoint | `https://us-central.manta.mnx.io` |

## License

This project is licensed under the same terms as the Progenitor project it depends on.

## Contributing

Contributions are welcome! Please ensure that:

1. All tests pass (`cargo test`)
2. Code is properly formatted (`cargo fmt`)
3. No security vulnerabilities (`cargo audit`)  
4. Documentation is updated for new features

## Dependencies

Key dependencies include:

- **Progenitor**: OpenAPI client generation
- **reqwest**: HTTP client with async support
- **tokio**: Async runtime
- **chrono**: Date/time handling for HTTP signatures
- **base64**: Encoding for SSH operations
- **SHA2/MD5**: Cryptographic hashing for key fingerprints