//! Passwords, tokens and request authentication.

use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
};
use axum::{
    extract::FromRequestParts,
    http::{Method, header, request::Parts},
};
use base64::Engine;
use gg_store::User;
use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::{error::ApiError, state::AppState};

pub const SESSION_COOKIE: &str = "gg_session";
pub const CSRF_HEADER: &str = "x-gamegit-csrf";
pub const TOKEN_PREFIX: &str = "ggp_";

pub fn hash_password(pw: &str) -> String {
    let salt = SaltString::generate(&mut rand::rngs::OsRng);
    Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .expect("argon2 hashing")
        .to_string()
}

pub fn verify_password(hash: &str, pw: &str) -> bool {
    PasswordHash::new(hash)
        .is_ok_and(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
}

/// Verifies on the blocking pool with bounded concurrency, so expensive argon2 work can neither
/// stall the async runtime nor be used to exhaust it with parallel login attempts.
pub async fn verify_password_async(hash: String, pw: String) -> bool {
    static LIMIT: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let sem = LIMIT.get_or_init(|| {
        let n = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        tokio::sync::Semaphore::new(n * 2)
    });
    let Ok(_permit) = sem.acquire().await else {
        return false;
    };
    tokio::task::spawn_blocking(move || verify_password(&hash, &pw))
        .await
        .unwrap_or(false)
}

pub fn sha256(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

fn random_base32(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    data_encoding::BASE32_NOPAD.encode(&buf).to_lowercase()
}

/// New personal access token: (`ggp_` + 40 base32 chars, sha256 of the full token).
pub fn new_token() -> (String, Vec<u8>) {
    let t = format!("{TOKEN_PREFIX}{}", random_base32(25));
    let h = sha256(t.as_bytes());
    (t, h)
}

/// New session token: (opaque cookie value, sha256 stored in the database).
pub fn new_session_token() -> (String, Vec<u8>) {
    let t = random_base32(32);
    let h = sha256(t.as_bytes());
    (t, h)
}

/// Resolve `username:secret` where secret is a personal access token or the account password.
pub async fn check_basic(
    state: &AppState,
    username: &str,
    secret: &str,
) -> Result<Option<User>, ApiError> {
    if secret.starts_with(TOKEN_PREFIX) {
        let user = state.store.token_user(&sha256(secret.as_bytes())).await?;
        return Ok(user.filter(|u| u.username.eq_ignore_ascii_case(username)));
    }
    let Some(user) = state.store.user_by_username(username).await? else {
        // Spend comparable time to avoid a trivial username oracle.
        let _ = verify_password_async(
            "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQ$ZmFrZWhhc2hmYWtlaGFzaA".into(),
            secret.to_string(),
        )
        .await;
        return Ok(None);
    };
    let ok = match user.password_hash.clone() {
        Some(h) => verify_password_async(h, secret.to_string()).await,
        None => false,
    };
    Ok(ok.then_some(user))
}

/// Parse `Authorization: Basic …` into (username, secret).
pub fn parse_basic(headers: &axum::http::HeaderMap) -> Option<(String, String)> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let b64 = v
        .strip_prefix("Basic ")
        .or_else(|| v.strip_prefix("basic "))?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()?;
    let s = String::from_utf8(raw).ok()?;
    let (u, p) = s.split_once(':')?;
    Some((u.to_string(), p.to_string()))
}

fn cookie(parts: &Parts, name: &str) -> Option<String> {
    for v in parts.headers.get_all(header::COOKIE) {
        let Ok(s) = v.to_str() else { continue };
        for kv in s.split(';') {
            if let Some((k, val)) = kv.trim().split_once('=')
                && k == name
            {
                return Some(val.to_string());
            }
        }
    }
    None
}

/// Optional authenticated user for API requests (session cookie or bearer token).
pub struct MaybeUser(pub Option<User>);

/// Required authenticated user for API requests.
pub struct CurrentUser(pub User);

impl FromRequestParts<AppState> for MaybeUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if let Some(v) = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            && let Some(tok) = v.strip_prefix("Bearer ")
        {
            let user = state
                .store
                .token_user(&sha256(tok.trim().as_bytes()))
                .await?;
            return user
                .map(|u| MaybeUser(Some(u)))
                .ok_or(ApiError::unauthorized());
        }
        if let Some(tok) = cookie(parts, SESSION_COOKIE) {
            let user = state.store.session_user(&sha256(tok.as_bytes())).await?;
            if user.is_some()
                && is_mutation(&parts.method)
                && parts.headers.get(CSRF_HEADER).is_none()
            {
                return Err(ApiError::forbidden("missing CSRF header"));
            }
            return Ok(MaybeUser(user));
        }
        Ok(MaybeUser(None))
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        match MaybeUser::from_request_parts(parts, state).await? {
            MaybeUser(Some(u)) => Ok(CurrentUser(u)),
            MaybeUser(None) => Err(ApiError::unauthorized()),
        }
    }
}

fn is_mutation(m: &Method) -> bool {
    matches!(
        *m,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_roundtrip() {
        let h = hash_password("secret");
        assert!(verify_password(&h, "secret"));
        assert!(!verify_password(&h, "Secret"));
        assert!(!verify_password("garbage", "secret"));
    }

    #[test]
    fn token_shape() {
        let (t, h) = new_token();
        assert!(t.starts_with("ggp_"));
        assert_eq!(t.len(), 44);
        assert_eq!(h, sha256(t.as_bytes()));
        assert_ne!(new_token().0, t);
    }
}

#[cfg(test)]
mod async_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Password hashing must not stall other tasks on the runtime.
    #[tokio::test(flavor = "current_thread")]
    async fn password_checks_do_not_block_runtime() {
        let hash = hash_password("secret");
        let ticker = tokio::spawn(async {
            let mut worst = Duration::ZERO;
            let mut last = Instant::now();
            for _ in 0..40 {
                tokio::time::sleep(Duration::from_millis(5)).await;
                let now = Instant::now();
                worst = worst.max(now - last);
                last = now;
            }
            worst
        });
        let checks: Vec<_> = (0..4)
            .map(|_| {
                let h = hash.clone();
                tokio::spawn(async move { verify_password_async(h, "secret".into()).await })
            })
            .collect();
        for c in checks {
            assert!(c.await.unwrap());
        }
        let worst = ticker.await.unwrap();
        assert!(
            worst < Duration::from_millis(60),
            "runtime stalled for {worst:?}"
        );
    }
}
