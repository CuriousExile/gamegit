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
    #[serde(default)]
    pub economy: EconomyConfig,
}

/// Gold economy constants (spec 6.2, 10).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EconomyConfig {
    /// Monthly allowance per direct report (N).
    pub allowance_per_report: i64,
    /// A manager's budget is topped up to at most this many months of income.
    pub rollover_months: i64,
    /// Reviewer share of bounties for new projects, in permille.
    pub default_reviewer_share_permille: i32,
    /// Bounties are funded by the mint instead of the manager's budget.
    pub unlimited_gold: bool,
}

impl Default for EconomyConfig {
    fn default() -> Self {
        EconomyConfig {
            allowance_per_report: 1000,
            rollover_months: 3,
            default_reviewer_share_permille: 100,
            unlimited_gold: false,
        }
    }
}

impl EconomyConfig {
    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.allowance_per_report >= 0,
            "economy.allowance_per_report must not be negative"
        );
        anyhow::ensure!(
            self.rollover_months >= 1,
            "economy.rollover_months must be at least 1"
        );
        anyhow::ensure!(
            (0..=1000).contains(&self.default_reviewer_share_permille),
            "economy.default_reviewer_share_permille must be between 0 and 1000"
        );
        Ok(())
    }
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
        cfg.economy.validate()?;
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
    fn economy_defaults_and_overrides() {
        let base = r#"
            listen = "127.0.0.1:3000"
            public_url = "http://127.0.0.1:3000"
            data_dir = "./data"
            database_url = "postgres://x/y"
        "#;
        let cfg = Config::from_toml(base, None).unwrap();
        assert_eq!(cfg.economy.allowance_per_report, 1000);
        assert_eq!(cfg.economy.rollover_months, 3);
        assert_eq!(cfg.economy.default_reviewer_share_permille, 100);
        assert!(!cfg.economy.unlimited_gold);
        let cfg = Config::from_toml(
            &format!("{base}\n[economy]\nallowance_per_report = 250\nunlimited_gold = true\n"),
            None,
        )
        .unwrap();
        assert_eq!(cfg.economy.allowance_per_report, 250);
        assert_eq!(cfg.economy.rollover_months, 3);
        assert!(cfg.economy.unlimited_gold);
    }

    #[test]
    fn config_rejects_bad_economy() {
        let base = r#"
            listen = "127.0.0.1:3000"
            public_url = "http://127.0.0.1:3000"
            data_dir = "./data"
            database_url = "postgres://x/y"
            [economy]
        "#;
        for bad in [
            "allowance_per_report = -1",
            "rollover_months = 0",
            "default_reviewer_share_permille = 1001",
            "default_reviewer_share_permille = -1",
        ] {
            assert!(
                Config::from_toml(&format!("{base}{bad}\n"), None).is_err(),
                "{bad} must be rejected"
            );
        }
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
