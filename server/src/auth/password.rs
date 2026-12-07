//! argon2id password hashing (CPU-heavy work runs on the blocking pool).

use std::sync::Arc;

use anyhow::{anyhow, Result};
use argon2::{Algorithm, Argon2, Params, PasswordHasher, PasswordVerifier, Version};

use crate::config::Argon2Cost;

pub struct PasswordHasherCfg {
    params: Params,
    /// Hash verified for unknown emails so login timing does not reveal
    /// whether an account exists.
    dummy_hash: String,
}

impl PasswordHasherCfg {
    pub fn new(cost: Argon2Cost) -> Result<Self> {
        let params = Params::new(cost.m_cost, cost.t_cost, cost.p_cost, None)
            .map_err(|e| anyhow!("argon2 params: {e}"))?;
        let mut cfg = Self {
            params,
            dummy_hash: String::new(),
        };
        cfg.dummy_hash = cfg.hash_sync("sorvil-dummy-password")?;
        Ok(cfg)
    }

    fn argon2(&self) -> Argon2<'static> {
        Argon2::new(Algorithm::Argon2id, Version::V0x13, self.params.clone())
    }

    fn hash_sync(&self, password: &str) -> Result<String> {
        self.argon2()
            .hash_password(password.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| anyhow!("argon2 hash: {e}"))
    }

    fn verify_sync(&self, password: &str, hash: Option<&str>) -> bool {
        let target = hash.unwrap_or(&self.dummy_hash);
        // Parameters come from the PHC string itself.
        let ok = self
            .argon2()
            .verify_password(password.as_bytes(), target)
            .is_ok();
        ok && hash.is_some()
    }
}

pub async fn hash_password(cfg: Arc<PasswordHasherCfg>, password: String) -> Result<String> {
    tokio::task::spawn_blocking(move || cfg.hash_sync(&password)).await?
}

/// Verifies `password` against `hash`; with `None` (unknown user) it burns
/// the same CPU time and returns false.
pub async fn verify_password(
    cfg: Arc<PasswordHasherCfg>,
    password: String,
    hash: Option<String>,
) -> Result<bool> {
    Ok(tokio::task::spawn_blocking(move || cfg.verify_sync(&password, hash.as_deref())).await?)
}
