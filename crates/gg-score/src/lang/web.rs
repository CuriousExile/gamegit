//! HTML and CSS grammar tables (weighted ×0.5 as markup).

use std::sync::OnceLock;

use super::{FeatureRules, LangSpec, UnitRules, UnitShape};
use crate::Language;
use crate::features::FeatureKind;
use crate::tree::{NNode, render};
use crate::units::UnitKind;

fn ts_css() -> tree_sitter::Language {
    tree_sitter_css::LANGUAGE.into()
}
fn ts_html() -> tree_sitter::Language {
    tree_sitter_html::LANGUAGE.into()
}

const NO_FEATURES: FeatureRules = FeatureRules {
    outcome_kinds: &[],
    else_if: &[],
    else_fields: &[],
    outcome_calls: &[],
    call_kinds: &[],
    macro_kinds: &[],
    plumbing: &[],
    param_fields: &[],
    field_kinds: &[],
    variant_kinds: &[],
    statement_kinds: &[],
    extra: None,
    block_kinds: &[],
};

pub static CSS: LangSpec = LangSpec {
    language: Language::Css,
    ts: ts_css,
    comment_kinds: &["comment", "js_comment"],
    drop_tokens: &[",", ";", "{", "}", "(", ")"],
    paren_kinds: &[],
    string_kinds: &["string_value"],
    // Values whose text lives partly outside child nodes (`#FFF`, `600px`): kept whole, lower-cased.
    number_kinds: &["integer_value", "float_value", "color_value"],
    literal_kinds: &[],
    unordered_kinds: &[],
    token_tree_kinds: &[],
    single_expr_block_kinds: &[],
    single_stmt_block_kinds: &[],
    text_kinds: &[],
    post: None,
    identifier_kinds: &[],
    binding_fields: &[],
    path_kinds: &[],
    units: UnitRules {
        key_sep: " ",
        classify: css_classify,
        attribute_kinds: &[],
        is_public: css_public,
        is_test: never,
    },
    features: FeatureRules {
        block_kinds: &["block"],
        ..NO_FEATURES
    },
    names: OnceLock::new(),
};

fn css_classify(n: &NNode) -> Option<UnitShape> {
    Some(match n.kind {
        "rule_set" => UnitShape::Unit(
            UnitKind::StyleRule,
            n.children.first().map(render).unwrap_or_default(),
        ),
        "media_statement" | "supports_statement" | "at_rule" | "scope_statement" => {
            let prelude: Vec<String> = n
                .children
                .iter()
                .filter(|c| c.kind != "block")
                .map(render)
                .collect();
            UnitShape::Container {
                header: Some((UnitKind::StyleRule, prelude.join(" "))),
                prefix: prelude.join(" "),
                body: "block",
            }
        }
        "keyframes_statement" => UnitShape::Unit(
            UnitKind::StyleRule,
            render(n)
                .split_whitespace()
                .take(2)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        "import_statement" | "charset_statement" | "namespace_statement" => UnitShape::Imports,
        _ => return None,
    })
}

/// Every selector is surface: it is what markup can now use.
fn css_public(n: &NNode) -> bool {
    matches!(n.kind, "rule_set" | "keyframes_statement")
}

fn never(_: &NNode, _: &[&NNode]) -> bool {
    false
}

pub static HTML: LangSpec = LangSpec {
    language: Language::Html,
    ts: ts_html,
    comment_kinds: &["comment"],
    drop_tokens: &["<", ">", "</", "/>", "=", "<!", "\"", "'"],
    paren_kinds: &[],
    string_kinds: &["quoted_attribute_value"],
    number_kinds: &[],
    literal_kinds: &["attribute_value", "text"],
    unordered_kinds: &[],
    token_tree_kinds: &[],
    single_expr_block_kinds: &[],
    single_stmt_block_kinds: &[],
    text_kinds: &["text"],
    post: Some(html_post),
    identifier_kinds: &[],
    binding_fields: &[],
    path_kinds: &[],
    units: UnitRules {
        key_sep: " > ",
        classify: html_classify,
        attribute_kinds: &[],
        is_public: never_public,
        is_test: never,
    },
    features: FeatureRules {
        statement_kinds: &["element", "script_element", "style_element"],
        extra: Some(html_extra),
        ..NO_FEATURES
    },
    names: OnceLock::new(),
};

/// `id="x"` ≡ `id=x` ≡ `id='x'`.
fn html_post(mut n: NNode) -> NNode {
    if n.kind == "attribute" {
        for c in &mut n.children {
            if c.kind == "quoted_attribute_value" {
                c.kind = "attribute_value";
            }
        }
    }
    n
}

fn tag(n: &NNode) -> Option<&str> {
    n.children
        .iter()
        .find(|c| c.kind == "start_tag" || c.kind == "self_closing_tag")?
        .children
        .iter()
        .find(|c| c.kind == "tag_name")?
        .text
        .as_deref()
}

fn attr<'a>(n: &'a NNode, name: &str) -> Option<&'a str> {
    let start = n
        .children
        .iter()
        .find(|c| c.kind == "start_tag" || c.kind == "self_closing_tag")?;
    start
        .children
        .iter()
        .filter(|a| a.kind == "attribute")
        .find_map(|a| {
            let is = a
                .children
                .iter()
                .any(|c| c.kind == "attribute_name" && c.text.as_deref() == Some(name));
            if is {
                a.children
                    .iter()
                    .find(|c| c.kind == "attribute_value")
                    .and_then(|v| v.text.as_deref())
            } else {
                None
            }
        })
}

fn html_classify(n: &NNode) -> Option<UnitShape> {
    Some(match n.kind {
        // Document structure: descend to the elements that carry content.
        "element" if matches!(tag(n), Some("html" | "body")) => UnitShape::Transparent {
            field: "",
            exports: false,
        },
        "start_tag" | "end_tag" | "doctype" => UnitShape::Imports,
        "element" | "script_element" | "style_element" => {
            let t = tag(n).unwrap_or(n.kind).to_ascii_lowercase();
            let key = match attr(n, "id") {
                Some(id) => format!("{t}[id={id}]"),
                None => t,
            };
            UnitShape::Unit(UnitKind::Element, key)
        }
        _ => return None,
    })
}

fn never_public(_: &NNode) -> bool {
    false
}

const INTERACTIVE: &[&str] = &[
    "form", "input", "button", "select", "textarea", "a", "details", "dialog",
];
const TARGETS: &[&str] = &["href", "src", "action", "formaction"];

/// Interactive elements are outcomes; link/script/form targets are integration.
fn html_extra(n: &NNode) -> Vec<(FeatureKind, String, String)> {
    let mut out = Vec::new();
    if n.kind == "element"
        && let Some(t) = tag(n).map(str::to_ascii_lowercase)
        && INTERACTIVE.contains(&t.as_str())
    {
        out.push((
            FeatureKind::Outcome,
            format!("tag:{t}:{}", render(n)),
            format!("<{t}>"),
        ));
    }
    if n.kind == "attribute" {
        let name = n
            .children
            .iter()
            .find(|c| c.kind == "attribute_name")
            .and_then(|c| c.text.as_deref());
        let value = n
            .children
            .iter()
            .find(|c| c.kind == "attribute_value")
            .and_then(|c| c.text.as_deref());
        if let (Some(name), Some(value)) = (name, value)
            && TARGETS.contains(&name.to_ascii_lowercase().as_str())
        {
            out.push((
                FeatureKind::Integration,
                value.to_string(),
                value.to_string(),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{FileChange, ItemKind, ScoreInput, ScoreReport, ScoringProfile, score};

    fn report(path: &str, old: &str, new: &str) -> ScoreReport {
        score(&ScoreInput {
            changes: vec![FileChange {
                path: path.into(),
                old_path: None,
                old: Some(old.into()),
                new: Some(new.into()),
            }],
            ..Default::default()
        })
    }

    const CSS: &str = ".btn {\n  color: #FFF;\n  margin: 0 auto;\n}\n\n@media (max-width: 600px) {\n  .btn {\n    display: none;\n  }\n}\n";

    #[test]
    fn css_reformat_is_zero() {
        let squashed = "/* buttons */\n.btn{color:#fff;margin:0 auto}\n@media (max-width:600px){.btn{display:none}}";
        let r = report("a.css", CSS, squashed);
        assert_eq!(r.total_milli, 0, "{:#?}", r.items);
        assert!(r.items.is_empty());
    }

    #[test]
    fn css_values_are_visible() {
        let r = report("a.css", CSS, &CSS.replace("#FFF", "#000"));
        assert!(r.total_milli > 0, "a colour change must not be invisible");
        let r = report("a.css", CSS, &CSS.replace("600px", "700px"));
        assert!(r.total_milli > 0);
    }

    #[test]
    fn css_new_rule_scores_half() {
        let new = format!("{CSS}\n.card {{\n  padding: 4px;\n  border: 1px solid red;\n}}\n");
        let r = report("a.css", CSS, &new);
        let item = r
            .items
            .iter()
            .find(|i| i.unit.as_deref() == Some(".card"))
            .expect("rule");
        assert_eq!(item.kind, ItemKind::Added);
        let p = ScoringProfile::default();
        assert_eq!(
            item.points_milli as u64,
            (p.surface + 2 * p.statement) * p.markup_permille / 1000
        );
    }

    #[test]
    fn copied_rule_and_element_are_duplicates() {
        let css = format!("{CSS}\n.btn-alt {{\n  color: #FFF;\n  margin: 0 auto;\n}}\n");
        let r = report("a.css", CSS, &css);
        let item = r
            .items
            .iter()
            .find(|i| i.unit.as_deref() == Some(".btn-alt"))
            .expect("rule");
        assert_eq!(item.kind, ItemKind::Duplicate, "{:#?}", r.items);
        let html = HTML.replace(
            "</body>",
            "  <nav id=\"footer\">\n    <a href=\"/\">Home</a>\n  </nav>\n</body>",
        );
        let r = report("index.html", HTML, &html);
        let item = r
            .items
            .iter()
            .find(|i| i.unit.as_deref() == Some("nav[id=footer]"))
            .expect("nav");
        assert_eq!(item.kind, ItemKind::Duplicate, "{:#?}", r.items);
    }

    const HTML: &str = "<!DOCTYPE html>\n<html>\n<head><title>Shop</title></head>\n<body>\n  <nav id=\"main\">\n    <a href=\"/\">Home</a>\n  </nav>\n  <p>Hello world</p>\n</body>\n</html>\n";

    #[test]
    fn html_reformat_is_zero() {
        let squashed = "<!DOCTYPE html><html><head><title>Shop</title></head><body><!-- nav --><nav id=main><a href='/'>Home</a></nav><p>Hello\n   world</p></body></html>";
        let r = report("index.html", HTML, squashed);
        assert_eq!(r.total_milli, 0, "{:#?}", r.items);
        assert!(r.items.is_empty());
    }

    #[test]
    fn html_form_scores_outcomes() {
        let new = HTML.replace("  <p>Hello world</p>\n", "  <p>Hello world</p>\n  <form action=\"/search\"><input name=\"q\"><button>Go</button></form>\n");
        let r = report("index.html", HTML, &new);
        let item = r
            .items
            .iter()
            .find(|i| i.unit.as_deref() == Some("form"))
            .expect("form unit");
        let outcomes = item
            .reasons
            .iter()
            .filter(|x| x.text.starts_with("new outcome"))
            .count();
        assert_eq!(outcomes, 3, "{:#?}", item.reasons);
        assert!(
            item.reasons.iter().any(|x| x.text == "new call: /search"),
            "{:#?}",
            item.reasons
        );
    }
}
