//! Project and repository name validation.

use crate::error::ApiError;

/// `^[a-z0-9][a-z0-9._-]{0,62}$`, not ending in `.git`, no `..`.
pub fn validate(s: &str) -> Result<(), ApiError> {
    let bytes = s.as_bytes();
    let ok = !bytes.is_empty()
        && bytes.len() <= 63
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|&c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
        && !s.ends_with(".git")
        && !s.contains("..");
    if ok {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!(
            "invalid name {s:?}: use 1-63 lowercase letters, digits, '.', '_' or '-', starting with a letter or digit"
        )))
    }
}

/// First path segments the web app and server use themselves; no user or team may take them.
pub const RESERVED: &[&str] = &[
    "api",
    "assets",
    "login",
    "logout",
    "admin",
    "shop",
    "purse",
    "tokens",
    "guilds",
    "teams",
    "search",
    "settings",
    "new",
    "u",
    "p",
    "explore",
    "dashboard",
    "quests",
    "help",
    "favicon.ico",
];

/// [`validate`] plus the reserved names: for usernames and team slugs, which share the
/// first URL segment (`/<owner>/<repo>`).
pub fn validate_owner(s: &str) -> Result<(), ApiError> {
    validate(s)?;
    if RESERVED.contains(&s) {
        return Err(ApiError::bad_request(format!(
            "{s:?} is reserved; pick another name"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate;

    #[test]
    fn accepts_and_rejects() {
        for good in ["guild", "a", "castle-2", "x.y_z", "0day"] {
            assert!(validate(good).is_ok(), "{good}");
        }
        let long = "a".repeat(64);
        for bad in [
            "",
            "../x",
            "Foo",
            "a.git",
            "-a",
            ".a",
            "a..b",
            "a/b",
            "a b",
            long.as_str(),
        ] {
            assert!(validate(bad).is_err(), "{bad}");
        }
    }
}
