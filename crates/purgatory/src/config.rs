//! Command line and environment: what purgatory listens on, where its db is
//! and which node it proxies to.
//!
//! Precedence for every setting: command line flag, then the environment,
//! then the default. The environment is the real process environment over
//! `.env.local` over `.env` (both read from the working directory if present).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use clap::Parser;

pub const DEFAULT_PORT: u16 = 2000;
pub const DEFAULT_RPC_URL: &str = "http://localhost:8545";
pub const DEFAULT_CHAIN_RECHECK_INTERVAL_MS: u64 = 2000;

#[derive(Parser, Debug)]
#[command(
    name = "purgatory",
    version,
    about = "Ethereum JSON-RPC proxy that holds transactions in a local mempool",
    override_usage = "purgatory [--port 2000] [--rpc-url <url>] [--db <sqlite.db>]"
)]
struct Cli {
    /// port to listen on
    #[arg(short, long, value_name = "port", default_value_t = DEFAULT_PORT)]
    port: u16,

    /// path to sqlite db file (default: $DB, else in memory)
    #[arg(long, value_name = "sqlite.db")]
    db: Option<String>,

    /// RPC URL for the Ethereum node to proxy to (default: $RPC_URL, else http://localhost:8545)
    #[arg(long, value_name = "url")]
    rpc_url: Option<String>,

    /// whether to reset the db
    #[arg(long)]
    reset_db: bool,

    /// how long a chain identity check is trusted, in ms (for tests)
    #[arg(long, value_name = "ms", hide = true, default_value_t = DEFAULT_CHAIN_RECHECK_INTERVAL_MS)]
    chain_recheck_interval_ms: u64,
}

/// Where the SQLite database lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbLocation {
    Memory,
    File(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    pub db: DbLocation,
    pub rpc_url: String,
    pub reset_db: bool,
    pub chain_recheck_interval_ms: u64,
    /// `DEV` from the environment: `/api/admin/reset-db` is refused only when
    /// it is set to "", "0" or "false".
    pub dev: Option<String>,
}

impl Config {
    /// Resolve the configuration from command line args (including the
    /// program name) and an environment. Exits the process on `--help`,
    /// `--version` or invalid args, as clap does.
    pub fn resolve<I, T>(args: I, env: &HashMap<String, String>) -> Config
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        Self::try_resolve(args, env).unwrap_or_else(|e| e.exit())
    }

    pub fn try_resolve<I, T>(args: I, env: &HashMap<String, String>) -> Result<Config, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        let cli = Cli::try_parse_from(args)?;
        let non_empty = |key: &str| env.get(key).filter(|v| !v.is_empty()).cloned();

        let rpc_url = cli
            .rpc_url
            .filter(|v| !v.is_empty())
            .or_else(|| non_empty("RPC_URL"))
            .unwrap_or_else(|| DEFAULT_RPC_URL.to_string());

        let db = match cli.db.filter(|v| !v.is_empty()) {
            Some(path) => parse_db(&path),
            None => non_empty("DB").map_or(DbLocation::Memory, |v| parse_db(&v)),
        };

        Ok(Config {
            port: cli.port,
            db,
            rpc_url,
            reset_db: cli.reset_db,
            chain_recheck_interval_ms: cli.chain_recheck_interval_ms,
            dev: env.get("DEV").cloned(),
        })
    }

    /// Whether `/api/admin/reset-db` is allowed (unless `DEV` is "", "0" or
    /// "false").
    pub fn dev_allowed(&self) -> bool {
        !matches!(self.dev.as_deref(), Some("" | "0" | "false"))
    }
}

/// `:memory:` means in memory; a `file:` / `file://` prefix is stripped.
pub fn parse_db(value: &str) -> DbLocation {
    let path = value
        .strip_prefix("file://")
        .or_else(|| value.strip_prefix("file:"))
        .unwrap_or(value);
    if path.is_empty() || path == ":memory:" {
        DbLocation::Memory
    } else {
        DbLocation::File(PathBuf::from(path))
    }
}

/// The environment purgatory sees: `.env`, overridden by `.env.local`,
/// overridden by the real process environment.
pub fn load_env(dir: &Path) -> HashMap<String, String> {
    let mut env = HashMap::new();
    for file in [".env", ".env.local"] {
        if let Ok(iter) = dotenvy::from_path_iter(dir.join(file)) {
            for (key, value) in iter.flatten() {
                env.insert(key, value);
            }
        }
    }
    for (key, value) in std::env::vars() {
        env.insert(key, value);
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn resolve(args: &[&str], e: &[(&str, &str)]) -> Config {
        let mut all = vec!["purgatory"];
        all.extend_from_slice(args);
        Config::try_resolve(all, &env(e)).unwrap()
    }

    #[test]
    fn defaults() {
        let c = resolve(&[], &[]);
        assert_eq!(c.port, 2000);
        assert_eq!(c.db, DbLocation::Memory);
        assert_eq!(c.rpc_url, "http://localhost:8545");
        assert!(!c.reset_db);
        assert_eq!(c.chain_recheck_interval_ms, 2000);
        assert!(c.dev_allowed());
    }

    #[test]
    fn env_over_default() {
        let c = resolve(&[], &[("RPC_URL", "http://node:1"), ("DB", "file:x.db")]);
        assert_eq!(c.rpc_url, "http://node:1");
        assert_eq!(c.db, DbLocation::File("x.db".into()));
    }

    #[test]
    fn flag_over_env() {
        let c = resolve(
            &["--rpc-url", "http://flag:2", "--db", "y.db", "-p", "3000"],
            &[("RPC_URL", "http://node:1"), ("DB", "x.db")],
        );
        assert_eq!(c.rpc_url, "http://flag:2");
        assert_eq!(c.db, DbLocation::File("y.db".into()));
        assert_eq!(c.port, 3000);
    }

    #[test]
    fn empty_env_is_unset() {
        let c = resolve(&[], &[("RPC_URL", ""), ("DB", "")]);
        assert_eq!(c.rpc_url, DEFAULT_RPC_URL);
        assert_eq!(c.db, DbLocation::Memory);
    }

    #[test]
    fn db_prefixes() {
        assert_eq!(parse_db(":memory:"), DbLocation::Memory);
        assert_eq!(parse_db("file:a.db"), DbLocation::File("a.db".into()));
        assert_eq!(
            parse_db("file:///tmp/a.db"),
            DbLocation::File("/tmp/a.db".into())
        );
        assert_eq!(parse_db("/tmp/a.db"), DbLocation::File("/tmp/a.db".into()));
    }

    #[test]
    fn hidden_recheck_interval() {
        let c = resolve(&["--chain-recheck-interval-ms", "100", "--reset-db"], &[]);
        assert_eq!(c.chain_recheck_interval_ms, 100);
        assert!(c.reset_db);
    }

    #[test]
    fn dev_flag() {
        for (value, allowed) in [
            ("", false),
            ("0", false),
            ("false", false),
            ("true", true),
            ("1", true),
        ] {
            assert_eq!(
                resolve(&[], &[("DEV", value)]).dev_allowed(),
                allowed,
                "DEV={value:?}"
            );
        }
    }

    #[test]
    fn dotenv_files_and_real_env() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".env"),
            "PURGATORY_T_A=env\nPURGATORY_T_B=env\n",
        )
        .unwrap();
        std::fs::write(dir.path().join(".env.local"), "PURGATORY_T_B=local\n").unwrap();
        let e = load_env(dir.path());
        assert_eq!(e.get("PURGATORY_T_A").map(String::as_str), Some("env"));
        assert_eq!(e.get("PURGATORY_T_B").map(String::as_str), Some("local"));
        // the real environment wins (PATH is always set)
        std::fs::write(dir.path().join(".env.local"), "PATH=overridden\n").unwrap();
        let e = load_env(dir.path());
        assert_ne!(e.get("PATH").map(String::as_str), Some("overridden"));
    }
}
