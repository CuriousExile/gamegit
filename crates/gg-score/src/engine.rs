//! Classification, valuation and report assembly.

use std::collections::{BTreeMap, BTreeSet};

use crate::classify::{FileClass, classify};
use crate::fallback::fallback_score;
use crate::features::{Feature, FeatureKind, added, measure};
use crate::lang::{LangSpec, spec_for};
use crate::matching::{Pairing, Renames, match_units};
use crate::tree::{
    NNode, ParseOutcome, exact, exact_with, node_count, normalize, rename_shape, shape,
};
use crate::units::{Unit, UnitKind, extract_units};
use crate::{
    Fingerprint, ItemKind, LineItem, Reason, RepoRules, SCORER_VERSION, ScoreInput, ScoreReport,
    ScoringProfile, UnitTransition, curve,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairingKind {
    Same,
    Moved,
    Similar,
    Added,
    Removed,
}

/// Everything an assessor may look at for one unit.
pub struct UnitChange<'a> {
    pub old: Option<&'a Unit>,
    pub new: Option<&'a Unit>,
    pub pairing: PairingKind,
    pub old_features: Vec<Feature>,
    pub new_features: Vec<Feature>,
    /// Added features left after cancelling against logic removed elsewhere
    /// in the same change (so moved logic is not credited as new).
    pub net_added: Vec<Feature>,
    /// Statements whose exact form is new (refactor size).
    pub new_statements: u64,
    pub duplicate: bool,
}

pub struct Assessment {
    pub kind: ItemKind,
    pub raw_milli: u64,
    pub reasons: Vec<Reason>,
}

/// The replaceable judgement stage (e.g. an AI assessor in the future).
pub trait Assessor: Send + Sync {
    fn assess(&self, change: &UnitChange<'_>, profile: &ScoringProfile) -> Assessment;
}

pub struct DeterministicAssessor;

fn weight(kind: FeatureKind, p: &ScoringProfile) -> u64 {
    match kind {
        FeatureKind::Outcome => p.outcome,
        FeatureKind::Surface => p.surface,
        FeatureKind::Integration => p.integration,
        FeatureKind::Data => p.data,
        FeatureKind::Statement => p.statement,
    }
}

fn describe(f: &Feature) -> String {
    match f.kind {
        FeatureKind::Outcome => format!("new outcome: {}", f.label),
        FeatureKind::Surface => format!("new {}", f.label),
        FeatureKind::Integration => format!("new call: {}", f.label),
        FeatureKind::Data => format!("new data: {}", f.label),
        FeatureKind::Statement => "statement".into(),
    }
}

impl DeterministicAssessor {
    fn multiplier(unit: &Unit, p: &ScoringProfile) -> impl Fn(u64) -> u64 + use<> {
        let test = if unit.is_test { p.test_permille } else { 1000 };
        let markup = if unit.language.is_markup() {
            p.markup_permille
        } else {
            1000
        };
        move |x| x * test / 1000 * markup / 1000
    }

    fn feature_reasons(
        features: &[Feature],
        p: &ScoringProfile,
        m: &dyn Fn(u64) -> u64,
    ) -> Vec<Reason> {
        let mut reasons = Vec::new();
        let mut stmts = 0u64;
        let mut first_stmt = None;
        for f in features {
            if f.kind == FeatureKind::Statement {
                stmts += 1;
                first_stmt.get_or_insert(f.line);
                continue;
            }
            reasons.push(Reason {
                line: Some(f.line),
                text: describe(f),
                points_milli: m(weight(f.kind, p)) as i64,
            });
        }
        if stmts > 0 {
            let raw = (stmts * p.statement).min(p.statement_cap_per_unit);
            reasons.push(Reason {
                line: first_stmt,
                text: format!("+{stmts} statements"),
                points_milli: m(raw) as i64,
            });
        }
        reasons
    }
}

impl Assessor for DeterministicAssessor {
    fn assess(&self, c: &UnitChange<'_>, p: &ScoringProfile) -> Assessment {
        let unit = c.new.or(c.old).expect("a side");
        let m = Self::multiplier(unit, p);
        let one = |kind, text: String, line, raw: u64| {
            let reasons = vec![Reason {
                line,
                text,
                points_milli: raw as i64,
            }];
            Assessment {
                kind,
                raw_milli: raw,
                reasons,
            }
        };
        match c.pairing {
            PairingKind::Removed => {
                let credit = if unit.is_test { 0 } else { p.removal_per_unit };
                one(ItemKind::Removed, "removed".into(), Some(unit.line), credit)
            }
            PairingKind::Moved => {
                let old = c.old.expect("old");
                let text = if old.path != unit.path {
                    format!("moved from {}", old.path)
                } else {
                    format!("renamed from {}", old.key)
                };
                one(ItemKind::Moved, text, Some(unit.line), 0)
            }
            _ if c.duplicate => {
                let all = Self::feature_reasons(&c.new_features, p, &|x| x);
                let raw: u64 = all.iter().map(|r| r.points_milli as u64).sum();
                let pts = m(raw * p.duplicate_permille / 1000);
                one(
                    ItemKind::Duplicate,
                    "copy of existing code".into(),
                    Some(unit.line),
                    pts,
                )
            }
            pairing => {
                let behaviour = c.net_added.iter().any(|f| f.kind != FeatureKind::Statement);
                if behaviour {
                    let reasons = Self::feature_reasons(&c.net_added, p, &m);
                    let raw = reasons.iter().map(|r| r.points_milli as u64).sum();
                    let kind = if pairing == PairingKind::Added {
                        ItemKind::Added
                    } else {
                        ItemKind::BehaviourChange
                    };
                    Assessment {
                        kind,
                        raw_milli: raw,
                        reasons,
                    }
                } else {
                    let n = c.new_statements.max(1);
                    let raw = m((n * p.statement).min(p.statement_cap_per_unit)
                        * p.refactor_permille
                        / 1000);
                    one(
                        ItemKind::Refactor,
                        format!("refactor: {n} statements changed"),
                        Some(unit.line),
                        raw,
                    )
                }
            }
        }
    }
}

pub struct Scorer {
    profile: ScoringProfile,
    assessor: Box<dyn Assessor>,
}

/// Scores with the default profile and the deterministic assessor.
pub fn score(input: &ScoreInput) -> ScoreReport {
    Scorer::new(ScoringProfile::default()).score(input)
}

/// Shapes of all units in `files`, for [`ScoreInput::known`].
pub fn known_shapes(
    files: &[(String, Vec<u8>)],
    rules: &RepoRules,
    profile: &ScoringProfile,
) -> BTreeSet<Fingerprint> {
    let mut out = BTreeSet::new();
    for (path, content) in files {
        if let Some((units, _)) = parse_units(path, content, rules, profile).ok().flatten() {
            for u in units.iter().filter(|u| u.kind != UnitKind::Imports) {
                out.insert(copy_shape(u, &Renames::new()));
            }
        }
    }
    out
}

/// Shape used for copy detection. A style rule is compared without its
/// selector: the same declarations under a new class are a copy.
fn copy_shape(u: &Unit, renames: &Renames) -> Fingerprint {
    let spec = spec_for(u.language);
    if u.kind == UnitKind::StyleRule && u.node.children.len() > 1 {
        let mut body = u.node.clone();
        body.children.remove(0);
        return shape(&body, spec, renames);
    }
    shape(&u.node, spec, renames)
}

/// `Ok(None)` = not analysable code (Zero/Fallback); `Err(reason)` = analysis refused.
#[allow(clippy::type_complexity)]
fn parse_units(
    path: &str,
    content: &[u8],
    rules: &RepoRules,
    profile: &ScoringProfile,
) -> Result<Option<(Vec<Unit>, FileClass)>, &'static str> {
    let class = classify(path, content, rules);
    let (lang, is_test) = match class {
        FileClass::Code(l) => (l, false),
        FileClass::Test(l) => (l, true),
        _ => return Ok(None),
    };
    let spec = spec_for(lang);
    let text = std::str::from_utf8(content).map_err(|_| "binary")?;
    match normalize(spec, text, profile) {
        ParseOutcome::Ok(root) => Ok(Some((extract_units(spec, path, &root, is_test), class))),
        ParseOutcome::SyntaxErrors => Err("syntax errors"),
        ParseOutcome::TooDeep | ParseOutcome::TooLarge => Err("too large/deep to analyse"),
    }
}

/// Exact hashes of statements in a unit.
fn statement_exacts(n: &NNode, spec: &LangSpec, renames: &Renames, out: &mut Vec<Fingerprint>) {
    let is_block = spec.features.block_kinds.contains(&n.kind);
    for c in &n.children {
        if is_block {
            out.push(exact_with(c, renames));
        }
        statement_exacts(c, spec, renames, out);
    }
}

fn multiset_new(old: &[Fingerprint], new: &[Fingerprint]) -> u64 {
    let mut have: BTreeMap<&Fingerprint, u32> = BTreeMap::new();
    for f in old {
        *have.entry(f).or_default() += 1;
    }
    let mut n = 0;
    for f in new {
        match have.get_mut(f) {
            Some(c) if *c > 0 => *c -= 1,
            _ => n += 1,
        }
    }
    n
}

fn ignored(path: &str, reason: &str) -> LineItem {
    LineItem {
        path: path.into(),
        unit: None,
        kind: ItemKind::Ignored,
        points_milli: 0,
        reasons: vec![Reason {
            line: None,
            text: reason.into(),
            points_milli: 0,
        }],
    }
}

/// Within one changed unit, features of a kind it gained cancel one-for-one
/// against features of that kind it lost (calls that replace a loop count
/// too). Functionality grows with the number of distinct outcomes, calls and
/// data, not with which ones were swapped.
fn substitute(added_f: &mut Vec<Feature>, removed_f: &mut Vec<Feature>) {
    let cancel = |added_f: &mut Vec<Feature>,
                  removed_f: &mut Vec<Feature>,
                  a: FeatureKind,
                  r: FeatureKind| {
        loop {
            let ai = added_f.iter().rposition(|f| f.kind == a);
            let ri = removed_f.iter().rposition(|f| f.kind == r);
            match (ai, ri) {
                (Some(ai), Some(ri)) => {
                    added_f.remove(ai);
                    removed_f.remove(ri);
                }
                _ => break,
            }
        }
    };
    for k in [
        FeatureKind::Outcome,
        FeatureKind::Integration,
        FeatureKind::Data,
        FeatureKind::Statement,
    ] {
        cancel(added_f, removed_f, k, k);
    }
    cancel(
        added_f,
        removed_f,
        FeatureKind::Integration,
        FeatureKind::Outcome,
    );
}

/// Line-heuristic item for a file without structural analysis.
fn fallback_item(
    c: &crate::FileChange,
    rules: &RepoRules,
    p: &ScoringProfile,
    syntax_errors: bool,
) -> LineItem {
    fn text(b: &Option<Vec<u8>>) -> Option<&str> {
        b.as_deref().and_then(|b| std::str::from_utf8(b).ok())
    }
    let (raw, mut reasons) = fallback_score(text(&c.old), text(&c.new), p);
    let content = c.new.as_deref().or(c.old.as_deref()).unwrap_or_default();
    let (test, markup) = match classify(&c.path, content, rules) {
        FileClass::Test(l) => (true, l.is_markup()),
        FileClass::Code(l) => (false, l.is_markup()),
        _ => (false, false),
    };
    let scale = |x: u64| {
        let x = if test { x * p.test_permille / 1000 } else { x };
        if markup {
            x * p.markup_permille / 1000
        } else {
            x
        }
    };
    let raw = scale(raw);
    for r in &mut reasons {
        r.points_milli = raw as i64;
        if syntax_errors {
            r.text = format!("syntax errors, line heuristic: {}", r.text);
        }
    }
    if reasons.is_empty() {
        let why = if syntax_errors {
            "syntax errors, line heuristic: no new code lines"
        } else {
            "no new code lines"
        };
        reasons.push(Reason {
            line: None,
            text: why.into(),
            points_milli: 0,
        });
    }
    LineItem {
        path: c.path.clone(),
        unit: None,
        kind: ItemKind::Fallback,
        points_milli: raw as i64,
        reasons,
    }
}

fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

impl Scorer {
    pub fn new(profile: ScoringProfile) -> Scorer {
        Scorer {
            profile,
            assessor: Box::new(DeterministicAssessor),
        }
    }

    pub fn with_assessor(profile: ScoringProfile, assessor: Box<dyn Assessor>) -> Scorer {
        Scorer { profile, assessor }
    }

    pub fn profile(&self) -> &ScoringProfile {
        &self.profile
    }

    pub fn score(&self, input: &ScoreInput) -> ScoreReport {
        let p = &self.profile;
        let mut changes = input.changes.clone();
        changes.sort_by(|a, b| (&a.path, &a.old_path).cmp(&(&b.path, &b.old_path)));

        let mut file_items: Vec<LineItem> = Vec::new();
        let mut fallback_items: Vec<LineItem> = Vec::new();
        let mut old_units: Vec<Unit> = Vec::new();
        let mut new_units: Vec<Unit> = Vec::new();
        let mut path_map: BTreeMap<String, String> = BTreeMap::new();

        for c in &changes {
            let old_path = c.old_path.clone().unwrap_or_else(|| c.path.clone());
            if c.old == c.new && old_path == c.path {
                continue;
            }
            if old_path != c.path {
                path_map.insert(old_path.clone(), c.path.clone());
            }
            let old = c
                .old
                .as_deref()
                .map(|b| parse_units(&old_path, b, &input.rules, p));
            let new = c
                .new
                .as_deref()
                .map(|b| parse_units(&c.path, b, &input.rules, p));
            let refused = [&old, &new]
                .into_iter()
                .flatten()
                .find_map(|r| r.as_ref().err().copied());
            if let Some(reason) = refused {
                if reason == "syntax errors" {
                    fallback_items.push(fallback_item(c, &input.rules, p, true));
                } else {
                    file_items.push(ignored(&c.path, reason));
                }
                continue;
            }
            let old = old.map(|r| r.expect("checked"));
            let new = new.map(|r| r.expect("checked"));
            let any_code = matches!(old, Some(Some(_))) || matches!(new, Some(Some(_)));
            if !any_code {
                let content = c.new.as_deref().or(c.old.as_deref()).unwrap_or_default();
                let path = if c.new.is_some() { &c.path } else { &old_path };
                match classify(path, content, &input.rules) {
                    FileClass::Zero(r) => file_items.push(ignored(&c.path, r)),
                    _ => fallback_items.push(fallback_item(c, &input.rules, p, false)),
                }
                continue;
            }
            if let Some(Some((units, _))) = old {
                old_units.extend(units);
            }
            if let Some(Some((units, _))) = new {
                new_units.extend(units);
            }
        }

        let spec_of = |u: &Unit| spec_for(u.language);
        let (pairings, renames) = match_units(&old_units, &new_units, spec_of, p, &path_map);
        let no_renames = Renames::new();

        // Names defined per file: calls to them are internal, not integration.
        let mut local: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for u in old_units.iter().chain(&new_units) {
            if let Some(n) = &u.name {
                local.entry(u.path.as_str()).or_default().insert(n.as_str());
            }
        }
        let feats = |u: &Unit, r: &Renames| -> Vec<Feature> {
            let names = local.get(u.path.as_str());
            measure(spec_of(u), u, r)
                .into_iter()
                .filter(|f| {
                    f.kind != FeatureKind::Integration
                        || !names.is_some_and(|n| n.contains(f.sig.trim_end_matches('!')))
                })
                .collect()
        };

        // Callees the old version of each file already used: calling them again
        // is not a new integration edge.
        let mut old_callees: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for u in old_units.iter().filter(|u| u.kind != UnitKind::Imports) {
            let path = path_map
                .get(&u.path)
                .cloned()
                .unwrap_or_else(|| u.path.clone());
            let set = old_callees.entry(path).or_default();
            for f in feats(u, &no_renames) {
                if f.kind == FeatureKind::Integration {
                    set.insert(f.sig);
                }
            }
        }

        // Logic removed anywhere in this change; later additions cancel against it.
        let mut pool: BTreeMap<(FeatureKind, String), u32> = BTreeMap::new();
        struct Pending<'a> {
            old: Option<&'a Unit>,
            new: Option<&'a Unit>,
            pairing: PairingKind,
            old_f: Vec<Feature>,
            new_f: Vec<Feature>,
            added_f: Vec<Feature>,
        }
        let mut pending: Vec<Pending<'_>> = Vec::new();
        for pr in &pairings {
            let (o, n, kind) = match *pr {
                Pairing::Same(i, j) => {
                    (Some(&old_units[i]), Some(&new_units[j]), PairingKind::Same)
                }
                Pairing::Moved(i, j) => {
                    (Some(&old_units[i]), Some(&new_units[j]), PairingKind::Moved)
                }
                Pairing::Similar(i, j) => (
                    Some(&old_units[i]),
                    Some(&new_units[j]),
                    PairingKind::Similar,
                ),
                Pairing::Added(j) => (None, Some(&new_units[j]), PairingKind::Added),
                Pairing::Removed(i) => (Some(&old_units[i]), None, PairingKind::Removed),
            };
            let unit = n.or(o).expect("side");
            if unit.kind == UnitKind::Imports {
                continue;
            }
            // Equal shape but different literal values: moved *and* changed.
            let kind = match (o, n) {
                (Some(o), Some(n))
                    if kind == PairingKind::Moved
                        && rename_shape(&n.node, spec_of(n), &renames)
                            != rename_shape(&o.node, spec_of(o), &no_renames) =>
                {
                    PairingKind::Similar
                }
                _ => kind,
            };
            if let (Some(o), Some(n)) = (o, n) {
                let spec = spec_of(n);
                if kind != PairingKind::Moved
                    && (exact_with(&n.node, &renames) == exact(&o.node)
                        || rename_shape(&n.node, spec, &renames)
                            == rename_shape(&o.node, spec_of(o), &no_renames))
                {
                    continue;
                }
            }
            let old_f = o.map(|u| feats(u, &no_renames)).unwrap_or_default();
            let new_f = n.map(|u| feats(u, &renames)).unwrap_or_default();
            let mut added_f = added(&old_f, &new_f);
            if let Some(known) = n.and_then(|u| old_callees.get(&u.path)) {
                added_f.retain(|f| f.kind != FeatureKind::Integration || !known.contains(&f.sig));
            }
            if kind != PairingKind::Moved {
                let mut removed_f = added(&new_f, &old_f);
                if o.is_some() && n.is_some() {
                    substitute(&mut added_f, &mut removed_f);
                }
                for f in removed_f {
                    *pool.entry((f.kind, f.sig)).or_default() += 1;
                }
            }
            pending.push(Pending {
                old: o,
                new: n,
                pairing: kind,
                old_f,
                new_f,
                added_f,
            });
        }
        pending.sort_by(|a, b| {
            let ka = a.new.or(a.old).map(|u| (&u.path, &u.key));
            let kb = b.new.or(b.old).map(|u| (&u.path, &u.key));
            ka.cmp(&kb)
        });

        let base_shapes: BTreeSet<Fingerprint> = old_units
            .iter()
            .filter(|u| u.kind != UnitKind::Imports)
            .map(|u| copy_shape(u, &no_renames))
            .collect();
        let mut added_shapes: BTreeSet<Fingerprint> = BTreeSet::new();

        let mut unit_items: Vec<LineItem> = std::mem::take(&mut fallback_items);
        let mut transitions = Vec::new();
        let mut removal_left = p.removal_cap;
        let mut new_edges: BTreeSet<(String, String)> = BTreeSet::new();
        for pd in pending {
            let mut duplicate = false;
            if pd.pairing == PairingKind::Added {
                let n = pd.new.expect("new");
                let s = copy_shape(n, &renames);
                duplicate = node_count(&n.node) >= p.duplicate_min_nodes
                    && (input.known.contains(&s)
                        || base_shapes.contains(&s)
                        || added_shapes.contains(&s));
                added_shapes.insert(s);
            }
            let mut net_added = Vec::new();
            if !duplicate && pd.pairing != PairingKind::Moved {
                let path = pd.new.map(|u| u.path.clone()).unwrap_or_default();
                for f in &pd.added_f {
                    if f.kind == FeatureKind::Integration
                        && !new_edges.insert((path.clone(), f.sig.clone()))
                    {
                        continue;
                    }
                    match pool.get_mut(&(f.kind, f.sig.clone())) {
                        Some(c) if *c > 0 => *c -= 1,
                        _ => net_added.push(f.clone()),
                    }
                }
            }
            let new_statements = match (pd.old, pd.new) {
                (o, Some(n)) => {
                    let mut a = Vec::new();
                    let mut b = Vec::new();
                    if let Some(o) = o {
                        statement_exacts(&o.node, spec_of(o), &no_renames, &mut a);
                    }
                    statement_exacts(&n.node, spec_of(n), &renames, &mut b);
                    multiset_new(&a, &b)
                }
                _ => 0,
            };
            let change = UnitChange {
                old: pd.old,
                new: pd.new,
                pairing: pd.pairing,
                old_features: pd.old_f,
                new_features: pd.new_f,
                net_added,
                new_statements,
                duplicate,
            };
            let mut a = self.assessor.assess(&change, p);
            if a.kind == ItemKind::Removed {
                let credit = a.raw_milli.min(removal_left);
                removal_left -= credit;
                if credit != a.raw_milli {
                    a.raw_milli = credit;
                    for r in &mut a.reasons {
                        r.points_milli = credit as i64;
                        r.text = if credit == 0 {
                            "removed (removal credit cap reached)".into()
                        } else {
                            r.text.clone()
                        };
                    }
                }
            }
            let unit = pd.new.or(pd.old).expect("side");
            transitions.push(UnitTransition {
                path: unit.path.clone(),
                unit: unit.key.clone(),
                before: pd.old.map(|u| exact(&u.node)),
                after: pd.new.map(|u| exact(&u.node)),
            });
            unit_items.push(LineItem {
                path: unit.path.clone(),
                unit: Some(unit.key.clone()),
                kind: a.kind,
                points_milli: a.raw_milli as i64,
                reasons: a.reasons,
            });
        }

        // Diminishing returns per file, continuing from the author's history.
        let mut groups: BTreeMap<String, u64> = BTreeMap::new();
        for i in &unit_items {
            *groups.entry(i.path.clone()).or_default() += i.points_milli as u64;
        }
        groups.retain(|_, v| *v > 0);
        let mut curve_items = Vec::new();
        let mut post_total: u64 = 0;
        for (g, raw) in &groups {
            let prior = input.history.get(g).copied().unwrap_or(0);
            let post = curve(p, prior.saturating_add(*raw)) - curve(p, prior);
            post_total += post;
            let diff = post as i64 - *raw as i64;
            if diff != 0 {
                let text = if prior > 0 {
                    "diminishing returns (including recent work on this file)"
                } else {
                    "diminishing returns"
                };
                curve_items.push(LineItem {
                    path: g.clone(),
                    unit: None,
                    kind: ItemKind::Curve,
                    points_milli: diff,
                    reasons: vec![Reason {
                        line: None,
                        text: text.into(),
                        points_milli: diff,
                    }],
                });
            }
        }

        // Reach across modules with new behaviour.
        let modules: BTreeSet<&str> = unit_items
            .iter()
            .filter(|i| {
                matches!(i.kind, ItemKind::Added | ItemKind::BehaviourChange) && i.points_milli > 0
            })
            .map(|i| parent_dir(&i.path))
            .collect();
        let mut reach_items = Vec::new();
        if modules.len() > 1 {
            let mult = (1000 + p.reach_step_permille * (modules.len() as u64 - 1))
                .min(p.reach_cap_permille);
            let extra = post_total * (mult - 1000) / 1000;
            if extra > 0 {
                let text = format!("reach: behaviour changed in {} modules", modules.len());
                reach_items.push(LineItem {
                    path: String::new(),
                    unit: None,
                    kind: ItemKind::Reach,
                    points_milli: extra as i64,
                    reasons: vec![Reason {
                        line: None,
                        text,
                        points_milli: extra as i64,
                    }],
                });
            }
        }

        unit_items.sort_by(|a, b| (&a.path, &a.unit, a.kind).cmp(&(&b.path, &b.unit, b.kind)));
        transitions.sort_by(|a, b| (&a.path, &a.unit).cmp(&(&b.path, &b.unit)));
        file_items.sort_by(|a, b| a.path.cmp(&b.path));
        let mut items = file_items;
        items.extend(unit_items);
        items.extend(curve_items);
        items.extend(reach_items);
        let total: i64 = items.iter().map(|i| i.points_milli).sum();
        ScoreReport {
            scorer_version: SCORER_VERSION,
            total_milli: total.max(0) as u64,
            items,
            groups,
            transitions,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::{FileChange, ScoreInput};

    fn change(path: &str, old: Option<&str>, new: Option<&str>) -> FileChange {
        FileChange {
            path: path.into(),
            old_path: None,
            old: old.map(|s| s.as_bytes().to_vec()),
            new: new.map(|s| s.as_bytes().to_vec()),
        }
    }
    fn run(changes: Vec<FileChange>) -> ScoreReport {
        score(&ScoreInput {
            changes,
            ..Default::default()
        })
    }
    fn scored(r: &ScoreReport) -> Vec<&LineItem> {
        r.items
            .iter()
            .filter(|i| i.points_milli > 0 && !matches!(i.kind, ItemKind::Curve | ItemKind::Reach))
            .collect()
    }

    const BASE: &str = r#"use std::collections::HashMap;

pub struct Store {
    items: HashMap<String, u32>,
}

impl Store {
    pub fn get(&self, key: &str) -> Option<u32> {
        self.items.get(key).copied()
    }

    pub fn put(&mut self, key: &str, value: u32) {
        self.items.insert(key.to_string(), value);
    }
}
"#;

    const FEATURE: &str = r#"use std::collections::HashMap;

pub struct Store {
    items: HashMap<String, u32>,
}

impl Store {
    pub fn get(&self, key: &str) -> Option<u32> {
        self.items.get(key).copied()
    }

    pub fn put(&mut self, key: &str, value: u32) {
        self.items.insert(key.to_string(), value);
    }

    pub fn take(&mut self, key: &str, amount: u32) -> Result<u32, String> {
        let have = self.get(key).ok_or_else(|| format!("unknown item {key}"))?;
        if have < amount {
            return Err(format!("only {have} left"));
        }
        self.put(key, have - amount);
        Ok(have - amount)
    }
}
"#;

    #[test]
    fn formatting_only_change_is_exactly_zero() {
        let squashed = "use std::collections::HashMap;pub struct Store{items:HashMap<String,u32>,}impl Store{pub fn get(&self,key:&str)->Option<u32>{self.items.get(key).copied()}pub fn put(&mut self,key:&str,value:u32){self.items.insert(key.to_string(),value);}}";
        let r = run(vec![change("src/store.rs", Some(BASE), Some(squashed))]);
        assert_eq!(r.total_milli, 0);
        assert!(r.items.is_empty(), "{:#?}", r.items);
    }

    #[test]
    fn comment_only_change_is_zero() {
        let commented = BASE.replace(
            "impl Store {",
            "/// A store.\nimpl Store {\n    // TODO: more\n",
        );
        let r = run(vec![change("src/store.rs", Some(BASE), Some(&commented))]);
        assert_eq!(r.total_milli, 0);
        assert!(r.items.is_empty());
    }

    #[test]
    fn crlf_and_bom_only_changes_score_zero() {
        let crlf = format!("\u{feff}{}", BASE.replace('\n', "\r\n"));
        let r = run(vec![change("src/store.rs", Some(BASE), Some(&crlf))]);
        assert_eq!(r.total_milli, 0);
        assert!(r.items.is_empty());
    }

    #[test]
    fn feature_scores_with_reasons() {
        let r = run(vec![change("src/store.rs", Some(BASE), Some(FEATURE))]);
        let s = scored(&r);
        assert_eq!(s.len(), 1, "{:#?}", r.items);
        assert_eq!(s[0].unit.as_deref(), Some("Store::take"));
        assert_eq!(s[0].kind, ItemKind::Added);
        assert!(
            s[0].reasons
                .iter()
                .any(|x| x.text.contains("if") && x.line == Some(18)),
            "{:#?}",
            s[0].reasons
        );
        assert!(r.total_milli > 5_000, "{}", r.total_milli);
        assert_eq!(r.transitions.len(), 1);
        assert!(r.transitions[0].before.is_none() && r.transitions[0].after.is_some());
        let raw: i64 = s.iter().map(|i| i.points_milli).sum();
        assert_eq!(r.groups.get("src/store.rs").copied(), Some(raw as u64));
    }

    #[test]
    fn rename_function_and_call_sites_is_zero() {
        let old = "fn helper(x: u32) -> u32 { if x > 2 { x * 2 } else { x } }\npub fn run(v: u32) -> u32 { helper(v) + helper(1) }";
        let new = "fn double_big(value: u32) -> u32 { if value > 2 { value * 2 } else { value } }\npub fn run(v: u32) -> u32 { double_big(v) + double_big(1) }";
        let r = run(vec![change("src/a.rs", Some(old), Some(new))]);
        assert_eq!(r.total_milli, 0, "{:#?}", r.items);
    }

    #[test]
    fn file_move_with_one_edit_scores_only_the_edit() {
        let old = "pub fn parse(s: &str) -> u32 { s.len() as u32 }\npub fn keep(a: u32) -> u32 { a + 1 }\npub fn other(b: u32) -> u32 { b * 3 }";
        let new = "pub fn parse(s: &str) -> u32 { if s.is_empty() { return 0; } s.len() as u32 }\npub fn keep(a: u32) -> u32 { a + 1 }\npub fn other(b: u32) -> u32 { b * 3 }";
        let r = run(vec![
            change("src/a/x.rs", Some(old), None),
            change("src/b/x.rs", None, Some(new)),
        ]);
        let s = scored(&r);
        assert_eq!(s.len(), 1, "{:#?}", r.items);
        assert_eq!(s[0].kind, ItemKind::BehaviourChange);
        assert_eq!(s[0].unit.as_deref(), Some("parse"));
        assert!(r.items.iter().filter(|i| i.kind == ItemKind::Moved).count() == 2);
    }

    #[test]
    fn git_rename_pairs_by_old_path() {
        let mut c = change("src/b/x.rs", Some(BASE), Some(FEATURE));
        c.old_path = Some("src/a/x.rs".into());
        let r = run(vec![c]);
        let s = scored(&r);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].unit.as_deref(), Some("Store::take"));
    }

    #[test]
    fn known_shape_is_duplicate() {
        let src = "pub fn total(xs: &[u32]) -> u32 { let mut t = 0; for x in xs { if *x > 10 { t += x; } } t }";
        let input = ScoreInput {
            changes: vec![change("src/a.rs", None, Some(src))],
            known: known_shapes(
                &[("old/b.rs".into(), src.replace("total", "sum").into_bytes())],
                &Default::default(),
                &ScoringProfile::default(),
            ),
            ..Default::default()
        };
        let dup = score(&input);
        let fresh = run(vec![change("src/a.rs", None, Some(src))]);
        assert_eq!(scored(&dup)[0].kind, ItemKind::Duplicate);
        assert!(
            dup.total_milli * 5 < fresh.total_milli,
            "{} vs {}",
            dup.total_milli,
            fresh.total_milli
        );
    }

    #[test]
    fn copy_of_existing_function_in_change_is_duplicate() {
        let old = "pub fn total(xs: &[u32]) -> u32 { let mut t = 0; for x in xs { if *x > 10 { t += x; } } t }";
        let new = format!(
            "{old}\npub fn total2(ys: &[u32]) -> u32 {{ let mut s = 0; for y in ys {{ if *y > 10 {{ s += y; }} }} s }}"
        );
        let r = run(vec![change("src/a.rs", Some(old), Some(&new))]);
        assert_eq!(scored(&r)[0].kind, ItemKind::Duplicate, "{:#?}", r.items);
    }

    #[test]
    fn extracting_a_helper_scores_as_refactor() {
        let old = "pub fn handle(x: u32) -> u32 { let y = if x > 10 { x - 10 } else if x > 5 { x - 5 } else { x }; log(y); y * 2 }";
        let new = "fn shrink(x: u32) -> u32 { if x > 10 { x - 10 } else if x > 5 { x - 5 } else { x } }\npub fn handle(x: u32) -> u32 { let y = shrink(x); log(y); y * 2 }";
        let fresh =
            "fn shrink(x: u32) -> u32 { if x > 10 { x - 10 } else if x > 5 { x - 5 } else { x } }";
        let refactor = run(vec![change("src/a.rs", Some(old), Some(new))]);
        let feature = run(vec![change("src/a.rs", Some(""), Some(fresh))]);
        assert!(
            refactor.total_milli * 2 < feature.total_milli,
            "{} vs {}: {:#?}",
            refactor.total_milli,
            feature.total_milli,
            refactor.items
        );
        // The branches moved; none of them is credited as a new outcome.
        let outcome_reasons = refactor
            .items
            .iter()
            .flat_map(|i| &i.reasons)
            .filter(|r| r.text.starts_with("new outcome"))
            .count();
        assert_eq!(outcome_reasons, 0, "{:#?}", refactor.items);
    }

    #[test]
    fn local_renames_only_score_zero() {
        let old = "pub fn f(items: &[u32]) -> u32 { let mut sum = 0; for item in items { sum += item; } sum }";
        let new = "pub fn f(values: &[u32]) -> u32 { let mut acc = 0; for v in values { acc += v; } acc }";
        let r = run(vec![change("src/a.rs", Some(old), Some(new))]);
        assert_eq!(r.total_milli, 0);
        assert!(r.items.is_empty(), "{:#?}", r.items);
    }

    #[test]
    fn swapping_calls_is_a_refactor() {
        let old = "pub fn f(m: &M, k: &str) -> u32 { m.get(k).map(|i| i.q).unwrap_or(0) }";
        let new = "pub fn f(m: &M, k: &str) -> u32 { m.get(k).map_or(0, |i| i.q) }";
        let r = run(vec![change("src/a.rs", Some(old), Some(new))]);
        let s = scored(&r);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].kind, ItemKind::Refactor, "{:#?}", r.items);
    }

    #[test]
    fn callee_already_used_in_file_is_not_new_integration() {
        let old = "fn a() { audit(1); }";
        let new = "fn a() { audit(1); }\npub fn b(x: u32) { if x > 1 { audit(x); } }";
        let r = run(vec![change("src/a.rs", Some(old), Some(new))]);
        let reasons: Vec<&str> = r
            .items
            .iter()
            .flat_map(|i| &i.reasons)
            .map(|x| x.text.as_str())
            .collect();
        assert!(!reasons.contains(&"new call: audit"), "{reasons:?}");
        let new2 = "fn a() { audit(1); }\npub fn b(x: u32) { if x > 1 { notify(x); } }\npub fn c(x: u32) { if x > 2 { notify(x); } }";
        let r2 = run(vec![change("src/a.rs", Some(old), Some(new2))]);
        let n = r2
            .items
            .iter()
            .flat_map(|i| &i.reasons)
            .filter(|x| x.text == "new call: notify")
            .count();
        assert_eq!(n, 1, "{:#?}", r2.items);
    }

    #[test]
    fn moved_with_changed_literal_is_not_free() {
        let old = "pub fn timeout() -> u64 { 30 }";
        let new = "pub fn timeout() -> u64 { 60 }";
        let r = run(vec![
            change("src/a/x.rs", Some(old), None),
            change("src/b/x.rs", None, Some(new)),
        ]);
        assert!(r.total_milli > 0, "{:#?}", r.items);
    }

    #[test]
    fn literal_tweak_is_a_small_refactor() {
        let r = run(vec![change(
            "src/a.rs",
            Some("fn t() -> u64 { 30 }"),
            Some("fn t() -> u64 { 60 }"),
        )]);
        assert_eq!(scored(&r).len(), 1);
        assert!(
            r.total_milli > 0 && r.total_milli < 1000,
            "{}",
            r.total_milli
        );
    }

    #[test]
    fn items_sum_to_total() {
        let r = run(vec![
            change("src/store.rs", Some(BASE), Some(FEATURE)),
            change("src/x/y.rs", None, Some(FEATURE)),
        ]);
        let sum: i64 = r.items.iter().map(|i| i.points_milli).sum();
        assert_eq!(sum, r.total_milli as i64);
        for i in &r.items {
            if !i.reasons.is_empty() {
                assert_eq!(
                    i.reasons.iter().map(|x| x.points_milli).sum::<i64>(),
                    i.points_milli,
                    "{i:#?}"
                );
            }
        }
    }

    #[test]
    fn input_order_does_not_matter() {
        let a = change("src/store.rs", Some(BASE), Some(FEATURE));
        let b = change("src/other/x.rs", None, Some(FEATURE));
        let c = change("README.md", Some("a"), Some("b"));
        assert_eq!(
            run(vec![a.clone(), b.clone(), c.clone()]),
            run(vec![c, b, a])
        );
    }

    #[test]
    fn history_reduces_points() {
        let changes = vec![change("src/store.rs", Some(BASE), Some(FEATURE))];
        let fresh = run(changes.clone());
        let mut history = BTreeMap::new();
        history.insert("src/store.rs".to_string(), 60_000);
        let later = score(&ScoreInput {
            changes,
            history,
            ..Default::default()
        });
        assert!(
            later.total_milli < fresh.total_milli,
            "{} vs {}",
            later.total_milli,
            fresh.total_milli
        );
        assert!(later.items.iter().any(|i| i.kind == ItemKind::Curve));
    }

    #[test]
    fn reach_multiplier_capped() {
        let changes: Vec<FileChange> = (0..8)
            .map(|i| {
                change(
                    &format!("src/m{i}/a.rs"),
                    None,
                    Some(&format!(
                        "pub fn f{i}(x: u32) -> u32 {{ if check{i}(x) {{ x }} else {{ 0 }} }}"
                    )),
                )
            })
            .collect();
        let r = run(changes);
        let reach = r
            .items
            .iter()
            .find(|i| i.kind == ItemKind::Reach)
            .unwrap_or_else(|| panic!("{:#?}", r.items));
        let before = r.total_milli as i64 - reach.points_milli;
        assert!(
            reach.points_milli > 0 && reach.points_milli * 2 <= before,
            "{} of {}",
            reach.points_milli,
            before
        );
    }

    #[test]
    fn removal_credit_capped() {
        let old: String = (0..10)
            .map(|i| format!("fn f{i}(x: u32) -> u32 {{ x + {i} }}\n"))
            .collect();
        let r = run(vec![change("src/a.rs", Some(&old), Some(""))]);
        assert_eq!(r.total_milli, ScoringProfile::default().removal_cap);
    }

    #[test]
    fn tests_score_far_less() {
        let src = "pub fn check(x: u32) -> bool { if x > 3 { return true; } match x { 0 => false, _ => verify(x) } }";
        let code = run(vec![change("src/a.rs", None, Some(src))]);
        let test = run(vec![change("tests/a.rs", None, Some(src))]);
        // The test multiplier applies to raw value, before the per-file curve.
        let code_raw: u64 = code.groups.values().sum();
        assert!(
            test.total_milli * 100 <= code_raw * 15,
            "{} vs raw {}",
            test.total_milli,
            code_raw
        );
        assert!(test.total_milli > 0);
    }

    #[test]
    fn syntax_error_file_uses_fallback() {
        let r = run(vec![change(
            "src/a.rs",
            Some("fn a() {}\n"),
            Some("fn a() {}\nfn b( {\n    let x = 1;\n"),
        )]);
        assert_eq!(r.items.len(), 1, "{:#?}", r.items);
        assert_eq!(r.items[0].kind, ItemKind::Fallback);
        assert!(r.items[0].reasons[0].text.contains("syntax errors"));
        assert!(
            r.total_milli > 0 && r.total_milli <= ScoringProfile::default().fallback_cap_per_file
        );
    }

    #[test]
    fn other_files_use_fallback() {
        let r = run(vec![change(
            "deploy.sh",
            Some("set -e\n"),
            Some("set -e\nmake all\n"),
        )]);
        assert_eq!(r.items[0].kind, ItemKind::Fallback);
        assert!(r.total_milli > 0);
    }

    #[test]
    fn oversized_file_scores_zero() {
        let big = format!("export const data = [{}];", "1,".repeat(600_000));
        let r = run(vec![change("src/data.js", None, Some(&big))]);
        assert_eq!(r.total_milli, 0);
        assert_eq!(r.items[0].kind, ItemKind::Ignored);
        assert_eq!(r.items[0].reasons[0].text, "too large/deep to analyse");
    }

    #[test]
    fn docs_change_reports_ignored_reason() {
        let r = run(vec![change("README.md", Some("# a"), Some("# b\nmore"))]);
        assert_eq!(r.total_milli, 0);
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.items[0].kind, ItemKind::Ignored);
        assert_eq!(r.items[0].reasons[0].text, "documentation");
    }
}
