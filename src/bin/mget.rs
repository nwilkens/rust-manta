use clap::Parser;
use manta_client::cli::{
    commands::get::GetCommand,
    common::print_error
};

#[tokio::main]
async fn main() {
    let cmd = GetCommand::parse();
    
    if let Err(e) = cmd.execute().await {
        print_error(&e.to_string());
        std::process::exit(1);
    }
}