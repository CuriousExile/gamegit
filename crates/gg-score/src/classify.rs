//! File classification: which analysis (if any) a file gets.

use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};

use crate::model::RepoRules;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Rust,
    Go,
    JavaScript,
    TypeScript,
    Tsx,
    Html,
    Css,
}

impl Language {
    /// Languages whose units can be matched with each other (JS/TS/TSX share a grammar family).
    pub fn family(self) -> Language {
        match self {
            Language::JavaScript | Language::TypeScript | Language::Tsx => Language::TypeScript,
            other => other,
        }
    }

    pub fn is_markup(self) -> bool {
        matches!(self, Language::Html | Language::Css)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileClass {
    Code(Language),
    Test(Language),
    Fallback,
    Zero(&'static str),
}

const LOCKFILES: &[&str] = &[
    "Cargo.lock",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "go.sum",
    "bun.lockb",
    "composer.lock",
    "npm-shrinkwrap.json",
];
const DOC_EXT: &[&str] = &["md", "markdown", "mdx", "txt", "rst", "adoc", "svg", "csv"];

fn globs(patterns: &[String]) -> GlobSet {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        // Invalid patterns are skipped rather than failing the whole score.
        if let Ok(g) = Glob::new(p) {
            b.add(g);
        }
    }
    b.build().unwrap_or_else(|_| GlobSet::empty())
}

fn has_dir(path: &str, dir: &str) -> bool {
    path.starts_with(&format!("{dir}/")) || path.contains(&format!("/{dir}/"))
}

/// Whether a path has a structural frontend (used to limit what callers load).
pub fn analysable_path(path: &str) -> bool {
    language_of(path.rsplit('/').next().unwrap_or(path)).is_some()
}

fn language_of(name: &str) -> Option<Language> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" => Language::Rust,
        "go" => Language::Go,
        "js" | "mjs" | "cjs" | "jsx" => Language::JavaScript,
        "ts" | "mts" | "cts" => Language::TypeScript,
        "tsx" => Language::Tsx,
        "html" | "htm" => Language::Html,
        "css" => Language::Css,
        _ => return None,
    })
}

fn is_generated_header(text: &str) -> bool {
    text.lines().take(5).any(|l| {
        (l.contains("Code generated") && l.contains("DO NOT EDIT")) || l.contains("@generated")
    })
}

fn is_test_path(path: &str, name: &str) -> bool {
    has_dir(path, "tests")
        || has_dir(path, "test")
        || has_dir(path, "__tests__")
        || name.ends_with("_test.go")
        || name.contains(".test.")
        || name.contains(".spec.")
}

/// Decides how a file is analysed. First matching rule wins.
/// Data and configuration formats: not a programming language, never scored.
const DATA_EXT: &[&str] = &[
    "json",
    "jsonc",
    "json5",
    "yaml",
    "yml",
    "toml",
    "xml",
    "ini",
    "cfg",
    "conf",
    "properties",
    "env",
    "plist",
];
/// Build output directories.
const BUILD_DIRS: &[&str] = &["vendor", "node_modules", "dist", "build", "out", "target"];

/// Machine-written text: a very long line or a high average line length.
fn looks_minified(text: &str) -> bool {
    let mut lines = 0usize;
    let mut longest = 0usize;
    for l in text.lines() {
        lines += 1;
        longest = longest.max(l.len());
    }
    longest > 5_000 || (text.len() > 20_000 && text.len() / lines.max(1) > 300)
}

/// Repository rules compiled once per scoring run.
pub struct Classifier {
    ignored: GlobSet,
    generated: GlobSet,
    tests: GlobSet,
}

impl Classifier {
    pub fn new(rules: &RepoRules) -> Classifier {
        Classifier {
            ignored: globs(&rules.ignored),
            generated: globs(&rules.generated),
            tests: globs(&rules.tests),
        }
    }

    /// Decides how a file is analysed. First matching rule wins.
    pub fn classify(&self, path: &str, content: &[u8]) -> FileClass {
        if self.ignored.is_match(path) {
            return FileClass::Zero("ignored by repository rules");
        }
        let head = &content[..content.len().min(8192)];
        if head.contains(&0) {
            return FileClass::Zero("binary");
        }
        let Ok(text) = std::str::from_utf8(content) else {
            return FileClass::Zero("binary");
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
        let ext = ext.as_deref();
        if LOCKFILES.contains(&name) || matches!(ext, Some("lock" | "lockb" | "sum")) {
            return FileClass::Zero("lockfile");
        }
        if self.generated.is_match(path)
            || BUILD_DIRS.iter().any(|d| has_dir(path, d))
            || has_dir(path, "__snapshots__")
            || name.ends_with(".min.js")
            || name.ends_with(".min.css")
            || matches!(ext, Some("map" | "snap"))
            || is_generated_header(text)
            || looks_minified(text)
        {
            return FileClass::Zero("generated");
        }
        if ext.is_some_and(|e| DOC_EXT.contains(&e))
            || name.starts_with("LICENSE")
            || name.starts_with("CHANGELOG")
        {
            return FileClass::Zero("documentation");
        }
        if ext.is_some_and(|e| DATA_EXT.contains(&e)) {
            return FileClass::Zero("data");
        }
        match language_of(name) {
            Some(lang) if self.tests.is_match(path) || is_test_path(path, name) => {
                FileClass::Test(lang)
            }
            Some(lang) => FileClass::Code(lang),
            None => FileClass::Fallback,
        }
    }
}

/// [`Classifier::classify`] with rules compiled for this one call.
pub fn classify(path: &str, content: &[u8], rules: &RepoRules) -> FileClass {
    Classifier::new(rules).classify(path, content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RepoRules;

    fn c(path: &str, content: &str) -> FileClass {
        classify(path, content.as_bytes(), &RepoRules::default())
    }

    #[test]
    fn classifies_languages_and_tests() {
        assert_eq!(c("src/a.rs", "fn a() {}"), FileClass::Code(Language::Rust));
        assert_eq!(
            c("crates/x/tests/it.rs", ""),
            FileClass::Test(Language::Rust)
        );
        assert_eq!(c("pkg/a_test.go", ""), FileClass::Test(Language::Go));
        assert_eq!(c("pkg/a.go", ""), FileClass::Code(Language::Go));
        assert_eq!(c("web/a.test.tsx", ""), FileClass::Test(Language::Tsx));
        assert_eq!(
            c("x/__tests__/b.js", ""),
            FileClass::Test(Language::JavaScript)
        );
        assert_eq!(c("x/b.spec.ts", ""), FileClass::Test(Language::TypeScript));
        assert_eq!(c("x/b.mjs", ""), FileClass::Code(Language::JavaScript));
        assert_eq!(c("a.css", ""), FileClass::Code(Language::Css));
        assert_eq!(c("index.html", ""), FileClass::Code(Language::Html));
        assert_eq!(c("build.sh", "echo hi"), FileClass::Fallback);
        assert_eq!(c("dist/index.js", "x"), FileClass::Zero("generated"));
        assert_eq!(c("Foo.JS", "x"), FileClass::Code(Language::JavaScript));
        assert_eq!(c("uv.lock", "x"), FileClass::Zero("lockfile"));
        assert_eq!(c("conf/app.yaml", "a: 1"), FileClass::Zero("data"));
    }

    #[test]
    fn zero_classes() {
        assert_eq!(c("README.md", "# hi"), FileClass::Zero("documentation"));
        assert_eq!(c("docs/guide.txt", "x"), FileClass::Zero("documentation"));
        assert_eq!(c("Cargo.lock", "x"), FileClass::Zero("lockfile"));
        assert_eq!(
            c("web/package-lock.json", "{}"),
            FileClass::Zero("lockfile")
        );
        assert_eq!(c("vendor/x.go", "package x"), FileClass::Zero("generated"));
        assert_eq!(
            c("web/node_modules/a/i.js", ""),
            FileClass::Zero("generated")
        );
        assert_eq!(c("a.min.js", ""), FileClass::Zero("generated"));
        assert_eq!(
            c(
                "pb/a.go",
                "// Code generated by protoc. DO NOT EDIT.\npackage pb"
            ),
            FileClass::Zero("generated")
        );
        let rules = RepoRules {
            ignored: vec!["docs/**".into()],
            ..Default::default()
        };
        assert_eq!(
            classify("docs/x.rs", b"fn a() {}", &rules),
            FileClass::Zero("ignored by repository rules")
        );
        let rules = RepoRules {
            generated: vec!["src/gen/**".into()],
            tests: vec!["e2e/**".into()],
            ..Default::default()
        };
        assert_eq!(
            classify("src/gen/a.rs", b"", &rules),
            FileClass::Zero("generated")
        );
        assert_eq!(
            classify("e2e/a.ts", b"", &rules),
            FileClass::Test(Language::TypeScript)
        );
    }

    #[test]
    fn binary_and_non_utf8_are_zero() {
        assert_eq!(
            classify("a.rs", b"\x00\x01", &RepoRules::default()),
            FileClass::Zero("binary")
        );
        assert_eq!(
            classify("a.rs", b"caf\xe9", &RepoRules::default()),
            FileClass::Zero("binary")
        );
    }
}
