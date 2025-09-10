use clap::{Parser, Subcommand};
use manta_client::cli::{
    commands::ls::LsCommand,
    common::print_error
};

#[derive(Parser)]
#[command(name = "manta")]
#[command(about = "Manta Object Storage client")]
#[command(version = env!("CARGO_PKG_VERSION"))]
struct MantaCli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// List directory contents
    #[command(name = "ls")]
    #[command(alias = "list")]
    Ls(LsCommand),
}

#[tokio::main]
async fn main() {
    let cli = MantaCli::parse();

    let result = match cli.command {
        Commands::Ls(mut cmd) => cmd.execute().await,
    };

    if let Err(e) = result {
        print_error(&e.to_string());
        std::process::exit(1);
    }
}