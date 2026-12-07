//! Configuration from environment variables.

use std::{path::PathBuf, time::Duration};

use anyhow::Result;

/// Argon2id cost parameters (OWASP baseline by default).
#[derive(Debug, Clone, Copy)]
pub struct Argon2Cost {
    /// Memory in KiB.
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for Argon2Cost {
    fn default() -> Self {
        Self {
            m_cost: 19 * 1024,
            t_cost: 2,
            p_cost: 1,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    /// `DATABASE_URL`, default `sqlite://data/sorvil.db`.
    pub database_url: String,
    /// `BIND_ADDR`, default `0.0.0.0:8080`.
    pub bind_addr: String,
    /// `JWT_SECRET`. When absent a random secret is generated and persisted
    /// in `<data dir>/jwt_secret` (data dir = directory of the SQLite file).
    pub jwt_secret: Option<String>,
    /// `REGISTRATION_CODE`: when set, `/v1/auth/register` requires it.
    pub registration_code: Option<String>,
    /// `DATA_DIR`: overrides where `jwt_secret` is persisted.
    pub data_dir: Option<PathBuf>,
    pub argon2: Argon2Cost,
    /// How long a just-rotated refresh token may be presented again (a
    /// retry after a lost response) without being treated as reuse.
    pub refresh_grace: Duration,
}

pub const DEFAULT_DATABASE_URL: &str = "sqlite://data/sorvil.db";
pub const DEFAULT_BIND_ADDR: &str = "0.0.0.0:8080";

impl Default for Config {
    fn default() -> Self {
        Self {
            database_url: DEFAULT_DATABASE_URL.to_string(),
            bind_addr: DEFAULT_BIND_ADDR.to_string(),
            jwt_secret: None,
            registration_code: None,
            data_dir: None,
            argon2: Argon2Cost::default(),
            refresh_grace: crate::auth::refresh::REFRESH_GRACE,
        }
    }
}

fn non_empty_env(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let mut cfg = Config::default();
        if let Some(v) = non_empty_env("DATABASE_URL") {
            cfg.database_url = v;
        }
        if let Some(v) = non_empty_env("BIND_ADDR") {
            cfg.bind_addr = v;
        }
        cfg.jwt_secret = non_empty_env("JWT_SECRET");
        cfg.registration_code = non_empty_env("REGISTRATION_CODE");
        cfg.data_dir = non_empty_env("DATA_DIR").map(PathBuf::from);
        Ok(cfg)
    }
}
