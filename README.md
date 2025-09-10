# Manta Client for Rust

A working Rust client for interacting with the Manta Object Storage service. This project provides both a library and command-line tools for accessing Manta, featuring SSH agent authentication with HTTP signatures and JSON Lines response parsing.

## Features

- **SSH Agent Authentication**: HTTP signature authentication using SSH agent integration
- **Command Line Tools**: Both `manta ls` and standalone `mls` commands for listing directories
- **Multiple Output Formats**: Human-readable, long format, and JSON output options
- **Special Character Support**: Proper URL encoding for usernames with @ symbols and other special characters
- **JSON Lines Parsing**: Native support for Manta's JSON Lines response format
- **Type-Safe API**: Generated client code from OpenAPI specification using Progenitor
- **Async/Await Support**: Built on reqwest with full async support
- **Comprehensive Error Handling**: Detailed error messages with helpful debugging information

## Quick Start

### Installation

Build the project:

```bash
git clone git@github.com:nwilkens/rust-manta.git
cd rust-manta
cargo build --release
```

The built binaries will be available at:
- `target/release/manta` - Main CLI with subcommands
- `target/release/mls` - Standalone directory listing tool

### Environment Setup

Set the following environment variables:

```bash
export SSH_AUTH_SOCK=/path/to/ssh-agent.sock  # Usually set automatically by ssh-agent
export MANTA_USER=your_manta_username          # May contain @ symbols
export MANTA_KEY_ID=your_ssh_key_fingerprint   # MD5 or SHA256 format
export MANTA_URL=https://us-central.manta.mnx.io  # Your Manta endpoint
```

**Important**: Ensure your SSH agent is running and your Manta key is loaded:

```bash
# Start SSH agent (if not running)
ssh-agent -s

# Add your Manta key
ssh-add ~/.ssh/your_manta_key

# Verify key is loaded and get fingerprint
ssh-add -l -E sha256  # for SHA256 format
ssh-add -l -E md5     # for MD5 format
```

### Command Line Usage

#### Using the `manta` command:

```bash
# List default storage directory
manta ls

# List specific directory
manta ls /your-username/stor/path

# Long format with human-readable sizes
manta ls -l -H /your-username/stor

# JSON output
manta ls -j /your-username/stor

# Filter by type (directories only)
manta ls --type-filter d

# Sort by modification time, reverse order
manta ls -t -r /your-username/stor

# Verbose output for debugging
manta ls -v /your-username/stor
```

#### Using the standalone `mls` command:

```bash
# List default storage directory
mls

# List with various options (same flags as manta ls)
mls -l -H /your-username/stor/documents
mls -j --type-filter o ~~/stor/images
mls -t -r --limit 100 ~~/stor
```

### Path Formats

The tools support various path formats:

- `~~/stor/path` - Expands to `/your-username/stor/path`
- `~/stor/path` - Same as above
- `/your-username/stor/path` - Absolute path
- `relative/path` - Expands to `/your-username/stor/relative/path`

### Library Usage

```rust
use manta_client::{MantaAuth, MantaClient};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Configure authentication from environment variables
    let auth = MantaAuth::from_env()?;
    
    // Create authenticated client
    let client = MantaClient::new(auth).await?;
    
    println!("Client created successfully!");
    println!("Base URL: {}", client.base_url().await);
    println!("User: {}", client.user().await);
    
    // Make custom authenticated requests
    let response = client
        .authenticated_request("GET", "/your-username/stor")
        .await?
        .send()
        .await?;
        
    println!("Response status: {}", response.status());
    
    Ok(())
}
```

## CLI Reference

### Command Options

Both `manta ls` and `mls` support the same options:

| Option | Short | Description |
|--------|-------|-------------|
| `--format <FORMAT>` | `-f` | Output format: human, json, long |
| `--long` | `-l` | Use long listing format |
| `--json` | `-j` | Output in JSON format |
| `--fulljson` | | Output full JSON including headers |
| `--human-readable` | `-H` | Human-readable file sizes |
| `--marker <MARKER>` | `-m` | Start listing from marker (not currently supported) |
| `--reverse` | `-r` | Reverse order while sorting |
| `--type-filter <TYPE>` | | Show only entries of specific type (d=directories, o=objects) |
| `--time` | `-t` | Sort by modification time |
| `--limit <NUMBER>` | | Maximum number of entries to return (default: 256) |
| `--account <ACCOUNT>` | | Manta account (overrides MANTA_USER) |
| `--url <URL>` | | Manta service URL (overrides MANTA_URL) |
| `--key-id <KEY_ID>` | | SSH key fingerprint (overrides MANTA_KEY_ID) |
| `--verbose` | `-v` | Enable verbose output |
| `--no-color` | | Disable colored output |
| `--insecure` | | Disable SSL certificate verification |

### Exit Codes

- `0` - Success
- `1` - Error (authentication, network, or API error)

### Troubleshooting

**Username with @ symbol issues:**
If your username contains special characters like `@`, the tools automatically handle URL encoding. Use verbose mode (`-v`) to see the actual URLs being constructed:

```bash
mls -v /nick.wilkens@mnxsolutions.com/stor
```

**Authentication issues:**
```bash
# Check if SSH agent is running
echo $SSH_AUTH_SOCK

# List loaded keys
ssh-add -l

# Check environment variables
echo $MANTA_USER $MANTA_KEY_ID $MANTA_URL
```

## Architecture

This working Manta client consists of several key components:

### Command Line Interface
- **`manta` binary**: Main CLI with subcommands (currently supports `ls`)
- **`mls` binary**: Standalone directory listing tool compatible with node-manta patterns
- **Shared CLI framework**: Common options, path normalization, and output formatting

### Authentication Layer (`auth.rs`)
- **`MantaAuth`**: Main authentication coordinator using SSH agent
- **HTTP Signature Implementation**: Follows Manta's HTTP signature specification
- **SSH Agent Integration**: Direct communication with SSH agent for request signing
- **Key Management**: Automatic key selection and fingerprint validation

### SSH Integration
- **`ssh_agent_client.rs`**: Low-level SSH agent protocol implementation
- **`ssh_identity.rs`**: SSH key identity management and fingerprint generation
- **Format Support**: Both MD5 and SHA256 fingerprint formats
- **URL Encoding**: Proper handling of usernames with special characters

### HTTP Client (`lib.rs`)
- **`MantaClient`**: High-level authenticated client wrapper
- **Progenitor Integration**: Generated API client with type-safe request/response handling
- **Custom Request Support**: Direct authenticated request method for flexibility
- **JSON Lines Parsing**: Native support for Manta's response format

### Generated API Client
- **Progenitor-generated**: Code generated from `manta-minimal.yaml` OpenAPI specification
- **Builder Pattern**: Type-safe request construction
- **Automatic Serialization**: JSON request/response handling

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
| `MANTA_USER` | Manta account username (may contain @ symbols) | `nick.wilkens@mnxsolutions.com` |
| `MANTA_KEY_ID` | SSH key fingerprint | `SHA256:abc123...` or `aa:bb:cc:...` |
| `MANTA_URL` | Manta service endpoint | `https://us-central.manta.mnx.io` |

**Note**: Usernames with special characters like `@` are automatically URL-encoded when making API requests.

## License

This project is licensed under the same terms as the Progenitor project it depends on.

## Contributing

Contributions are welcome! Please ensure that:

1. All tests pass (`cargo test`)
2. Code is properly formatted (`cargo fmt`)
3. No security vulnerabilities (`cargo audit`)  
4. Documentation is updated for new features

## Technical Implementation

### Key Dependencies

- **Progenitor**: OpenAPI client generation from `manta-minimal.yaml`
- **reqwest**: HTTP client with async support for API calls
- **tokio**: Async runtime for concurrent operations
- **chrono**: Date/time handling for HTTP signatures and timestamps
- **clap**: Command-line argument parsing with environment variable support
- **SSH Agent Protocol**: Direct integration for signature generation
- **URL Encoding**: Proper encoding of usernames with special characters
- **JSON Lines**: Native parsing of Manta's response format

### OpenAPI Specification

The client is generated from a minimal OpenAPI specification (`manta-minimal.yaml`) that defines the essential Manta operations. The build process uses Progenitor to generate type-safe Rust code at compile time.

### HTTP Signature Authentication

Implements the full Manta HTTP signature scheme:
- Date header generation
- Signature string construction
- SSH agent communication for signing
- Automatic request authentication