//! Golden corpus: real-world-shaped before/after trees per language.
//!
//! * `case.toml` pins `total` (exact points) or `min`/`max` bounds.
//! * `<lang>/relations.toml` pins orderings (`a < b`) and near-equality (`a ~ b`, within 30 %).
//! * `snapshots.txt` pins every exact total; `UPDATE_SNAPSHOTS=1` rewrites it. A
//!   changed snapshot means scores changed: bump `SCORER_VERSION` if intended.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use gg_score::{FileChange, ScoreInput, ScoreReport, ScoringProfile, known_shapes, score};

fn read_tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn run_case(dir: &Path) -> ScoreReport {
    let before = read_tree(&dir.join("before"));
    let after = read_tree(&dir.join("after"));
    let mut changes = Vec::new();
    let mut unchanged = Vec::new();
    let paths: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for p in paths {
        let (o, n) = (before.get(p), after.get(p));
        if o == n {
            unchanged.push((p.clone(), o.unwrap().clone()));
            continue;
        }
        changes.push(FileChange {
            path: p.clone(),
            old_path: None,
            old: o.cloned(),
            new: n.cloned(),
        });
    }
    let known = known_shapes(&unchanged, &Default::default(), &ScoringProfile::default());
    score(&ScoreInput {
        changes,
        known,
        ..Default::default()
    })
}

fn summary(r: &ScoreReport) -> String {
    let mut s = String::new();
    for i in &r.items {
        s.push_str(&format!(
            "      {:>8.3} {:?} {}{}\n",
            i.points_milli as f64 / 1000.0,
            i.kind,
            i.path,
            i.unit
                .as_ref()
                .map(|u| format!("::{u}"))
                .unwrap_or_default()
        ));
        for x in &i.reasons {
            s.push_str(&format!(
                "               {:>7.3} L{:?} {}\n",
                x.points_milli as f64 / 1000.0,
                x.line,
                x.text
            ));
        }
    }
    s
}

#[test]
fn golden_corpus() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/corpus");
    let mut totals: BTreeMap<String, u64> = BTreeMap::new();
    let mut failures: Vec<String> = Vec::new();
    let mut table = String::new();

    let mut langs: Vec<PathBuf> = fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    langs.sort();
    for lang_dir in &langs {
        let lang = lang_dir.file_name().unwrap().to_string_lossy().to_string();
        let mut local: BTreeMap<String, u64> = BTreeMap::new();
        let mut cases: Vec<PathBuf> = fs::read_dir(lang_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        cases.sort();
        for case_dir in cases {
            let case = case_dir.file_name().unwrap().to_string_lossy().to_string();
            let report = run_case(&case_dir);
            // Determinism: a second run is identical.
            assert_eq!(
                report,
                run_case(&case_dir),
                "{lang}/{case} is not deterministic"
            );
            let pts = report.total_milli as f64 / 1000.0;
            table.push_str(&format!("  {lang}/{case}: {pts:.3}\n{}", summary(&report)));
            let spec: toml::Table = fs::read_to_string(case_dir.join("case.toml"))
                .map(|s| toml::from_str(&s).unwrap())
                .unwrap_or_default();
            let num = |k: &str| {
                spec.get(k)
                    .and_then(|v| v.as_float().or(v.as_integer().map(|i| i as f64)))
            };
            if let Some(t) = num("total")
                && (pts - t).abs() > f64::EPSILON
            {
                failures.push(format!("{lang}/{case}: total {pts} != {t}"));
            }
            if let Some(m) = num("min")
                && pts < m
            {
                failures.push(format!("{lang}/{case}: {pts} < min {m}"));
            }
            if let Some(m) = num("max")
                && pts > m
            {
                failures.push(format!("{lang}/{case}: {pts} > max {m}"));
            }
            local.insert(case.clone(), report.total_milli);
            totals.insert(format!("{lang}/{case}"), report.total_milli);
        }
        if let Ok(s) = fs::read_to_string(lang_dir.join("relations.toml")) {
            let t: toml::Table = toml::from_str(&s).unwrap();
            for rule in t["rules"].as_array().unwrap() {
                let rule = rule.as_str().unwrap();
                let parts: Vec<&str> = rule.split_whitespace().collect();
                let [a, op, b] = parts[..] else {
                    panic!("bad rule {rule}")
                };
                let (Some(&x), Some(&y)) = (local.get(a), local.get(b)) else {
                    failures.push(format!("{lang}: rule {rule:?} names a missing case"));
                    continue;
                };
                let ok = match op {
                    "<" => x < y,
                    "~" => x.abs_diff(y) * 10 <= x.max(y) * 3,
                    _ => panic!("bad op in {rule}"),
                };
                if !ok {
                    failures.push(format!(
                        "{lang}: {rule} violated ({} vs {})",
                        x as f64 / 1000.0,
                        y as f64 / 1000.0
                    ));
                }
            }
        }
    }

    let snap_path = root.join("snapshots.txt");
    let rendered: String = totals.iter().map(|(k, v)| format!("{k} {v}\n")).collect();
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        fs::write(&snap_path, &rendered).unwrap();
    } else {
        let stored = fs::read_to_string(&snap_path).unwrap_or_default();
        if stored != rendered {
            failures.push(format!(
                "snapshots changed — scores differ from tests/corpus/snapshots.txt. If intended, bump SCORER_VERSION and run UPDATE_SNAPSHOTS=1.\n--- stored\n{stored}--- now\n{rendered}"
            ));
        }
    }
    if !failures.is_empty() {
        panic!("{}\n\nCorpus:\n{table}", failures.join("\n"));
    }
}
