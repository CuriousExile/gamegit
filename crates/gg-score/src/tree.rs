//! Trivia-free normalized syntax trees and their fingerprints.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Fingerprint, ScoringProfile, lang::LangSpec};

/// A normalized syntax node. Leaves carry text only when they are named
/// (identifiers, literals); anonymous tokens are identified by `kind` alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NNode {
    pub kind: &'static str,
    pub field: Option<&'static str>,
    pub text: Option<Box<str>>,
    pub children: Vec<NNode>,
    /// 1-based first line.
    pub line: u32,
    /// 1-based last line.
    pub end_line: u32,
}

impl NNode {
    /// First child stored under `field`.
    pub fn child(&self, field: &str) -> Option<&NNode> {
        self.children.iter().find(|c| c.field == Some(field))
    }

    /// Text of the first leaf in this subtree (useful for names).
    pub fn first_text(&self) -> Option<&str> {
        if let Some(t) = &self.text {
            return Some(t);
        }
        self.children.iter().find_map(|c| c.first_text())
    }
}

#[derive(Debug)]
pub enum ParseOutcome {
    Ok(NNode),
    SyntaxErrors,
    TooDeep,
    TooLarge,
}

/// Parses `src` and strips everything that cannot change behaviour.
pub fn normalize(spec: &LangSpec, src: &str, profile: &ScoringProfile) -> ParseOutcome {
    if src.len() > profile.max_file_bytes {
        return ParseOutcome::TooLarge;
    }
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let src = src.replace("\r\n", "\n");
    let mut parser = tree_sitter::Parser::new();
    if parser.set_language(&(spec.ts)()).is_err() {
        return ParseOutcome::SyntaxErrors;
    }
    let Some(tree) = parser.parse(&src, None) else {
        return ParseOutcome::SyntaxErrors;
    };
    let root = tree.root_node();
    if exceeds_depth(root, profile.max_depth) {
        return ParseOutcome::TooDeep;
    }
    if root.has_error() {
        return ParseOutcome::SyntaxErrors;
    }
    match build(spec, root, src.as_bytes(), None) {
        Some(n) => ParseOutcome::Ok(n),
        None => ParseOutcome::Ok(NNode {
            kind: spec.names().kind(root.kind_id()),
            field: None,
            text: None,
            children: Vec::new(),
            line: 1,
            end_line: 1,
        }),
    }
}

/// Iterative depth check so pathological input cannot overflow the stack.
fn exceeds_depth(root: tree_sitter::Node<'_>, limit: usize) -> bool {
    let mut cursor = root.walk();
    let mut depth = 0usize;
    loop {
        if cursor.goto_first_child() {
            depth += 1;
            if depth > limit {
                return true;
            }
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return false;
            }
            depth -= 1;
        }
    }
}

fn canonical_number(raw: &str) -> String {
    let mut s: String = raw
        .chars()
        .filter(|&c| c != '_')
        .collect::<String>()
        .to_ascii_lowercase();
    if s.starts_with('.') {
        s.insert(0, '0');
    }
    if s.ends_with('.') && s.len() > 1 {
        s.pop();
    }
    // `1e+10` ≡ `1e10` (hex digits never contain `e+`).
    if !s.starts_with("0x") {
        s = s.replace("e+", "e");
    }
    s
}

fn string_content(node: tree_sitter::Node<'_>, src: &[u8], out: &mut String) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.named_child_count() == 0 {
            let text = child.utf8_text(src).unwrap_or("");
            // A quote escaped only because of the delimiter is the same character.
            match text {
                "\\'" => out.push('\''),
                "\\\"" => out.push('"'),
                _ => out.push_str(text),
            }
        } else {
            string_content(child, src, out);
        }
    }
}

fn is_statement_like(kind: &str) -> bool {
    kind.ends_with("statement") || kind.ends_with("declaration") || kind.ends_with("item")
}

/// Depth is bounded by `exceeds_depth` before this runs.
fn build(
    spec: &LangSpec,
    node: tree_sitter::Node<'_>,
    src: &[u8],
    field: Option<&'static str>,
) -> Option<NNode> {
    let kind = spec.names().kind(node.kind_id());
    // A stray `;` is no statement at all.
    if spec.comment_kinds.contains(&kind) || kind == "empty_statement" {
        return None;
    }
    if !node.is_named() && spec.drop_tokens.contains(&kind) {
        return None;
    }
    let line = node.start_position().row as u32 + 1;
    let end_line = node.end_position().row as u32 + 1;
    let leaf = |text: Option<Box<str>>| NNode {
        kind,
        field,
        text,
        children: Vec::new(),
        line,
        end_line,
    };
    if spec.string_kinds.contains(&kind) {
        let mut content = String::new();
        string_content(node, src, &mut content);
        return Some(leaf(Some(content.into())));
    }
    if spec.number_kinds.contains(&kind) {
        let raw = node.utf8_text(src).unwrap_or("");
        return Some(leaf(Some(canonical_number(raw).into())));
    }
    if spec.text_kinds.contains(&kind) {
        let raw = node.utf8_text(src).unwrap_or("");
        let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return None;
        }
        return Some(leaf(Some(text.into())));
    }
    if node.child_count() == 0 {
        let text = node
            .is_named()
            .then(|| node.utf8_text(src).unwrap_or("").into());
        return Some(leaf(text));
    }
    let mut children = Vec::with_capacity(node.child_count() as usize);
    let mut cursor = node.walk();
    let all: Vec<tree_sitter::Node<'_>> = node.children(&mut cursor).collect();
    let raw_tokens = spec.token_tree_kinds.contains(&kind);
    for (i, child) in all.iter().enumerate() {
        let f = spec.names().field(node.field_name_for_child(i as u32));
        let ck = spec.names().kind(child.kind_id());
        // Inside macro arguments `,` and `;` carry meaning (`vec![0; n]` vs `vec![0, n]`);
        // only a trailing comma before the closing delimiter is formatting.
        if raw_tokens && !child.is_named() && (ck == "," || ck == ";") {
            let next = all.get(i + 1).map(|n| spec.names().kind(n.kind_id()));
            let trailing = ck == "," && matches!(next, None | Some(")" | "]" | "}"));
            if !trailing {
                let line = child.start_position().row as u32 + 1;
                children.push(NNode {
                    kind: ck,
                    field: f,
                    text: None,
                    children: Vec::new(),
                    line,
                    end_line: line,
                });
            }
            continue;
        }
        if let Some(n) = build(spec, *child, src, f) {
            children.push(n);
        }
    }
    if children.len() == 1
        && (spec.paren_kinds.contains(&kind)
            || spec.single_stmt_block_kinds.contains(&kind)
            || (spec.single_expr_block_kinds.contains(&kind)
                && children[0].kind != kind
                && !is_statement_like(children[0].kind)
                && children[0].text.is_some() == children[0].children.is_empty()))
    {
        let mut only = children.pop().expect("one child");
        only.field = field;
        return Some(only);
    }
    if spec.unordered_kinds.contains(&kind) {
        children.sort_by_cached_key(exact);
    }
    let node = NNode {
        kind,
        field,
        text: None,
        children,
        line,
        end_line,
    };
    Some(match spec.post {
        Some(post) => post(node),
        None => node,
    })
}

type Renames = BTreeMap<Box<str>, Box<str>>;

fn hash_node(h: &mut blake3::Hasher, kind: &str, text: &str, n_children: usize) {
    h.update(kind.as_bytes());
    h.update(&[0]);
    h.update(text.as_bytes());
    h.update(&[0]);
    h.update(&(n_children as u32).to_le_bytes());
}

fn finish(h: blake3::Hasher) -> Fingerprint {
    let mut out = [0u8; 16];
    out.copy_from_slice(&h.finalize().as_bytes()[..16]);
    Fingerprint(out)
}

/// Structural hash of the normalized subtree (positions excluded).
pub fn exact(node: &NNode) -> Fingerprint {
    exact_with(node, &Renames::new())
}

/// Like [`exact`], with leaf texts substituted through `renames` first.
pub fn exact_with(node: &NNode, renames: &Renames) -> Fingerprint {
    fn walk(h: &mut blake3::Hasher, n: &NNode, renames: &Renames) {
        let text = n.text.as_deref().unwrap_or("");
        let text = renames.get(text).map(|t| &**t).unwrap_or(text);
        hash_node(h, n.kind, text, n.children.len());
        for c in &n.children {
            walk(h, c, renames);
        }
    }
    let mut h = blake3::Hasher::new();
    walk(&mut h, node, renames);
    finish(h)
}

/// Names bound inside `node`: its own `name` plus every binding position in the spec.
pub fn bound_names(node: &NNode, spec: &LangSpec) -> BTreeSet<Box<str>> {
    fn collect(n: &NNode, spec: &LangSpec, out: &mut BTreeSet<Box<str>>) {
        if n.field == Some("type") || n.field == Some("function") {
            return;
        }
        if spec.path_kinds.iter().any(|(k, _)| *k == n.kind) {
            return;
        }
        if spec.identifier_kinds.contains(&n.kind)
            && let Some(t) = &n.text
        {
            out.insert(t.clone());
        }
        for c in &n.children {
            collect(c, spec, out);
        }
    }
    fn walk(n: &NNode, spec: &LangSpec, out: &mut BTreeSet<Box<str>>) {
        for c in &n.children {
            let binds = spec
                .binding_fields
                .iter()
                .any(|(k, f)| *k == n.kind && (*f == "*" || Some(*f) == c.field));
            if binds {
                collect(c, spec, out);
            }
            walk(c, spec, out);
        }
    }
    let mut out = BTreeSet::new();
    if let Some(name) = node.child("name").and_then(|n| n.text.clone()) {
        out.insert(name);
    }
    walk(node, spec, &mut out);
    out
}

/// Rename-insensitive hash: locally bound identifiers become positional
/// placeholders, literal values are bucketed, qualified paths collapse to
/// their last segment, and `renames` (new name → old name) is applied to
/// free identifiers.
pub fn shape(node: &NNode, spec: &LangSpec, renames: &Renames) -> Fingerprint {
    shape_in(node, spec, renames, &bound_names(node, spec), true)
}

/// [`shape`] of a sub-node using the enclosing unit's `bound` names. With
/// `positional = false` every bound name becomes the same placeholder, so a
/// feature's identity survives renames and inserted parameters.
pub fn shape_in(
    node: &NNode,
    spec: &LangSpec,
    renames: &Renames,
    bound: &BTreeSet<Box<str>>,
    positional: bool,
) -> Fingerprint {
    shape_impl(node, spec, renames, bound, positional, true)
}

/// Rename-insensitive but literal-sensitive: equal iff the two differ only in
/// the names of locally bound identifiers (and `renames`).
pub fn rename_shape(node: &NNode, spec: &LangSpec, renames: &Renames) -> Fingerprint {
    shape_impl(node, spec, renames, &bound_names(node, spec), true, false)
}

fn shape_impl(
    node: &NNode,
    spec: &LangSpec,
    renames: &Renames,
    bound: &BTreeSet<Box<str>>,
    positional: bool,
    bucket_literals: bool,
) -> Fingerprint {
    struct Ctx<'a> {
        spec: &'a LangSpec,
        renames: &'a Renames,
        bound: &'a BTreeSet<Box<str>>,
        positional: bool,
        bucket_literals: bool,
        /// The unit's own name leaf, bound whatever its kind (`field_identifier` for Go methods).
        own_name: Option<*const NNode>,
        slots: BTreeMap<Box<str>, usize>,
    }
    fn walk(h: &mut blake3::Hasher, n: &NNode, cx: &mut Ctx<'_>) {
        if let Some((_, f)) = cx.spec.path_kinds.iter().find(|(k, _)| *k == n.kind)
            && let Some(last) = n.child(f)
        {
            return walk(h, last, cx);
        }
        let text: String = match &n.text {
            None => String::new(),
            Some(t)
                if cx.spec.string_kinds.contains(&n.kind)
                    || cx.spec.number_kinds.contains(&n.kind)
                    || cx.spec.literal_kinds.contains(&n.kind) =>
            {
                if !cx.bucket_literals {
                    t.to_string()
                } else if cx.spec.string_kinds.contains(&n.kind) {
                    "S".into()
                } else {
                    "N".into()
                }
            }
            Some(t)
                if (cx.spec.identifier_kinds.contains(&n.kind)
                    || cx.own_name == Some(n as *const NNode))
                    && cx.bound.contains(t) =>
            {
                if cx.positional {
                    let next = cx.slots.len();
                    let slot = *cx.slots.entry(t.clone()).or_insert(next);
                    format!("${slot}")
                } else {
                    "$".into()
                }
            }
            Some(t) => cx.renames.get(t).unwrap_or(t).to_string(),
        };
        hash_node(h, n.kind, &text, n.children.len());
        for c in &n.children {
            walk(h, c, cx);
        }
    }
    let mut cx = Ctx {
        spec,
        renames,
        bound,
        positional,
        bucket_literals,
        own_name: node.child("name").map(|n| n as *const NNode),
        slots: BTreeMap::new(),
    };
    let mut h = blake3::Hasher::new();
    walk(&mut h, node, &mut cx);
    finish(h)
}

/// Compact source-like rendering from leaves (`Vec<T>`), for keys and labels.
pub fn render(node: &NNode) -> String {
    fn walk(n: &NNode, out: &mut String) {
        if n.children.is_empty() {
            let t = n.text.as_deref().unwrap_or(n.kind);
            let word = |c: char| c.is_alphanumeric() || c == '_';
            if out.chars().last().is_some_and(word) && t.chars().next().is_some_and(word) {
                out.push(' ');
            }
            out.push_str(t);
        }
        for c in &n.children {
            walk(c, out);
        }
    }
    let mut out = String::new();
    walk(node, &mut out);
    out
}

/// Number of nodes in the subtree.
pub fn node_count(node: &NNode) -> u32 {
    1 + node.children.iter().map(node_count).sum::<u32>()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{Language, ScoringProfile, lang::spec_for};

    fn rust(src: &str) -> NNode {
        match normalize(spec_for(Language::Rust), src, &ScoringProfile::default()) {
            ParseOutcome::Ok(n) => n,
            other => panic!("unexpected {other:?} for {src}"),
        }
    }
    fn ex(src: &str) -> Fingerprint {
        exact(&rust(src))
    }
    /// Shape of the first item, as the engine hashes units, not files.
    fn sh(src: &str) -> Fingerprint {
        shape(
            &rust(src).children[0],
            spec_for(Language::Rust),
            &BTreeMap::new(),
        )
    }

    #[test]
    fn formatting_is_invisible() {
        let pretty = "pub fn add(\n    a: i32,\n    b: i32,\n) -> i32 {\n    let s = Point {\n        x: a,\n        y: b,\n    };\n    s.x + s.y\n}\n";
        let squashed = "pub fn add(a:i32,b:i32)->i32{let s=Point{x:a,y:b};s.x+s.y}";
        let commas =
            "pub fn add(a: i32, b: i32,) -> i32 { let s = Point { x: a, y: b, }; s.x + s.y }";
        assert_eq!(ex(pretty), ex(squashed));
        assert_eq!(ex(pretty), ex(commas));
    }

    #[test]
    fn comments_are_invisible() {
        let plain = "fn a() -> u8 { 1 }";
        let commented =
            "/// Docs.\n// line\nfn a() -> u8 { /* inner */ 1 } // trailing\n/** block doc */";
        assert_eq!(ex(plain), ex(commented));
    }

    #[test]
    fn parens_and_match_arm_blocks_are_invisible() {
        assert_eq!(
            ex("fn a(x: u8) -> u8 { return (x); }"),
            ex("fn a(x: u8) -> u8 { return x; }")
        );
        assert_eq!(
            ex("fn a(v: u8) { match v { 1 => { f() } _ => g(), } }"),
            ex("fn a(v: u8) { match v { 1 => f(), _ => g() } }")
        );
        // Structure still encodes precedence: these must differ.
        assert_ne!(
            ex("fn a() -> u8 { (1 + 2) * 3 }"),
            ex("fn a() -> u8 { 1 + 2 * 3 }")
        );
    }

    #[test]
    fn use_list_order_is_invisible() {
        assert_eq!(ex("use a::{b, c};"), ex("use a::{c, b};"));
        assert_eq!(ex("use a::{b, c};"), ex("use a::{\n    b,\n    c,\n};"));
    }

    #[test]
    fn semantic_change_is_visible() {
        assert_ne!(
            ex("fn f(a: u8, b: u8) -> u8 { a + b }"),
            ex("fn f(a: u8, b: u8) -> u8 { a - b }")
        );
        assert_ne!(ex("fn f() -> u8 { 1 }"), ex("fn f() -> u8 { 2 }"));
        assert_ne!(
            ex("fn f() -> &'static str { \"a\" }"),
            ex("fn f() -> &'static str { \"b\" }")
        );
    }

    #[test]
    fn numbers_are_canonical() {
        assert_eq!(ex("const A: u32 = 1_000;"), ex("const A: u32 = 1000;"));
        assert_eq!(ex("const A: f64 = 1E3;"), ex("const A: f64 = 1e3;"));
    }

    #[test]
    fn local_rename_keeps_shape() {
        let a = "fn f(x: i32) -> i32 { let y = x + 1; y }";
        let b = "fn g(a: i32) -> i32 { let b = a + 1; b }";
        assert_eq!(sh(a), sh(b));
        assert_ne!(ex(a), ex(b));
        // Literal values are bucketed in the shape.
        assert_eq!(sh("fn f() -> u8 { 1 }"), sh("fn f() -> u8 { 7 }"));
    }

    #[test]
    fn rename_shape_keeps_literals() {
        let spec = spec_for(Language::Rust);
        let r = |src: &str| rename_shape(&rust(src).children[0], spec, &BTreeMap::new());
        assert_eq!(
            r("fn f(x: u8) -> u8 { let y = x; y }"),
            r("fn f(a: u8) -> u8 { let b = a; b }")
        );
        assert_ne!(r("fn f() -> u8 { 1 }"), r("fn f() -> u8 { 7 }"));
    }

    #[test]
    fn free_identifier_change_changes_shape() {
        assert_ne!(sh("fn f(x: u8) { foo(x) }"), sh("fn f(x: u8) { bar(x) }"));
    }

    #[test]
    fn qualified_paths_collapse_in_shape() {
        assert_eq!(
            sh("fn f(x: u8) { a::foo(x) }"),
            sh("fn f(x: u8) { b::c::foo(x) }")
        );
    }

    #[test]
    fn rename_map_applies() {
        let spec = spec_for(Language::Rust);
        let renames: BTreeMap<Box<str>, Box<str>> = [("bar".into(), "foo".into())].into();
        let new = rust("fn f(x: u8) { bar(x) }").children.remove(0);
        let old = rust("fn f(x: u8) { foo(x) }").children.remove(0);
        assert_eq!(
            shape(&new, spec, &renames),
            shape(&old, spec, &BTreeMap::new())
        );
        assert_eq!(exact_with(&new, &renames), exact(&old));
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let src = format!(
            "fn f() -> u8 {{ {}1{} }}",
            "(".repeat(5000),
            ")".repeat(5000)
        );
        let out = normalize(spec_for(Language::Rust), &src, &ScoringProfile::default());
        assert!(matches!(out, ParseOutcome::TooDeep), "{out:?}");
    }

    #[test]
    fn syntax_errors_detected() {
        let out = normalize(
            spec_for(Language::Rust),
            "fn f( {",
            &ScoringProfile::default(),
        );
        assert!(matches!(out, ParseOutcome::SyntaxErrors));
    }

    #[test]
    fn oversized_source_is_too_large() {
        let p = ScoringProfile {
            max_file_bytes: 10,
            ..Default::default()
        };
        let out = normalize(spec_for(Language::Rust), "fn a() { let x = 1; }", &p);
        assert!(matches!(out, ParseOutcome::TooLarge));
    }

    #[test]
    fn crlf_and_bom_are_invisible() {
        let lf = "fn a() {\n    let s = \"x\";\n}\n";
        let crlf = "\u{feff}fn a() {\r\n    let s = \"x\";\r\n}\r\n";
        assert_eq!(ex(lf), ex(crlf));
    }

    #[test]
    fn lines_are_recorded() {
        let n = rust("\n\nfn a() {\n}\n");
        assert_eq!(n.children[0].line, 3);
        assert_eq!(n.children[0].end_line, 4);
        assert!(node_count(&n) > 3);
    }
}
