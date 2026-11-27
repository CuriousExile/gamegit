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
    let ext = name.rsplit_once('.')?.1;
    Some(match ext {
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
pub fn classify(path: &str, content: &[u8], rules: &RepoRules) -> FileClass {
    if globs(&rules.ignored).is_match(path) {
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
    if LOCKFILES.contains(&name) {
        return FileClass::Zero("lockfile");
    }
    if globs(&rules.generated).is_match(path)
        || has_dir(path, "vendor")
        || has_dir(path, "node_modules")
        || name.ends_with(".min.js")
        || name.ends_with(".min.css")
        || name.ends_with(".map")
        || is_generated_header(text)
    {
        return FileClass::Zero("generated");
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    if ext.as_deref().is_some_and(|e| DOC_EXT.contains(&e))
        || name.starts_with("LICENSE")
        || name.starts_with("CHANGELOG")
    {
        return FileClass::Zero("documentation");
    }
    match language_of(name) {
        Some(lang) if globs(&rules.tests).is_match(path) || is_test_path(path, name) => {
            FileClass::Test(lang)
        }
        Some(lang) => FileClass::Code(lang),
        None => FileClass::Fallback,
    }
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
