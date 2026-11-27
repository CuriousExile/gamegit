//! Rust grammar tables (tree-sitter-rust 0.24).

use std::sync::OnceLock;

use super::{FeatureRules, LangSpec, UnitRules, UnitShape};
use crate::Language;
use crate::tree::{NNode, render};
use crate::units::UnitKind;

fn ts() -> tree_sitter::Language {
    tree_sitter_rust::LANGUAGE.into()
}

pub static SPEC: LangSpec = LangSpec {
    language: Language::Rust,
    ts,
    comment_kinds: &["line_comment", "block_comment"],
    drop_tokens: &[",", ";", "(", ")", "{", "}", "[", "]"],
    paren_kinds: &["parenthesized_expression", "parenthesized_type"],
    string_kinds: &["string_literal", "raw_string_literal", "char_literal"],
    number_kinds: &["integer_literal", "float_literal"],
    literal_kinds: &[],
    unordered_kinds: &["use_list"],
    token_tree_kinds: &["token_tree"],
    single_expr_block_kinds: &["block"],
    single_stmt_block_kinds: &[],
    post: None,
    text_kinds: &[],
    identifier_kinds: &["identifier"],
    binding_fields: &[
        ("parameter", "pattern"),
        ("let_declaration", "pattern"),
        ("let_condition", "pattern"),
        ("for_expression", "pattern"),
        ("match_arm", "pattern"),
        ("closure_parameters", "*"),
    ],
    path_kinds: &[
        ("scoped_identifier", "name"),
        ("scoped_type_identifier", "name"),
    ],
    units: UnitRules {
        key_sep: "::",
        classify,
        attribute_kinds: &["attribute_item"],
        is_public,
        is_test,
    },
    features: FeatureRules {
        outcome_kinds: &[
            ("if_expression", "condition", "if"),
            ("else_clause", "", "else"),
            ("match_arm", "pattern", "match arm"),
            ("try_expression", "", "?"),
            ("return_expression", "", "early return"),
            ("break_expression", "", "break"),
            ("continue_expression", "", "continue"),
        ],
        else_if: &[("else_clause", "if_expression")],
        else_fields: &[],
        outcome_calls: &[
            "panic!",
            "bail!",
            "ensure!",
            "unreachable!",
            "todo!",
            "unimplemented!",
            "Err",
        ],
        call_kinds: &[
            ("call_expression", "function"),
            ("macro_invocation", "macro"),
        ],
        macro_kinds: &["macro_invocation"],
        plumbing: &[
            "clone",
            "to_string",
            "to_owned",
            "into",
            "from",
            "as_ref",
            "as_mut",
            "as_str",
            "as_slice",
            "borrow",
            "borrow_mut",
            "unwrap",
            "expect",
            "unwrap_or",
            "unwrap_or_default",
            "unwrap_or_else",
            "copied",
            "cloned",
            "iter",
            "iter_mut",
            "into_iter",
            "collect",
            "len",
            "is_empty",
            "trim",
            "to_lowercase",
            "to_uppercase",
            "chars",
            "bytes",
            "count",
            "to_vec",
            "Some",
            "Ok",
            "Err",
            "default",
            "cfg!",
            "format!",
            "vec!",
            "matches!",
            "write!",
            "writeln!",
            "assert!",
            "assert_eq!",
            "assert_ne!",
            "debug_assert!",
        ],
        param_fields: &[
            ("function_item", "parameters"),
            ("function_signature_item", "parameters"),
        ],
        field_kinds: &[("field_declaration", "name")],
        variant_kinds: &[("enum_variant", "name")],
        statement_kinds: &[],
        extra: None,
        block_kinds: &["block"],
    },
    names: OnceLock::new(),
};

fn name(n: &NNode) -> String {
    n.child("name").map(render).unwrap_or_default()
}

fn classify(n: &NNode) -> Option<UnitShape> {
    Some(match n.kind {
        "function_item" | "function_signature_item" | "macro_definition" => {
            UnitShape::Unit(UnitKind::Function, name(n))
        }
        "struct_item" | "enum_item" | "union_item" | "type_item" | "associated_type" => {
            UnitShape::Unit(UnitKind::Type, name(n))
        }
        "const_item" | "static_item" => UnitShape::Unit(UnitKind::Constant, name(n)),
        "use_declaration" | "extern_crate_declaration" => UnitShape::Imports,
        "mod_item" if n.child("body").is_none() => UnitShape::Imports,
        "mod_item" => UnitShape::Container {
            header: None,
            prefix: name(n),
            body: "body",
        },
        "trait_item" => UnitShape::Container {
            header: Some((UnitKind::Type, name(n))),
            prefix: name(n),
            body: "body",
        },
        "impl_item" => {
            let ty = n.child("type").map(render).unwrap_or_default();
            match n.child("trait") {
                Some(tr) => {
                    let key = format!("impl {} for {ty}", render(tr));
                    UnitShape::Container {
                        header: Some((UnitKind::Impl, key.clone())),
                        prefix: key,
                        body: "body",
                    }
                }
                None => UnitShape::Container {
                    header: Some((UnitKind::Impl, format!("impl {ty}"))),
                    prefix: ty,
                    body: "body",
                },
            }
        }
        _ => return None,
    })
}

/// Exactly `pub` (not `pub(crate)`), or a trait implementation.
fn is_public(n: &NNode) -> bool {
    if n.kind == "impl_item" {
        return n.child("trait").is_some();
    }
    n.children.iter().any(|c| {
        c.kind == "visibility_modifier" && c.children.len() == 1 && c.children[0].kind == "pub"
    })
}

/// `#[test]`, `#[tokio::test]`, `#[sqlx::test(..)]` or `#[cfg(test)]`.
fn is_test(_n: &NNode, attrs: &[&NNode]) -> bool {
    attrs.iter().any(|a| {
        let Some(attr) = a.children.iter().find(|c| c.kind == "attribute") else {
            return false;
        };
        let Some(path) = attr.children.first() else {
            return false;
        };
        let path = render(path);
        if path == "test" || path.ends_with("::test") {
            return true;
        }
        path == "cfg"
            && attr.child("arguments").is_some_and(|args| {
                args.children
                    .iter()
                    .any(|t| t.text.as_deref() == Some("test"))
            })
    })
}
