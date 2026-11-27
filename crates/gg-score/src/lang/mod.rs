//! Per-language tables that drive the generic normalizer, unit extractor and measurer.
//!
//! Every language-specific decision lives here as data, so the algorithms stay
//! shared and a new language is a new table.

mod go;
mod js;
mod rust;
mod web;

use std::sync::OnceLock;

use crate::Language;
use crate::tree::NNode;
use crate::units::UnitKind;

/// `(kind, signature, label)` features a language derives from one node.
pub type ExtraFeatures = fn(&NNode) -> Vec<(crate::features::FeatureKind, String, String)>;

/// How the unit extractor treats one item node.
pub enum UnitShape {
    /// A scored unit with its (possibly qualified) name.
    Unit(UnitKind, String),
    /// Has members under `body`; optional header unit; members keyed `prefix::member`.
    Container {
        header: Option<(UnitKind, String)>,
        prefix: String,
        body: &'static str,
    },
    /// Wrapper (e.g. `export`): descend into `field` (or all children).
    Transparent {
        field: &'static str,
        exports: bool,
    },
    Imports,
}

pub struct UnitRules {
    /// Separator between a container prefix and a member name.
    pub key_sep: &'static str,
    /// `None` = top-level statement.
    pub classify: fn(&NNode) -> Option<UnitShape>,
    /// Sibling nodes that annotate the next item (Rust attributes, decorators).
    pub attribute_kinds: &'static [&'static str],
    pub is_public: fn(&NNode) -> bool,
    /// Item plus its preceding attributes.
    pub is_test: fn(&NNode, &[&NNode]) -> bool,
}

pub struct FeatureRules {
    /// `(kind, condition field or "", label)`.
    pub outcome_kinds: &'static [(&'static str, &'static str, &'static str)],
    /// `(else kind, if kind)`: an else wrapping an if is not its own outcome.
    pub else_if: &'static [(&'static str, &'static str)],
    /// `(if kind, field)`: an else branch stored as a field (Go); not counted when it is an if.
    pub else_fields: &'static [(&'static str, &'static str)],
    /// Callees (after `!` suffix for macros) that are also outcomes.
    pub outcome_calls: &'static [&'static str],
    /// `(kind, callee field)`.
    pub call_kinds: &'static [(&'static str, &'static str)],
    pub macro_kinds: &'static [&'static str],
    /// Ubiquitous conversions and accessors (`clone`, `len`, `int64`): not integration.
    pub plumbing: &'static [&'static str],
    /// `(parent kind or "*", field)`: every child of that field is a parameter.
    pub param_fields: &'static [(&'static str, &'static str)],
    /// `(kind, name field)` for struct/class fields.
    pub field_kinds: &'static [(&'static str, &'static str)],
    /// `(kind, name field)`; field `*` = every child of the node is a member.
    pub variant_kinds: &'static [(&'static str, &'static str)],
    /// Nodes that count as a statement wherever they appear (JSX elements).
    pub statement_kinds: &'static [&'static str],
    /// Language-specific features of a node (HTML interactive tags, link targets).
    pub extra: Option<ExtraFeatures>,
    /// Nodes whose children are statements.
    pub block_kinds: &'static [&'static str],
}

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
    /// Further leaves whose values are bucketed in shapes (HTML attribute values and text).
    pub literal_kinds: &'static [&'static str],
    /// Nodes whose children order is irrelevant (import lists).
    pub unordered_kinds: &'static [&'static str],
    /// Raw token sequences (macro arguments) whose separators are kept.
    pub token_tree_kinds: &'static [&'static str],
    /// Blocks that become their only child when that child is an expression.
    pub single_expr_block_kinds: &'static [&'static str],
    /// Blocks that become their only child whatever it is (`if (a) { b() }` ≡ `if (a) b()`).
    pub single_stmt_block_kinds: &'static [&'static str],
    /// Text leaves whose whitespace is insignificant (collapsed, trimmed; empty = dropped).
    pub text_kinds: &'static [&'static str],
    /// Language-specific canonicalisation applied to every built inner node.
    pub post: Option<fn(NNode) -> NNode>,
    /// Leaves naming variables/functions; alpha-renamed in shapes when bound locally.
    pub identifier_kinds: &'static [&'static str],
    /// `(parent kind, field)` whose identifiers are local bindings; field `*` = all children.
    pub binding_fields: &'static [(&'static str, &'static str)],
    /// `(kind, field)`: qualified paths collapsed to their final segment in shapes.
    pub path_kinds: &'static [(&'static str, &'static str)],
    pub units: UnitRules,
    pub features: FeatureRules,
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
        Language::Go => &go::SPEC,
        Language::JavaScript => &js::JS,
        Language::TypeScript => &js::TS,
        Language::Tsx => &js::TSX,
        Language::Html => &web::HTML,
        Language::Css => &web::CSS,
    }
}
