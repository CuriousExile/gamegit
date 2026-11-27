//! JavaScript, TypeScript and TSX grammar tables.

use std::sync::OnceLock;

use super::{FeatureRules, LangSpec, UnitRules, UnitShape};
use crate::Language;
use crate::tree::{NNode, render};
use crate::units::UnitKind;

const TEST_CALLS: &[&str] = &[
    "describe",
    "it",
    "test",
    "suite",
    "beforeEach",
    "afterEach",
    "beforeAll",
    "afterAll",
];

fn ts_ts() -> tree_sitter::Language {
    tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
}
fn ts_tsx() -> tree_sitter::Language {
    tree_sitter_typescript::LANGUAGE_TSX.into()
}

/// `x => x` ≡ `(x) => x` (TypeScript grammar: `required_parameter` wrappers).
fn post_ts(mut n: NNode) -> NNode {
    // `{ 'a': 1 }` ≡ `{ a: 1 }` when the key is a valid identifier (Prettier quote-props).
    if n.kind == "pair" {
        for c in &mut n.children {
            let ident = c.text.as_deref().is_some_and(|t| {
                let mut ch = t.chars();
                ch.next()
                    .is_some_and(|f| f.is_alphabetic() || f == '_' || f == '$')
                    && ch.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
            });
            if c.field == Some("key") && c.kind == "string" && ident {
                c.kind = "property_identifier";
            }
        }
    }
    if n.kind == "arrow_function"
        && let Some(i) = n.children.iter().position(|c| c.field == Some("parameter"))
    {
        let mut p = n.children.remove(i);
        p.field = Some("pattern");
        let (line, end_line) = (p.line, p.end_line);
        let req = NNode {
            kind: "required_parameter",
            field: None,
            text: None,
            children: vec![p],
            line,
            end_line,
        };
        let list = NNode {
            kind: "formal_parameters",
            field: Some("parameters"),
            text: None,
            children: vec![req],
            line,
            end_line,
        };
        n.children.insert(i, list);
    }
    n
}

macro_rules! js_spec {
    ($name:ident, $lang:expr, $ts:path, $post:path) => {
        pub static $name: LangSpec = LangSpec {
            language: $lang,
            ts: $ts,
            comment_kinds: &["comment", "html_comment"],
            drop_tokens: &[",", ";", "(", ")", "{", "}"],
            paren_kinds: &["parenthesized_expression", "parenthesized_type"],
            string_kinds: &["string"],
            number_kinds: &["number"],
            literal_kinds: &[],
            unordered_kinds: &["named_imports", "export_clause"],
            token_tree_kinds: &[],
            single_expr_block_kinds: &[],
            single_stmt_block_kinds: &["statement_block"],
            post: Some($post),
            text_kinds: &["jsx_text"],
            identifier_kinds: &[
                "identifier",
                "shorthand_property_identifier",
                "shorthand_property_identifier_pattern",
            ],
            binding_fields: &[
                ("required_parameter", "pattern"),
                ("optional_parameter", "pattern"),
                ("formal_parameters", "*"),
                ("variable_declarator", "name"),
                ("catch_clause", "parameter"),
                ("for_in_statement", "left"),
            ],
            path_kinds: &[("nested_type_identifier", "name")],
            units: UnitRules {
                key_sep: ".",
                classify,
                attribute_kinds: &[],
                is_public,
                is_test,
            },
            features: FeatureRules {
                outcome_kinds: &[
                    ("if_statement", "condition", "if"),
                    ("else_clause", "", "else"),
                    ("switch_case", "value", "case"),
                    ("switch_default", "", "default"),
                    ("ternary_expression", "condition", "ternary"),
                    ("return_statement", "", "early return"),
                    ("throw_statement", "", "throw"),
                    ("catch_clause", "", "catch"),
                    ("break_statement", "", "break"),
                    ("continue_statement", "", "continue"),
                ],
                else_if: &[("else_clause", "if_statement")],
                // A ternary's alternative is an else branch (chained ternaries are else-if).
                else_fields: &[("ternary_expression", "alternative")],
                outcome_calls: &["reject"],
                call_kinds: &[
                    ("call_expression", "function"),
                    ("new_expression", "constructor"),
                ],
                macro_kinds: &[],
                plumbing: &[
                    "toString",
                    "String",
                    "Number",
                    "Boolean",
                    "trim",
                    "toLowerCase",
                    "toUpperCase",
                    "valueOf",
                    "Symbol",
                ],
                param_fields: &[("*", "parameters")],
                field_kinds: &[
                    ("public_field_definition", "name"),
                    ("field_definition", "property"),
                    ("property_signature", "name"),
                ],
                variant_kinds: &[("enum_body", "*")],
                statement_kinds: &["jsx_element", "jsx_self_closing_element"],
                extra: None,
                block_kinds: &["statement_block"],
            },
            names: OnceLock::new(),
        };
    };
}

// JavaScript is parsed with the TSX grammar (a superset for practical JS/JSX), so a
// `.js` → `.ts`/`.tsx` rename yields identical trees and scores as a move.
js_spec!(JS, Language::JavaScript, ts_tsx, post_ts);
js_spec!(TS, Language::TypeScript, ts_ts, post_ts);
js_spec!(TSX, Language::Tsx, ts_tsx, post_ts);

fn name(n: &NNode) -> String {
    n.child("name").map(render).unwrap_or_default()
}

/// `describe("store", …)` → `Some("describe store")`.
fn test_call(n: &NNode) -> Option<String> {
    let call = n.children.first().filter(|c| c.kind == "call_expression")?;
    let f = call.child("function")?.text.as_deref()?;
    if !TEST_CALLS.contains(&f) {
        return None;
    }
    let label = call
        .child("arguments")
        .and_then(|a| {
            a.children
                .iter()
                .find(|c| c.kind == "string" || c.kind == "template_string")
        })
        .map(render)
        .unwrap_or_default();
    Some(format!("{f} {label}").trim_end().to_string())
}

fn classify(n: &NNode) -> Option<UnitShape> {
    Some(match n.kind {
        "function_declaration" | "generator_function_declaration" | "function_signature" => {
            UnitShape::Unit(UnitKind::Function, name(n))
        }
        "class_declaration" | "abstract_class_declaration" | "class" => UnitShape::Container {
            header: Some((UnitKind::Type, name(n))),
            prefix: name(n),
            body: "body",
        },
        "method_definition" | "method_signature" | "abstract_method_signature" => {
            UnitShape::Unit(UnitKind::Function, name(n))
        }
        "public_field_definition" => UnitShape::Unit(UnitKind::Constant, name(n)),
        "field_definition" => UnitShape::Unit(
            UnitKind::Constant,
            n.child("property").map(render).unwrap_or_default(),
        ),
        "interface_declaration" | "type_alias_declaration" | "enum_declaration" => {
            UnitShape::Unit(UnitKind::Type, name(n))
        }
        "internal_module" | "module" => UnitShape::Container {
            header: None,
            prefix: name(n),
            body: "body",
        },
        "lexical_declaration" | "variable_declaration" => UnitShape::Transparent {
            field: "",
            exports: false,
        },
        "variable_declarator" => {
            let id = n.child("name").filter(|c| c.kind == "identifier")?;
            let value = n.child("value").map(|v| v.kind).unwrap_or("");
            let kind = match value {
                "arrow_function" | "function_expression" | "function" | "generator_function" => {
                    UnitKind::Function
                }
                _ => UnitKind::Constant,
            };
            UnitShape::Unit(kind, id.text.as_deref().unwrap_or("").to_string())
        }
        "export_statement" => UnitShape::Transparent {
            field: "declaration",
            exports: true,
        },
        "import_statement" | "export_clause" => UnitShape::Imports,
        "expression_statement" => UnitShape::Unit(UnitKind::Function, test_call(n)?),
        _ => return None,
    })
}

/// Class members are public unless `#private` or `private`/`protected`.
fn is_public(n: &NNode) -> bool {
    match n.kind {
        "method_definition"
        | "public_field_definition"
        | "field_definition"
        | "method_signature" => {
            let private_name = n
                .child("name")
                .or(n.child("property"))
                .is_some_and(|c| c.kind == "private_property_identifier");
            let hidden = n.children.iter().any(|c| {
                c.kind == "accessibility_modifier"
                    && c.children
                        .iter()
                        .any(|t| t.kind == "private" || t.kind == "protected")
            });
            !private_name && !hidden
        }
        _ => false,
    }
}

fn is_test(n: &NNode, _attrs: &[&NNode]) -> bool {
    n.kind == "expression_statement" && test_call(n).is_some()
}

#[cfg(test)]
mod tests {
    use crate::tree::{ParseOutcome, normalize};
    use crate::units::{UnitKind, extract_units};
    use crate::{FileChange, Language, ScoreInput, ScoringProfile, lang::spec_for, score};

    fn report(path: &str, old: &str, new: &str) -> crate::ScoreReport {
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

    const UGLY: &str = "import {b,a} from './x'\nconst double = x=>x*2\nexport function load(id, opts={a:1,b:2,}){\n  if(!id){throw new Error('missing')}\n  const url = '/items/'+id\n  return fetch(url).then(r=>r.json())\n}\n";
    const PRETTY: &str = "import { a, b } from \"./x\";\n\n// Doubles.\nconst double = (x) => x * 2;\n\nexport function load(id, opts = { a: 1, b: 2 }) {\n  if (!id) {\n    throw new Error(\"missing\");\n  }\n  const url = \"/items/\" + id;\n  return fetch(url).then((r) => r.json());\n}\n";

    #[test]
    fn prettier_changes_are_zero() {
        for path in ["src/load.js", "src/load.ts", "src/load.tsx"] {
            let r = report(path, UGLY, PRETTY);
            assert_eq!(r.total_milli, 0, "{path}: {:#?}", r.items);
            assert!(r.items.is_empty(), "{path}: {:#?}", r.items);
        }
        let ts_old = "export function f(a:number,b?:string):string{return b??String(a)}";
        let ts_new =
            "export function f(a: number, b?: string): string {\n  return b ?? String(a);\n}\n";
        assert_eq!(report("a.ts", ts_old, ts_new).total_milli, 0);
        let esc_old = "export const s = 'it\\'s';";
        let esc_new = "export const s = \"it's\";";
        assert_eq!(report("a.js", esc_old, esc_new).total_milli, 0);
    }

    const TS: &str = r#"import { Db } from "./db";
export interface Props { name: string; age?: number }
export type Id = string;
export enum Color { Red, Green }
const helper = (x: number) => x * 2;
export function load(id: Id): Promise<Item> {
  if (!id) { throw new Error("missing"); }
  return fetchItem(id);
}
export default class Store extends Base {
  count: number = 0;
  constructor(private db: Db) { super(); }
  async get(key: string) { return this.db.get(key); }
  #secret() { return 1; }
}
describe("store", () => { it("works", () => { expect(1).toBe(1); }); });
"#;

    #[test]
    fn extracts_js_ts_units() {
        let spec = spec_for(Language::TypeScript);
        let ParseOutcome::Ok(root) = normalize(spec, TS, &ScoringProfile::default()) else {
            panic!()
        };
        let units = extract_units(spec, "src/store.ts", &root, false);
        let mut keys: Vec<&str> = units.iter().map(|u| u.key.as_str()).collect();
        keys.sort();
        assert_eq!(
            keys,
            vec![
                "<imports>",
                "Color",
                "Id",
                "Props",
                "Store",
                "Store.#secret",
                "Store.constructor",
                "Store.count",
                "Store.get",
                "describe store",
                "helper",
                "load"
            ],
        );
        let get = |k: &str| units.iter().find(|u| u.key == k).unwrap();
        assert!(get("load").public && get("Store").public && get("Props").public);
        assert!(!get("helper").public);
        assert!(get("Store.get").public && !get("Store.#secret").public);
        assert_eq!(get("helper").kind, UnitKind::Function);
        assert_eq!(get("Props").kind, UnitKind::Type);
        assert!(get("describe store").is_test);
        assert!(!get("load").is_test);
    }

    #[test]
    fn ternary_counts_like_if_else() {
        let t = report("a.js", "", "export function f(a) { return a > 1 ? 1 : 2; }");
        let i = report(
            "a.js",
            "",
            "export function f(a) { if (a > 1) { return 1; } else { return 2; } }",
        );
        let outcomes = |r: &crate::ScoreReport| {
            r.items
                .iter()
                .flat_map(|i| &i.reasons)
                .filter(|x| x.text.starts_with("new outcome") && !x.text.contains("return"))
                .count()
        };
        assert_eq!(
            outcomes(&t),
            outcomes(&i),
            "{:#?} vs {:#?}",
            t.items,
            i.items
        );
    }

    #[test]
    fn tsx_component_parses() {
        let spec = spec_for(Language::Tsx);
        let src = "export const Card = ({ title }: Props) => <div className=\"card\" onClick={() => go(title)}>{title}</div>;\n";
        let ParseOutcome::Ok(root) = normalize(spec, src, &ScoringProfile::default()) else {
            panic!("tsx")
        };
        let units = extract_units(spec, "src/Card.tsx", &root, false);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].key, "Card");
        assert!(units[0].public);
        let r = report("src/Card.tsx", "", src);
        assert!(r.total_milli > 0);
    }
}
