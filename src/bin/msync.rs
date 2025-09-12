use clap::Parser;
use manta_client::cli::{commands::sync::SyncCommand, common::print_error};

#[tokio::main]
async fn main() {
    let cmd = SyncCommand::parse();

    if let Err(e) = cmd.execute().await {
        print_error(&e.to_string());
        std::process::exit(1);
    }
}