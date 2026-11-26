use std::path::PathBuf;

use clap::{Parser, Subcommand};

mod config;

#[derive(Parser)]
#[command(name = "gamegit", about = "Gamegit — a self-hosted git platform where developers are players")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the HTTP server
    Serve {
        #[arg(long, default_value = "gamegit.toml")]
        config: PathBuf,
    },
    /// Apply database migrations
    Migrate {
        #[arg(long, default_value = "gamegit.toml")]
        config: PathBuf,
    },
    /// Administrative commands
    Admin {
        #[command(subcommand)]
        cmd: AdminCmd,
    },
}

#[derive(Subcommand)]
enum AdminCmd {
    /// Create a local user account
    CreateUser {
        #[arg(long, default_value = "gamegit.toml")]
        config: PathBuf,
        #[arg(long)]
        username: String,
        #[arg(long)]
        email: String,
        #[arg(long)]
        password: String,
        #[arg(long)]
        admin: bool,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Serve { config } | Cmd::Migrate { config } => {
            let _cfg = config::Config::load(&config)?;
            tracing::warn!("not yet implemented");
        }
        Cmd::Admin { cmd: AdminCmd::CreateUser { config, .. } } => {
            let _cfg = config::Config::load(&config)?;
            tracing::warn!("not yet implemented");
        }
    }
    Ok(())
}
