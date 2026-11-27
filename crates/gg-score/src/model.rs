//! Inputs and outputs of the scorer.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 128-bit content fingerprint (first 16 bytes of BLAKE3). Serialized as lowercase hex.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint(pub [u8; 16]);

impl Fingerprint {
    pub fn of(bytes: &[u8]) -> Fingerprint {
        let h = blake3::hash(bytes);
        let mut out = [0u8; 16];
        out.copy_from_slice(&h.as_bytes()[..16]);
        Fingerprint(out)
    }

    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn from_hex(s: &str) -> Option<Fingerprint> {
        if s.len() != 32 || !s.is_ascii() {
            return None;
        }
        let mut out = [0u8; 16];
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(Fingerprint(out))
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({})", &self.to_hex()[..12])
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Fingerprint::from_hex(&s).ok_or_else(|| serde::de::Error::custom("bad fingerprint"))
    }
}

/// One file touched by the change. `None` content = file absent on that side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FileChange {
    pub path: String,
    /// Previous path when git reported a rename.
    pub old_path: Option<String>,
    pub old: Option<Vec<u8>>,
    pub new: Option<Vec<u8>>,
}

/// Repository-specific path rules (glob patterns).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RepoRules {
    pub generated: Vec<String>,
    pub tests: Vec<String>,
    pub ignored: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ScoreInput {
    pub changes: Vec<FileChange>,
    /// Unit shapes that already exist at the base or were removed within the
    /// history window; re-adding one counts as a duplicate.
    pub known: BTreeSet<Fingerprint>,
    /// Prior raw milli-points per group key (caller filters by author and window).
    pub history: BTreeMap<String, u64>,
    pub rules: RepoRules,
    /// Unit shapes added or restored within the history window: deleting
    /// them again earns no removal credit (no toggle farming).
    #[serde(default)]
    pub recently_added: BTreeSet<Fingerprint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Added,
    BehaviourChange,
    Refactor,
    Moved,
    Duplicate,
    Removed,
    Fallback,
    Ignored,
    Curve,
    Reach,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    pub line: Option<u32>,
    pub text: String,
    pub points_milli: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineItem {
    pub path: String,
    pub unit: Option<String>,
    pub kind: ItemKind,
    pub points_milli: i64,
    pub reasons: Vec<Reason>,
}

/// How one unit changed; stored so reverts can be recognised later.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitTransition {
    pub path: String,
    pub unit: String,
    pub before: Option<Fingerprint>,
    pub after: Option<Fingerprint>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreReport {
    pub scorer_version: u32,
    pub total_milli: u64,
    pub items: Vec<LineItem>,
    /// Raw milli-points per group key, to be stored as history.
    pub groups: BTreeMap<String, u64>,
    pub transitions: Vec<UnitTransition>,
}

impl ScoreReport {
    /// Whole points, rounded half up.
    pub fn points(&self) -> u64 {
        self.total_milli.saturating_add(500) / 1000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_hex_roundtrip() {
        let f = Fingerprint::of(b"hello");
        let json = serde_json::to_string(&f).unwrap();
        assert_eq!(json.len(), 34);
        assert!(
            json[1..33]
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        let back: Fingerprint = serde_json::from_str(&json).unwrap();
        assert_eq!(back, f);
        assert_ne!(Fingerprint::of(b"a"), Fingerprint::of(b"b"));
    }
}
