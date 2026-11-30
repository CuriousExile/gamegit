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
    /// Repack repositories into one pack each (all, or one `project/repo`)
    Repack {
        #[arg(long, default_value = "gamegit.toml")]
        config: PathBuf,
        /// Only this repository, as `project/repo`
        #[arg(long)]
        repo: Option<String>,
    },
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
            cmd: AdminCmd::Repack { config, repo },
        } => {
            let cfg = config::Config::load(&config)?;
            let st = state::build_state(cfg).await?;
            let mut targets = Vec::new();
            for p in st.store.projects_for_user(0, true).await? {
                for r in st.store.repos_for_project(p.id).await? {
                    let name = format!("{}/{}", p.slug, r.name);
                    if repo.as_deref().is_none_or(|want| want == name) {
                        targets.push((name, r.id));
                    }
                }
            }
            if let Some(want) = &repo {
                anyhow::ensure!(!targets.is_empty(), "no repository {want}");
            }
            for (name, id) in targets {
                // Same lock as pushes: a repack never races a push in this process.
                let lock = st.push_lock(id);
                let _guard = lock.lock().await;
                st.git
                    .maintain(&st.repo_dir(id))
                    .await
                    .map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
                println!("repacked {name}");
            }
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
            gg_server::slug::validate_owner(&username.to_lowercase())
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
