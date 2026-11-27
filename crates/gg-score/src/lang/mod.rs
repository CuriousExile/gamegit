//! Per-language tables that drive the generic normalizer, unit extractor and measurer.
//!
//! Every language-specific decision lives here as data, so the algorithms stay
//! shared and a new language is a new table.

mod rust;

use std::sync::OnceLock;

use crate::Language;

/// Grammar symbol and field names with `'static` lifetime (leaked once per language).
pub struct Names {
    kinds: Vec<&'static str>,
    fields: Vec<Option<&'static str>>,
}

impl Names {
    fn load(lang: &tree_sitter::Language) -> Names {
        let kinds = (0..lang.node_kind_count() as u16)
            .map(|id| -> &'static str {
                Box::leak(
                    lang.node_kind_for_id(id)
                        .unwrap_or("")
                        .to_owned()
                        .into_boxed_str(),
                )
            })
            .collect();
        let fields = (0..=lang.field_count() as u16)
            .map(|id| {
                lang.field_name_for_id(id)
                    .map(|f| -> &'static str { Box::leak(f.to_owned().into_boxed_str()) })
            })
            .collect();
        Names { kinds, fields }
    }

    pub fn kind(&self, id: u16) -> &'static str {
        self.kinds.get(id as usize).copied().unwrap_or("")
    }

    pub fn field(&self, name: Option<&str>) -> Option<&'static str> {
        let name = name?;
        self.fields.iter().flatten().copied().find(|f| *f == name)
    }
}

pub struct LangSpec {
    pub language: Language,
    pub ts: fn() -> tree_sitter::Language,
    /// Nodes dropped with their subtree (comments).
    pub comment_kinds: &'static [&'static str],
    /// Anonymous tokens that carry no meaning once the tree exists (punctuation).
    pub drop_tokens: &'static [&'static str],
    /// Grouping nodes replaced by their only child; the tree already encodes precedence.
    pub paren_kinds: &'static [&'static str],
    /// String literals: become a leaf whose text is the literal's content.
    pub string_kinds: &'static [&'static str],
    pub number_kinds: &'static [&'static str],
    /// Nodes whose children order is irrelevant (import lists).
    pub unordered_kinds: &'static [&'static str],
    /// Blocks that become their only child when that child is an expression.
    pub single_expr_block_kinds: &'static [&'static str],
    /// Leaves naming variables/functions; alpha-renamed in shapes when bound locally.
    pub identifier_kinds: &'static [&'static str],
    /// `(parent kind, field)` whose identifiers are local bindings; field `*` = all children.
    pub binding_fields: &'static [(&'static str, &'static str)],
    /// `(kind, field)`: qualified paths collapsed to their final segment in shapes.
    pub path_kinds: &'static [(&'static str, &'static str)],
    pub names: OnceLock<Names>,
}

impl LangSpec {
    pub fn names(&self) -> &Names {
        self.names.get_or_init(|| Names::load(&(self.ts)()))
    }
}

/// The table for a language.
pub fn spec_for(lang: Language) -> &'static LangSpec {
    match lang {
        Language::Rust => &rust::SPEC,
        other => unimplemented!("no frontend for {other:?} yet"),
    }
}
