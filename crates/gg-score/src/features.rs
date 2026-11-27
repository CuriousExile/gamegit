//! Functionality features measured on a unit, and their multiset difference.

use std::collections::{BTreeMap, BTreeSet};

use crate::lang::LangSpec;
use crate::tree::{NNode, bound_names, shape_in};
use crate::units::Unit;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FeatureKind {
    Outcome,
    Surface,
    Integration,
    Data,
    Statement,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feature {
    pub kind: FeatureKind,
    /// Identity used for the multiset difference.
    pub sig: String,
    pub line: u32,
    /// Human label for reasons ("if", "verify", "pub fn login").
    pub label: String,
}

type Renames = BTreeMap<Box<str>, Box<str>>;

struct Cx<'a> {
    /// The unit body's final statement: a `return` there is not early.
    tail: Option<*const NNode>,
    spec: &'a LangSpec,
    renames: &'a Renames,
    bound: BTreeSet<Box<str>>,
    /// Else branches already judged identical to their if branch.
    skip: BTreeSet<*const NNode>,
    out: Vec<Feature>,
}

fn is_empty(n: &NNode) -> bool {
    n.children.is_empty()
        && n.text.is_none()
        && n.kind.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
        && n.kind.len() > 1
}

/// A literal (or `_`), possibly wrapped in single-child nodes.
fn literal_like(n: &NNode, spec: &LangSpec) -> bool {
    if n.children.is_empty() {
        return n.kind == "_"
            || spec.string_kinds.contains(&n.kind)
            || spec.number_kinds.contains(&n.kind)
            || n.kind.contains("literal")
            || matches!(
                n.kind,
                "true" | "false" | "null" | "nil" | "undefined" | "number" | "string"
            );
    }
    n.children.len() == 1 && literal_like(&n.children[0], spec)
}

/// The statement inside an `else` wrapper (Rust/JS `else_clause`), or the branch itself.
fn branch_body(n: &NNode) -> &NNode {
    if n.kind.ends_with("else_clause") {
        n.children.last().unwrap_or(n)
    } else {
        n
    }
}

impl Cx<'_> {
    fn sig_of(&self, n: &NNode) -> String {
        shape_in(n, self.spec, self.renames, &self.bound, false).to_hex()[..16].to_string()
    }

    fn push(&mut self, kind: FeatureKind, sig: String, line: u32, label: String) {
        self.out.push(Feature {
            kind,
            sig,
            line,
            label,
        });
    }

    fn walk(&mut self, n: &NNode, parent: Option<&NNode>) {
        let fr = &self.spec.features;
        if let Some((_, cond, label)) = fr.outcome_kinds.iter().find(|(k, _, _)| *k == n.kind) {
            let chained = fr
                .else_if
                .iter()
                .any(|(e, i)| *e == n.kind && n.children.iter().any(|c| c.kind == *i));
            let is_tail = *label == "early return"
                && (self.tail == Some(n as *const NNode)
                    || parent.is_some_and(|p| {
                        self.tail == Some(p as *const NNode) && p.children.len() == 1
                    }));
            // Branches that do nothing, or the same thing either way, change no result.
            let empty = ["consequence", "body"]
                .iter()
                .filter_map(|f| n.child(f))
                .any(is_empty)
                || (n.kind.ends_with("else_clause") && is_empty(branch_body(n)));
            let mut identical = false;
            if let (Some(c), Some(a)) = (n.child("consequence"), n.child("alternative"))
                && self.sig_of(c) == self.sig_of(branch_body(a))
            {
                identical = true;
                self.skip.insert(a as *const NNode);
            }
            let skipped = self.skip.contains(&(n as *const NNode));
            // `1 => 7` in a lookup table is data, not a distinct outcome.
            let table_row = n.child(cond).is_some_and(|c| literal_like(c, self.spec))
                && n.child("value").is_some_and(|v| literal_like(v, self.spec));
            if table_row && !chained {
                self.push(
                    FeatureKind::Statement,
                    self.sig_of(n),
                    n.line,
                    "statement".into(),
                );
            } else if !chained && !is_tail && !empty && !identical && !skipped {
                let cond_sig = n.child(cond).map(|c| self.sig_of(c)).unwrap_or_default();
                self.push(
                    FeatureKind::Outcome,
                    format!("{}:{cond_sig}", n.kind),
                    n.line,
                    label.to_string(),
                );
            }
        }
        if let Some((_, field)) = fr.call_kinds.iter().find(|(k, _)| *k == n.kind)
            && let Some(name) = n.child(field).and_then(|c| callee(c, self.spec))
        {
            let name = self
                .renames
                .get(name.as_str())
                .map(|r| r.to_string())
                .unwrap_or(name);
            if !self.bound.contains(name.as_str()) {
                let name = if fr.macro_kinds.contains(&n.kind) {
                    format!("{name}!")
                } else {
                    name
                };
                if fr.outcome_calls.contains(&name.as_str()) {
                    self.push(
                        FeatureKind::Outcome,
                        format!("call:{name}:{}", self.sig_of(n)),
                        n.line,
                        name.clone(),
                    );
                }
                if !fr.plumbing.contains(&name.as_str()) {
                    self.push(FeatureKind::Integration, name.clone(), n.line, name);
                }
            }
        }
        for (parent, field) in fr.param_fields {
            if *parent != "*" && *parent != n.kind {
                continue;
            }
            if let Some(list) = n.child(field) {
                for p in &list.children {
                    let ty = p
                        .child("type")
                        .map(|t| self.sig_of(t))
                        .unwrap_or_else(|| self.sig_of(p));
                    self.push(
                        FeatureKind::Data,
                        format!("param:{ty}"),
                        p.line,
                        "parameter".into(),
                    );
                }
            }
        }
        for (if_kind, field) in fr.else_fields {
            if *if_kind == n.kind
                && let Some(alt) = n.child(field).filter(|a| a.kind != *if_kind)
                && !is_empty(alt)
                && !self.skip.contains(&(alt as *const NNode))
            {
                self.push(
                    FeatureKind::Outcome,
                    format!("else:{}", self.sig_of(alt)),
                    alt.line,
                    "else".into(),
                );
            }
        }
        if let Some(extra) = fr.extra {
            for (kind, sig, label) in extra(n) {
                self.push(kind, sig, n.line, label);
            }
        }
        if fr.statement_kinds.contains(&n.kind) {
            self.push(
                FeatureKind::Statement,
                self.sig_of(n),
                n.line,
                "statement".into(),
            );
        }
        if let Some((_, field)) = fr.field_kinds.iter().find(|(k, _)| *k == n.kind) {
            let name = n
                .child(field)
                .and_then(|c| c.first_text())
                .unwrap_or("")
                .to_string();
            self.push(
                FeatureKind::Data,
                format!("field:{name}"),
                n.line,
                format!("field {name}"),
            );
            if (self.spec.units.is_public)(n) {
                self.push(
                    FeatureKind::Surface,
                    format!("pub-field:{name}"),
                    n.line,
                    format!("public field {name}"),
                );
            }
        }
        if let Some((_, field)) = fr.variant_kinds.iter().find(|(k, _)| *k == n.kind) {
            let members: Vec<&NNode> = if *field == "*" {
                n.children.iter().collect()
            } else {
                vec![n]
            };
            for m in members {
                let name_node = if *field == "*" {
                    Some(m)
                } else {
                    m.child(field)
                };
                let name = name_node
                    .and_then(|c| c.first_text())
                    .unwrap_or("")
                    .to_string();
                self.push(
                    FeatureKind::Surface,
                    format!("variant:{name}"),
                    m.line,
                    format!("member {name}"),
                );
            }
        }
        if let Some(p) = parent
            && fr.block_kinds.contains(&p.kind)
        {
            self.push(
                FeatureKind::Statement,
                self.sig_of(n),
                n.line,
                "statement".into(),
            );
        }
        for c in &n.children {
            self.walk(c, Some(n));
        }
    }
}

/// Final name segment of a callee expression (`db::find` → `find`, `s.m` → `m`).
pub fn callee(n: &NNode, spec: &LangSpec) -> Option<String> {
    if let Some(t) = &n.text {
        return Some(t.to_string());
    }
    if let Some((_, f)) = spec.path_kinds.iter().find(|(k, _)| *k == n.kind) {
        return n.child(f).and_then(|c| callee(c, spec));
    }
    for f in ["field", "property", "function", "name"] {
        if let Some(c) = n.child(f) {
            return callee(c, spec);
        }
    }
    None
}

/// All features of a unit. `renames` maps new names to old ones (see matching).
pub fn measure(spec: &LangSpec, unit: &Unit, renames: &Renames) -> Vec<Feature> {
    // Descend through blocks to the body's final statement.
    let tail = unit.node.child("body").map(|body| {
        let mut t = body;
        while spec.features.block_kinds.contains(&t.kind) || t.kind.ends_with("block") {
            match t.children.last() {
                Some(last) => t = last,
                None => break,
            }
        }
        t as *const NNode
    });
    let mut cx = Cx {
        tail,
        spec,
        renames,
        bound: bound_names(&unit.node, spec),
        skip: BTreeSet::new(),
        out: Vec::new(),
    };
    // An empty public function offers nothing yet.
    let empty_fn = unit.kind == crate::units::UnitKind::Function
        && unit.node.child("body").is_some_and(is_empty);
    if unit.public && !empty_fn {
        let name = unit.name.clone().unwrap_or_else(|| unit.key.clone());
        let kind = format!("{:?}", unit.kind).to_lowercase();
        cx.push(
            FeatureKind::Surface,
            format!("pub:{kind}:{name}"),
            unit.line,
            format!("public {kind} {name}"),
        );
    }
    cx.walk(&unit.node, None);
    let mut out = cx.out;
    // Each distinct callee is one integration, however often it is called.
    let mut seen = BTreeSet::new();
    out.retain(|f| f.kind != FeatureKind::Integration || seen.insert(f.sig.clone()));
    out.sort_by(|a, b| (a.line, a.kind, &a.sig).cmp(&(b.line, b.kind, &b.sig)));
    out
}

/// Features in `new` that `old` does not have (multiset difference by kind and sig).
pub fn added(old: &[Feature], new: &[Feature]) -> Vec<Feature> {
    let mut have: BTreeMap<(FeatureKind, &str), usize> = BTreeMap::new();
    for f in old {
        *have.entry((f.kind, f.sig.as_str())).or_default() += 1;
    }
    let mut out = Vec::new();
    for f in new {
        match have.get_mut(&(f.kind, f.sig.as_str())) {
            Some(n) if *n > 0 => *n -= 1,
            _ => out.push(f.clone()),
        }
    }
    out.sort_by(|a, b| (a.line, a.kind, &a.sig).cmp(&(b.line, b.kind, &b.sig)));
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{Language, lang::spec_for, units::tests::rust_units};

    fn feats(src: &str) -> Vec<Feature> {
        let u = rust_units("a.rs", src).remove(0);
        measure(spec_for(Language::Rust), &u, &BTreeMap::new())
    }
    fn count(f: &[Feature], k: FeatureKind) -> usize {
        f.iter().filter(|x| x.kind == k).count()
    }

    const LOGIN: &str = r#"pub fn login(u: &str, p: &str) -> Result<T> {
    let user = db::find(u)?;
    if !verify(p) {
        bail!("no")
    }
    Ok(user)
}"#;

    #[test]
    fn measures_outcomes_calls_and_data() {
        let f = feats(LOGIN);
        assert_eq!(count(&f, FeatureKind::Surface), 1, "{f:#?}");
        assert_eq!(count(&f, FeatureKind::Data), 2);
        let calls: Vec<&str> = f
            .iter()
            .filter(|x| x.kind == FeatureKind::Integration)
            .map(|x| x.sig.as_str())
            .collect();
        let mut calls_sorted = calls.clone();
        calls_sorted.sort();
        // `Ok` is plumbing, not integration.
        assert_eq!(calls_sorted, vec!["bail!", "find", "verify"]);
        let outcomes: Vec<&str> = f
            .iter()
            .filter(|x| x.kind == FeatureKind::Outcome)
            .map(|x| x.label.as_str())
            .collect();
        assert_eq!(outcomes.len(), 3, "{outcomes:?}");
        assert!(outcomes.contains(&"?") && outcomes.contains(&"if") && outcomes.contains(&"bail!"));
        assert!(count(&f, FeatureKind::Statement) >= 2);
        let iff = f.iter().find(|x| x.label == "if").unwrap();
        assert_eq!(iff.line, 3);
    }

    #[test]
    fn added_is_multiset_difference() {
        let old = feats("fn f(x: u8) -> u8 { if x > 1 { return 1; } 0 }");
        let new = feats("fn f(x: u8) -> u8 { if x > 1 { return 1; } if x > 1 { return 1; } 0 }");
        let add = added(&old, &new);
        assert_eq!(count(&add, FeatureKind::Outcome), 2, "{add:#?}"); // one if + one return
        assert!(added(&new, &new).is_empty());
        // Renaming a local or parameter adds nothing.
        let renamed = feats("fn f(y: u8) -> u8 { let z = y; if z > 1 { return 1; } 0 }");
        let base = feats("fn f(x: u8) -> u8 { let w = x; if w > 1 { return 1; } 0 }");
        assert!(
            added(&base, &renamed).is_empty(),
            "{:#?}",
            added(&base, &renamed)
        );
    }

    #[test]
    fn else_if_chain_counts_like_match() {
        let chain =
            feats("fn f(x: u8) -> u8 { if x == 1 { a() } else if x == 2 { b() } else { c() } }");
        let mat = feats("fn f(x: u8) -> u8 { match x { 1 => a(), 2 => b(), _ => c() } }");
        assert_eq!(
            count(&chain, FeatureKind::Outcome),
            count(&mat, FeatureKind::Outcome)
        );
    }

    #[test]
    fn struct_fields_are_data_and_surface() {
        let f = feats("pub struct S { pub a: u8, b: u8 }");
        assert_eq!(count(&f, FeatureKind::Data), 2);
        assert_eq!(count(&f, FeatureKind::Surface), 2); // the type + pub field a
        let e = feats("pub enum E { A, B(u8) }");
        assert_eq!(count(&e, FeatureKind::Surface), 3);
    }

    #[test]
    fn final_return_is_not_an_early_return() {
        let f = feats("fn f(x: u8) -> u8 { let y = x + 1; return y; }");
        assert_eq!(count(&f, FeatureKind::Outcome), 0, "{f:#?}");
        let g = feats("fn f(x: u8) -> u8 { if x > 1 { return 0; } return x; }");
        assert_eq!(count(&g, FeatureKind::Outcome), 2, "{g:#?}");
    }

    #[test]
    fn loops_are_not_outcomes() {
        let f = feats(
            "fn f(xs: &[u8]) -> u32 { let mut t = 0; for x in xs { t += *x as u32; } while t > 9 { t -= 1; } loop { break; } t }",
        );
        assert_eq!(count(&f, FeatureKind::Outcome), 1, "{f:#?}"); // only the break
    }

    #[test]
    fn each_callee_counts_once_per_unit() {
        let f = feats("fn f() { log(1); log(2); log(3); }");
        assert_eq!(count(&f, FeatureKind::Integration), 1);
    }

    #[test]
    fn local_closures_are_not_integration() {
        let f = feats("fn f() { let g = |x: u8| x; g(1); }");
        assert_eq!(count(&f, FeatureKind::Integration), 0, "{f:#?}");
    }
}
