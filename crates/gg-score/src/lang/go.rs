//! Go grammar tables (tree-sitter-go 0.25).

use std::sync::OnceLock;

use super::{FeatureRules, LangSpec, UnitRules, UnitShape};
use crate::Language;
use crate::tree::{NNode, render};
use crate::units::UnitKind;

fn ts() -> tree_sitter::Language {
    tree_sitter_go::LANGUAGE.into()
}

pub static SPEC: LangSpec = LangSpec {
    language: Language::Go,
    ts,
    comment_kinds: &["comment"],
    drop_tokens: &[",", ";", "(", ")", "{", "}", "\n"],
    paren_kinds: &["parenthesized_expression", "parenthesized_type"],
    string_kinds: &[
        "interpreted_string_literal",
        "raw_string_literal",
        "rune_literal",
    ],
    number_kinds: &["int_literal", "float_literal", "imaginary_literal"],
    literal_kinds: &[],
    unordered_kinds: &["import_spec_list"],
    token_tree_kinds: &[],
    single_expr_block_kinds: &[],
    single_stmt_block_kinds: &[],
    post: None,
    text_kinds: &[],
    identifier_kinds: &["identifier"],
    binding_fields: &[
        ("parameter_declaration", "name"),
        ("variadic_parameter_declaration", "name"),
        ("short_var_declaration", "left"),
        ("var_spec", "name"),
        ("const_spec", "name"),
        ("range_clause", "left"),
        ("receive_statement", "left"),
    ],
    path_kinds: &[("qualified_type", "name")],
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
            ("expression_case", "value", "case"),
            ("type_case", "type", "case"),
            ("communication_case", "communication", "case"),
            ("default_case", "", "default"),
            ("return_statement", "", "early return"),
            ("go_statement", "", "goroutine"),
            ("break_statement", "", "break"),
            ("continue_statement", "", "continue"),
        ],
        else_if: &[],
        else_fields: &[("if_statement", "alternative")],
        outcome_calls: &["panic", "Errorf"],
        call_kinds: &[("call_expression", "function")],
        macro_kinds: &[],
        plumbing: &[
            "len",
            "cap",
            "append",
            "make",
            "new",
            "copy",
            "delete",
            "int",
            "int8",
            "int16",
            "int32",
            "int64",
            "uint",
            "uint8",
            "uint16",
            "uint32",
            "uint64",
            "uintptr",
            "float32",
            "float64",
            "complex64",
            "complex128",
            "string",
            "byte",
            "rune",
            "bool",
        ],
        param_fields: &[
            ("function_declaration", "parameters"),
            ("method_declaration", "parameters"),
            ("func_literal", "parameters"),
        ],
        field_kinds: &[("field_declaration", "name")],
        variant_kinds: &[("method_elem", "name")],
        statement_kinds: &[],
        extra: None,
        block_kinds: &["statement_list"],
    },
    names: OnceLock::new(),
};

fn name(n: &NNode) -> String {
    n.child("name").map(render).unwrap_or_default()
}

/// Receiver type without pointer or type parameters: `(s *Store[T])` → `Store`.
fn receiver(n: &NNode) -> String {
    fn first_type(n: &NNode) -> Option<&str> {
        if n.kind == "type_identifier" {
            return n.text.as_deref();
        }
        n.children.iter().find_map(first_type)
    }
    n.child("receiver")
        .and_then(|r| r.children.iter().find_map(|p| p.child("type")))
        .and_then(first_type)
        .unwrap_or("")
        .to_string()
}

fn classify(n: &NNode) -> Option<UnitShape> {
    Some(match n.kind {
        "function_declaration" => UnitShape::Unit(UnitKind::Function, name(n)),
        "method_declaration" => {
            UnitShape::Unit(UnitKind::Function, format!("{}.{}", receiver(n), name(n)))
        }
        "type_declaration" | "const_declaration" | "var_declaration" => UnitShape::Transparent {
            field: "",
            exports: false,
        },
        "type_spec" | "type_alias" => UnitShape::Unit(UnitKind::Type, name(n)),
        "const_spec" | "var_spec" => UnitShape::Unit(UnitKind::Constant, name(n)),
        "import_declaration" | "package_clause" => UnitShape::Imports,
        _ => return None,
    })
}

/// Exported: the name starts with an upper-case letter.
fn is_public(n: &NNode) -> bool {
    n.child("name")
        .and_then(|c| c.first_text())
        .and_then(|t| t.chars().next())
        .is_some_and(char::is_uppercase)
}

fn is_test(n: &NNode, _attrs: &[&NNode]) -> bool {
    if n.kind != "function_declaration" {
        return false;
    }
    let name = name(n);
    ["Test", "Benchmark", "Fuzz", "Example"].iter().any(|p| {
        name.strip_prefix(p).is_some_and(|rest| {
            rest.is_empty()
                || rest.starts_with('_')
                || rest.chars().next().is_some_and(char::is_uppercase)
        })
    })
}

#[cfg(test)]
mod tests {
    use crate::tree::{ParseOutcome, normalize};
    use crate::units::{UnitKind, extract_units};
    use crate::{
        FileChange, ItemKind, Language, ScoreInput, ScoringProfile, lang::spec_for, score,
    };

    fn total(path: &str, old: &str, new: &str) -> crate::ScoreReport {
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

    const SRC: &str = "package store\n\nimport (\n\t\"errors\"\n\t\"fmt\"\n)\n\ntype Store struct {\n\tItems map[string]int\n\tlock  bool\n}\n\nvar ErrMissing = errors.New(\"missing\")\n\nfunc (s *Store) Get(key string) (int, error) {\n\tv, ok := s.Items[key]\n\tif !ok {\n\t\treturn 0, ErrMissing\n\t}\n\tfmt.Println(v)\n\treturn v, nil\n}\n\nfunc helper(a, b int) int { return a + b }\n";

    #[test]
    fn gofmt_and_comment_changes_are_zero() {
        let messy = "package store\nimport (\"fmt\"; \"errors\")\n// Store doc\ntype Store struct { Items map[string]int; lock bool }\nvar ErrMissing = errors.New(\"missing\") // sentinel\nfunc (s *Store) Get(key string) (int, error) {\n v, ok := s.Items[key]\n if !ok { return 0, ErrMissing }\n /* print */ fmt.Println(v)\n return v, nil\n}\nfunc helper(a, b int) int {\n\treturn a + b\n}\n";
        let r = total("store/store.go", SRC, messy);
        assert_eq!(r.total_milli, 0, "{:#?}", r.items);
        assert!(r.items.is_empty());
    }

    #[test]
    fn extracts_go_units() {
        let spec = spec_for(Language::Go);
        let ParseOutcome::Ok(root) = normalize(spec, SRC, &ScoringProfile::default()) else {
            panic!()
        };
        let units = extract_units(spec, "store/store.go", &root, false);
        let mut keys: Vec<&str> = units.iter().map(|u| u.key.as_str()).collect();
        keys.sort();
        assert_eq!(
            keys,
            vec!["<imports>", "ErrMissing", "Store", "Store.Get", "helper"]
        );
        let get = |k: &str| units.iter().find(|u| u.key == k).unwrap();
        assert!(get("Store.Get").public);
        assert!(get("Store").public);
        assert!(!get("helper").public);
        assert_eq!(get("Store").kind, UnitKind::Type);
        assert_eq!(get("Store.Get").name.as_deref(), Some("Get"));
    }

    #[test]
    fn go_feature_counts_outcomes() {
        let new = SRC.replace("\tfmt.Println(v)\n", "\tif v > 10 {\n\t\treturn 0, fmt.Errorf(\"too many: %d\", v)\n\t} else {\n\t\tfmt.Println(v)\n\t}\n");
        let r = total("store/store.go", SRC, &new);
        let item = r
            .items
            .iter()
            .find(|i| i.unit.as_deref() == Some("Store.Get"))
            .expect("scored");
        assert_eq!(item.kind, ItemKind::BehaviourChange);
        let outcomes = item
            .reasons
            .iter()
            .filter(|x| x.text.starts_with("new outcome"))
            .count();
        assert!(outcomes >= 3, "{:#?}", item.reasons); // if, else, early return (+ Errorf)
    }

    #[test]
    fn copied_method_is_duplicate() {
        let new = SRC.replace(
            "func helper(",
            "func (inv *Store) Fetch(k string) (int, error) {\n\tval, found := inv.Items[k]\n\tif !found {\n\t\treturn 0, ErrMissing\n\t}\n\tfmt.Println(val)\n\treturn val, nil\n}\n\nfunc helper(",
        );
        let r = total("store/store.go", SRC, &new);
        let item = r
            .items
            .iter()
            .find(|i| i.unit.as_deref() == Some("Store.Fetch"))
            .expect("item");
        assert_eq!(item.kind, ItemKind::Duplicate, "{:#?}", r.items);
    }

    #[test]
    fn go_test_functions_are_tests() {
        let spec = spec_for(Language::Go);
        let src = "package store\nfunc TestGet(t *testing.T) { if 1 != 1 { t.Fatal(\"x\") } }\nfunc BenchmarkGet(b *testing.B) {}\nfunc Testable() {}";
        let ParseOutcome::Ok(root) = normalize(spec, src, &ScoringProfile::default()) else {
            panic!()
        };
        let units = extract_units(spec, "store/x.go", &root, false);
        let get = |k: &str| units.iter().find(|u| u.key == k).unwrap();
        assert!(get("TestGet").is_test && get("BenchmarkGet").is_test);
        assert!(!get("Testable").is_test);
    }
}
