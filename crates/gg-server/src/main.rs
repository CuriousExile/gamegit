use std::path::PathBuf;

use clap::{Parser, Subcommand};

use gg_server::{auth, config, state};

#[derive(Parser)]
#[command(
    name = "gamegit",
    about = "Gamegit — a self-hosted git platform where developers are players"
)]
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
    /// Score the changes between two revisions of a local repository
    Score {
        /// Path to a bare or non-bare repository
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        /// Base revision (the target branch)
        base: String,
        /// Head revision (the merge request's branch)
        head: String,
        /// Print the full report as JSON
        #[arg(long)]
        json: bool,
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
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Serve { config } => {
            let cfg = config::Config::load(&config)?;
            let listen = cfg.listen;
            let st = state::build_state(cfg).await?;
            let listener = tokio::net::TcpListener::bind(listen).await?;
            tracing::info!("gamegit listening on http://{listen}");
            axum::serve(listener, gg_server::router(st)).await?;
        }
        Cmd::Score {
            repo,
            base,
            head,
            json,
        } => {
            let (report, header) = gg_server::score_cli::run(&repo, &base, &head).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("{}", gg_server::score_cli::render(&report, &header));
            }
        }
        Cmd::Migrate { config } => {
            let cfg = config::Config::load(&config)?;
            let store = gg_store::Store::connect(&cfg.database_url).await?;
            store.migrate().await?;
            tracing::info!("migrations applied");
        }
        Cmd::Admin {
            cmd:
                AdminCmd::CreateUser {
                    config,
                    username,
                    email,
                    password,
                    admin,
                },
        } => {
            let cfg = config::Config::load(&config)?;
            gg_server::slug::validate(&username.to_lowercase())
                .map_err(|e| anyhow::anyhow!(e.message))?;
            let store = gg_store::Store::connect(&cfg.database_url).await?;
            store.migrate().await?;
            let user = store
                .create_user(gg_store::NewUser {
                    display_name: username.clone(),
                    username,
                    email,
                    password_hash: Some(auth::hash_password(&password)),
                    is_admin: admin,
                })
                .await?;
            println!(
                "created user {} (id {}, admin: {})",
                user.username, user.id, user.is_admin
            );
        }
    }
    Ok(())
}
