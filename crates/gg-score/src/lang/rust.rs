//! Rust grammar tables (tree-sitter-rust 0.24).

use std::sync::OnceLock;

use super::LangSpec;
use crate::Language;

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
    unordered_kinds: &["use_list"],
    single_expr_block_kinds: &["block"],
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
    names: OnceLock::new(),
};
