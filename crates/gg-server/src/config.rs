use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
};

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GitMode {
    GitBinary,
    Native,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub listen: SocketAddr,
    pub public_url: String,
    pub data_dir: PathBuf,
    pub database_url: String,
    /// Native unless configured otherwise.
    #[serde(default = "default_git_mode")]
    pub git_mode: GitMode,
    #[serde(default = "default_session_ttl")]
    pub session_ttl_hours: u32,
    #[serde(default)]
    pub web_dir: Option<PathBuf>,
}

fn default_git_mode() -> GitMode {
    GitMode::Native
}

fn default_session_ttl() -> u32 {
    168
}

impl Config {
    /// Load from a TOML file; `GAMEGIT_DATABASE_URL` overrides `database_url`.
    pub fn load(path: &Path) -> anyhow::Result<Config> {
        let src = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("reading config {}: {e}", path.display()))?;
        Self::from_toml(&src, std::env::var("GAMEGIT_DATABASE_URL").ok())
    }

    pub fn from_toml(src: &str, database_url_override: Option<String>) -> anyhow::Result<Config> {
        let mut cfg: Config = toml::from_str(src)?;
        if let Some(url) = database_url_override {
            cfg.database_url = url;
        }
        cfg.public_url = cfg.public_url.trim_end_matches('/').to_string();
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../gamegit.example.toml")
    }

    #[test]
    fn parses_example_config() {
        let cfg = Config::from_toml(&std::fs::read_to_string(example()).unwrap(), None).unwrap();
        assert_eq!(cfg.git_mode, GitMode::Native);
        assert_eq!(cfg.session_ttl_hours, 168);
        assert_eq!(cfg.listen.port(), 3000);
    }

    #[test]
    fn env_overrides_database_url() {
        let src = std::fs::read_to_string(example()).unwrap();
        let cfg = Config::from_toml(&src, Some("postgres://other/db".into())).unwrap();
        assert_eq!(cfg.database_url, "postgres://other/db");
    }

    #[test]
    fn git_mode_defaults_to_native() {
        let src = r#"
            listen = "127.0.0.1:3000"
            public_url = "http://127.0.0.1:3000"
            data_dir = "./data"
            database_url = "postgres://x/y"
        "#;
        assert_eq!(
            Config::from_toml(src, None).unwrap().git_mode,
            GitMode::Native
        );
    }

    #[test]
    fn native_mode_parses() {
        let src = r#"
            listen = "0.0.0.0:8080"
            public_url = "https://git.example"
            data_dir = "/var/lib/gamegit"
            database_url = "postgres://x/y"
            git_mode = "native"
        "#;
        let cfg = Config::from_toml(src, None).unwrap();
        assert_eq!(cfg.git_mode, GitMode::Native);
    }
}
