//! Units: the pieces of code that are matched, compared and scored.

use std::collections::BTreeMap;

use crate::Language;
use crate::lang::{LangSpec, UnitShape};
use crate::tree::NNode;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnitKind {
    Function,
    Type,
    Impl,
    Constant,
    Imports,
    TopLevel,
    StyleRule,
    Element,
}

#[derive(Clone, Debug)]
pub struct Unit {
    /// Qualified key, unique within the file (`S::new`, `impl Display for S`, `<imports>`).
    pub key: String,
    /// Final name segment, when the unit has one.
    pub name: Option<String>,
    pub kind: UnitKind,
    pub language: Language,
    pub path: String,
    pub node: NNode,
    pub is_test: bool,
    pub public: bool,
    pub line: u32,
    pub end_line: u32,
}

struct Walk<'a> {
    spec: &'a LangSpec,
    path: &'a str,
    out: Vec<Unit>,
    imports: Vec<NNode>,
    toplevel: Vec<NNode>,
    file_is_test: bool,
}

impl Walk<'_> {
    fn push(
        &mut self,
        kind: UnitKind,
        key: String,
        name: Option<String>,
        node: NNode,
        is_test: bool,
        public: bool,
    ) {
        self.out.push(Unit {
            key,
            name,
            kind,
            language: self.spec.language,
            path: self.path.to_string(),
            line: node.line,
            end_line: node.end_line,
            node,
            is_test: is_test || self.file_is_test,
            public,
        });
    }

    fn items(&mut self, items: &[NNode], prefix: Option<&str>, in_test: bool, exported: bool) {
        let rules = &self.spec.units;
        let mut attrs: Vec<&NNode> = Vec::new();
        for item in items {
            if rules.attribute_kinds.contains(&item.kind) {
                attrs.push(item);
                continue;
            }
            let is_test = in_test || (rules.is_test)(item, &attrs);
            let public = exported || (rules.is_public)(item);
            let sep = rules.key_sep;
            let qualify = |name: &str| match prefix {
                Some(p) => format!("{p}{sep}{name}"),
                None => name.to_string(),
            };
            match (rules.classify)(item) {
                Some(UnitShape::Unit(kind, name)) => {
                    let key = qualify(&name);
                    let last = name.rsplit(sep).next().map(str::to_string);
                    self.push(kind, key, last, item.clone(), is_test, public);
                }
                Some(UnitShape::Container {
                    header,
                    prefix: inner,
                    body,
                }) => {
                    let mut head = item.clone();
                    let members = head
                        .children
                        .iter()
                        .position(|c| {
                            c.field == Some(body) || (c.kind == body && c.field.is_none())
                        })
                        .map(|i| head.children.remove(i));
                    if let Some((kind, name)) = header {
                        let key = qualify(&name);
                        self.push(kind, key, None, head, is_test, public);
                    }
                    if let Some(members) = members {
                        let inner = qualify(&inner);
                        self.items(&members.children, Some(&inner), is_test, false);
                    }
                }
                Some(UnitShape::Transparent { field, exports }) => {
                    let inner: Vec<NNode> = match item.child(field) {
                        Some(d) => vec![d.clone()],
                        // Keywords and punctuation of the wrapper are not items.
                        None => item
                            .children
                            .iter()
                            .filter(|c| !c.children.is_empty() || (rules.classify)(c).is_some())
                            .cloned()
                            .collect(),
                    };
                    self.items(&inner, prefix, is_test, exported || exports);
                }
                Some(UnitShape::Imports) => self.imports.push(item.clone()),
                None => self.toplevel.push(item.clone()),
            }
            attrs.clear();
        }
    }
}

fn synthetic(kind: &'static str, children: Vec<NNode>) -> NNode {
    let line = children.first().map_or(1, |c| c.line);
    let end_line = children.last().map_or(1, |c| c.end_line);
    NNode {
        kind,
        field: None,
        text: None,
        children,
        line,
        end_line,
    }
}

/// Splits a normalized file into units. Keys are made unique with `#2`, `#3`, … in source order.
pub fn extract_units(spec: &LangSpec, path: &str, root: &NNode, file_is_test: bool) -> Vec<Unit> {
    let mut w = Walk {
        spec,
        path,
        out: Vec::new(),
        imports: Vec::new(),
        toplevel: Vec::new(),
        file_is_test,
    };
    w.items(&root.children, None, false, false);
    let Walk {
        mut out,
        imports,
        toplevel,
        ..
    } = w;
    if !imports.is_empty() {
        let node = synthetic("<imports>", imports);
        out.push(Unit {
            key: "<imports>".into(),
            name: None,
            kind: UnitKind::Imports,
            language: spec.language,
            path: path.into(),
            line: node.line,
            end_line: node.end_line,
            node,
            is_test: file_is_test,
            public: false,
        });
    }
    if !toplevel.is_empty() {
        let node = synthetic("<toplevel>", toplevel);
        out.push(Unit {
            key: "<toplevel>".into(),
            name: None,
            kind: UnitKind::TopLevel,
            language: spec.language,
            path: path.into(),
            line: node.line,
            end_line: node.end_line,
            node,
            is_test: file_is_test,
            public: false,
        });
    }
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for u in &mut out {
        let n = seen.entry(u.key.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            u.key = format!("{}#{}", u.key, n);
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        Language, ScoringProfile,
        lang::spec_for,
        tree::{ParseOutcome, normalize},
    };

    pub(crate) fn rust_units(path: &str, src: &str) -> Vec<Unit> {
        let spec = spec_for(Language::Rust);
        let ParseOutcome::Ok(root) = normalize(spec, src, &ScoringProfile::default()) else {
            panic!("parse")
        };
        extract_units(spec, path, &root, false)
    }

    const FILE: &str = r#"
use std::fmt::Display;

pub struct S { pub a: u8, b: u8 }

impl S {
    pub fn new() -> S { S { a: 1, b: 2 } }
    fn helper(&self) -> u8 { self.b }
}

impl Display for S {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.a) }
}

fn main() {}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn t() {}
}
"#;

    #[test]
    fn extracts_rust_units() {
        let units = rust_units("src/s.rs", FILE);
        let keys: Vec<&str> = units.iter().map(|u| u.key.as_str()).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        let mut want = vec![
            "<imports>",
            "S",
            "impl S",
            "S::new",
            "S::helper",
            "impl Display for S",
            "impl Display for S::fmt",
            "main",
            "tests::t",
        ];
        want.sort();
        assert_eq!(sorted, want, "{keys:?}");
        let get = |k: &str| units.iter().find(|u| u.key == k).unwrap();
        assert!(get("tests::t").is_test);
        assert!(!get("main").is_test);
        assert!(get("S").public);
        assert!(get("S::new").public);
        assert!(!get("S::helper").public);
        assert_eq!(get("S::new").kind, UnitKind::Function);
        assert_eq!(get("S").kind, UnitKind::Type);
        assert_eq!(get("impl S").kind, UnitKind::Impl);
        assert_eq!(get("<imports>").kind, UnitKind::Imports);
        assert_eq!(get("S::new").name.as_deref(), Some("new"));
        assert_eq!(get("main").line, 15);
        assert!(units.iter().all(|u| u.path == "src/s.rs"));
        // The impl header no longer contains the method bodies.
        assert!(crate::tree::node_count(&get("impl S").node) < 10);
    }

    #[test]
    fn cfg_test_module_marks_helpers() {
        let units = rust_units(
            "a.rs",
            "#[cfg(test)]\nmod tests { fn helper() {} #[tokio::test] async fn t() {} }\n#[cfg(feature = \"x\")]\nfn real() {}\n#[sqlx::test(migrations = \"m\")]\nfn db() {}",
        );
        let get = |k: &str| units.iter().find(|u| u.key == k).unwrap();
        assert!(get("tests::helper").is_test);
        assert!(get("tests::t").is_test);
        assert!(!get("real").is_test);
        assert!(get("db").is_test);
    }

    #[test]
    fn duplicate_keys_get_suffixes() {
        let units = rust_units("a.rs", "fn a() {}\nmod m { fn a() {} }\nfn a() { 1; }");
        let keys: Vec<&str> = units.iter().map(|u| u.key.as_str()).collect();
        assert_eq!(keys, vec!["a", "m::a", "a#2"]);
    }

    #[test]
    fn test_file_marks_every_unit() {
        let spec = spec_for(Language::Rust);
        let ParseOutcome::Ok(root) = normalize(spec, "fn a() {}", &ScoringProfile::default())
        else {
            panic!()
        };
        assert!(extract_units(spec, "tests/a.rs", &root, true)[0].is_test);
    }
}
