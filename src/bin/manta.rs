use clap::{Parser, Subcommand};
use manta_client::cli::{
    commands::{
        ls::LsCommand, 
        put::PutCommand, 
        get::GetCommand, 
        mkdir::MkdirCommand, 
        rm::RmCommand, 
        info::InfoCommand,
        sync::SyncCommand
    },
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
    
    /// Upload files to Manta
    #[command(name = "put")]
    #[command(alias = "upload")]
    Put(PutCommand),

    /// Download files from Manta
    #[command(name = "get")]
    #[command(alias = "download")]
    Get(GetCommand),

    /// Create directories in Manta
    #[command(name = "mkdir")]
    #[command(alias = "makedir")]
    Mkdir(MkdirCommand),

    /// Remove files and directories from Manta
    #[command(name = "rm")]
    #[command(alias = "remove")]
    #[command(alias = "delete")]
    Rm(RmCommand),

    /// Get object/directory metadata from Manta
    #[command(name = "info")]
    #[command(alias = "metadata")]
    #[command(alias = "head")]
    Info(InfoCommand),

    /// Synchronize files between local filesystem and Manta
    #[command(name = "sync")]
    #[command(alias = "msync")]
    Sync(SyncCommand),
}

#[tokio::main]
async fn main() {
    let cli = MantaCli::parse();

    let result = match cli.command {
        Commands::Ls(cmd) => cmd.execute().await,
        Commands::Put(cmd) => cmd.execute().await,
        Commands::Get(cmd) => cmd.execute().await,
        Commands::Mkdir(cmd) => cmd.execute().await,
        Commands::Rm(cmd) => cmd.execute().await,
        Commands::Info(cmd) => cmd.execute().await,
        Commands::Sync(cmd) => cmd.execute().await,
    };

    if let Err(e) = result {
        print_error(&e.to_string());
        std::process::exit(1);
    }
}