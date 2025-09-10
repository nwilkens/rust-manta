use manta_client::{MantaAuth, MantaClient};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("Manta Client Basic Usage Example");
    
    // Try to create authentication from environment variables
    match MantaAuth::from_env() {
        Ok(auth) => {
            println!("✓ Successfully loaded authentication from environment");
            println!("  - Manta URL: {}", auth.manta_url());
            println!("  - Manta User: {}", auth.manta_user());
            
            // Create authenticated client
            match MantaClient::new(auth).await {
                Ok(client) => {
                    println!("✓ Successfully created authenticated Manta client");
                    println!("  - Base URL: {}", client.base_url().await);
                    println!("  - User: {}", client.user().await);
                    
                    // Access the underlying generated client
                    let _progenitor_client = client.client();
                    println!("✓ Generated Progenitor client is accessible");
                    
                    println!("\n🎉 All initialization successful!");
                    println!("The client is ready to make authenticated API calls.");
                    
                } 
                Err(e) => {
                    eprintln!("✗ Failed to create Manta client: {}", e);
                    return Err(e.into());
                }
            }
        }
        Err(e) => {
            eprintln!("✗ Failed to load authentication: {}", e);
            eprintln!("\nRequired environment variables:");
            eprintln!("  - SSH_AUTH_SOCK: Path to SSH agent socket");
            eprintln!("  - MANTA_USER: Manta account username");  
            eprintln!("  - MANTA_KEY_ID: SSH key fingerprint (MD5 or SHA256)");
            eprintln!("  - MANTA_URL: Manta service base URL");
            return Err(e.into());
        }
    }
    
    Ok(())
}