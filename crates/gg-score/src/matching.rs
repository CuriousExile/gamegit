//! Pairing old and new units: by key, then by shape (moves and renames),
//! then by similarity (renamed and edited).

use std::collections::{BTreeMap, BTreeSet};

use crate::lang::LangSpec;
use crate::tree::{NNode, bound_names, shape, shape_in};
use crate::units::Unit;
use crate::{Fingerprint, ScoringProfile};

pub type Renames = BTreeMap<Box<str>, Box<str>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pairing {
    /// Same key in the same (or git-renamed) file: `(old, new)`.
    Same(usize, usize),
    /// Identical shape elsewhere or under another name.
    Moved(usize, usize),
    /// Different key, similar content.
    Similar(usize, usize),
    Added(usize),
    Removed(usize),
}

/// Multiset of item hashes used for similarity.
/// Sorted multiset of item hashes used for similarity, with its total count.
struct Items {
    counts: Vec<(Fingerprint, u32)>,
    total: u64,
}

fn items(u: &Unit, spec: &LangSpec, renames: &Renames) -> Items {
    let bound = bound_names(&u.node, spec);
    let mut out: BTreeMap<Fingerprint, u32> = BTreeMap::new();
    let mut add = |n: &NNode| {
        *out.entry(shape_in(n, spec, renames, &bound, false))
            .or_default() += 1;
    };
    fn statements<'a>(n: &'a NNode, spec: &LangSpec, acc: &mut Vec<&'a NNode>) {
        let is_block = spec.features.block_kinds.contains(&n.kind);
        for c in &n.children {
            if is_block {
                acc.push(c);
            }
            statements(c, spec, acc);
        }
    }
    let mut acc = Vec::new();
    statements(&u.node, spec, &mut acc);
    for n in acc {
        add(n);
    }
    for c in &u.node.children {
        add(c);
    }
    let total = out.values().map(|&c| c as u64).sum();
    Items {
        counts: out.into_iter().collect(),
        total,
    }
}

/// Multiset Jaccard similarity in ‰ (merge walk over sorted counts, no allocation).
fn similarity(a: &Items, b: &Items) -> u64 {
    let (mut i, mut j, mut inter) = (0, 0, 0u64);
    while i < a.counts.len() && j < b.counts.len() {
        match a.counts[i].0.cmp(&b.counts[j].0) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                inter += a.counts[i].1.min(b.counts[j].1) as u64;
                i += 1;
                j += 1;
            }
        }
    }
    let union = a.total + b.total - inter;
    (inter * 1000).checked_div(union).unwrap_or(0)
}

fn unique_names(units: &[Unit]) -> BTreeSet<&str> {
    let mut count: BTreeMap<&str, u32> = BTreeMap::new();
    for u in units {
        if let Some(n) = &u.name {
            *count.entry(n).or_default() += 1;
        }
    }
    count
        .into_iter()
        .filter(|(_, c)| *c == 1)
        .map(|(n, _)| n)
        .collect()
}

/// Pairs units deterministically. `path_map` maps an old path to its new path
/// for git-reported renames. Returns the pairings and the rename map
/// (new name → old name) learned from moved/similar pairs.
pub fn match_units(
    old: &[Unit],
    new: &[Unit],
    spec_of: impl Fn(&Unit) -> &'static LangSpec,
    profile: &ScoringProfile,
    path_map: &BTreeMap<String, String>,
) -> (Vec<Pairing>, Renames) {
    let mut old_used = vec![false; old.len()];
    let mut new_used = vec![false; new.len()];
    let mut pairs = Vec::new();

    // 1. Same key, same file.
    let by_key: BTreeMap<(&str, &str), usize> = new
        .iter()
        .enumerate()
        .map(|(i, u)| ((u.path.as_str(), u.key.as_str()), i))
        .collect();
    for (i, o) in old.iter().enumerate() {
        let path = path_map.get(&o.path).map(String::as_str).unwrap_or(&o.path);
        if let Some(&j) = by_key.get(&(path, o.key.as_str()))
            && !new_used[j]
            && new[j].kind == o.kind
        {
            old_used[i] = true;
            new_used[j] = true;
            pairs.push(Pairing::Same(i, j));
        }
    }

    let old_unique = unique_names(old);
    let new_unique = unique_names(new);
    let mut renames = Renames::new();
    let learn = |renames: &mut Renames, o: &Unit, n: &Unit| {
        if let (Some(a), Some(b)) = (&o.name, &n.name)
            && a != b
            && old_unique.contains(a.as_str())
            && new_unique.contains(b.as_str())
        {
            renames.insert(b.as_str().into(), a.as_str().into());
        }
    };

    // 2. Equal shape (twice: the second round sees renames learned in the first).
    for _round in 0..2 {
        let mut by_shape: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for (i, o) in old.iter().enumerate() {
            if !old_used[i] {
                by_shape
                    .entry(shape(&o.node, spec_of(o), &Renames::new()))
                    .or_default()
                    .push(i);
            }
        }
        for (j, n) in new.iter().enumerate() {
            if new_used[j] {
                continue;
            }
            let s = shape(&n.node, spec_of(n), &renames);
            if let Some(cands) = by_shape.get_mut(&s)
                && let Some(pos) = cands
                    .iter()
                    .position(|&i| !old_used[i] && old[i].kind == n.kind)
            {
                let i = cands.remove(pos);
                old_used[i] = true;
                new_used[j] = true;
                pairs.push(Pairing::Moved(i, j));
                learn(&mut renames, &old[i], n);
            }
        }
    }

    // 3. Similarity among the rest, best pairs first.
    let old_items: Vec<_> = old
        .iter()
        .map(|u| items(u, spec_of(u), &Renames::new()))
        .collect();
    let new_items: Vec<_> = new.iter().map(|u| items(u, spec_of(u), &renames)).collect();
    let mut cands = Vec::new();
    let mut compared = 0u64;
    for (j, n) in new.iter().enumerate() {
        if new_used[j] {
            continue;
        }
        for (i, o) in old.iter().enumerate() {
            if old_used[i] || o.kind != n.kind || o.language.family() != n.language.family() {
                continue;
            }
            // Jaccard ≤ smaller/larger: pairs whose sizes alone rule out the threshold are skipped.
            let (x, y) = (old_items[i].total, new_items[j].total);
            if x.min(y) * 1000 < x.max(y) * profile.similarity_permille {
                continue;
            }
            // Bounded work on huge changes: past the budget, the rest stay added/removed.
            if compared >= profile.max_similarity_pairs {
                break;
            }
            compared += 1;
            let sim = similarity(&old_items[i], &new_items[j]);
            if sim >= profile.similarity_permille {
                cands.push((std::cmp::Reverse(sim), j, i));
            }
        }
    }
    cands.sort();
    for (_, j, i) in cands {
        if !old_used[i] && !new_used[j] {
            old_used[i] = true;
            new_used[j] = true;
            pairs.push(Pairing::Similar(i, j));
            learn(&mut renames, &old[i], &new[j]);
        }
    }

    pairs.extend((0..new.len()).filter(|&j| !new_used[j]).map(Pairing::Added));
    pairs.extend(
        (0..old.len())
            .filter(|&i| !old_used[i])
            .map(Pairing::Removed),
    );
    (pairs, renames)
}
