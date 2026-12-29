//! Compare ordered references, including multiple edges to the same GNX.
use super::{Conflict, HIDDEN_ROOT_GNX, Outline};
use std::collections::{HashMap, HashSet};

type Counts<'a> = HashMap<&'a str, usize>;

/// Count actual edges in the DAG. A clone of a parent does not create
/// another incoming edge for each of its descendants.
pub(super) fn parents(o: &Outline) -> HashMap<&String, Counts<'_>> {
    let mut index = HashMap::new();
    let root = (HIDDEN_ROOT_GNX, &o.root_children);
    for (parent, children) in std::iter::once(root).chain(o.nodes.values().map(|n| (n.gnx.as_str(), &n.children))) {
        for child in children {
            let counts: &mut Counts = index.entry(child).or_default();
            *counts.entry(parent).or_default() += 1;
        }
    }
    index
}

/// Losing the same original edge with different destinations is a move
/// conflict. Adding references under separate parents preserves the original.
pub(super) fn competing_moves(b: &Counts, l: &Counts, r: &Counts) -> bool {
    if l == r || l == b || r == b {
        return false;
    }
    let same_source =
        b.iter().any(|(p, n)| l.get(p).copied().unwrap_or_default() < *n && r.get(p).copied().unwrap_or_default() < *n);
    // Moving different clone occurrences into the same destination can
    // otherwise collapse two moves to a single reference.
    let lost = |side: &Counts| b.iter().any(|(p, n)| side.get(p).copied().unwrap_or_default() < *n);
    let same_target = l.iter().any(|(p, n)| {
        let before = b.get(p).copied().unwrap_or_default();
        *n > before && r.get(p).copied().unwrap_or_default() > before
    });
    same_source || (same_target && lost(l) && lost(r))
}

pub(super) fn merge_children(
    parent: &str,
    base: &Outline,
    b: &[String],
    l: &[String],
    r: &[String],
    conflicts: &mut Vec<Conflict>,
) -> Vec<String> {
    if l == r || r == b {
        return l.to_vec();
    }
    if l == b {
        return r.to_vec();
    }
    if let Some(merged) = reconcile(base, b, l, r) {
        return merged;
    }
    conflicts.push(Conflict::Children { parent: parent.to_owned() });
    l.to_vec()
}

fn subsequence(short: &[String], long: &[String]) -> bool {
    let mut rest = long.iter();
    short.iter().all(|id| rest.any(|other| id == other))
}

/// Both lists changed. Align them at surviving, uniquely identifiable
/// siblings. One-sided edits in different gaps compose. Two insertions into
/// the same middle gap need an explicit ordering decision.
fn reconcile(base: &Outline, b: &[String], l: &[String], r: &[String]) -> Option<Vec<String>> {
    if l.starts_with(b) && r.starts_with(b) {
        let (left, right) = (&l[b.len()..], &r[b.len()..]);
        if right.iter().chain(left).any(|id| base.nodes.contains_key(id)) {
            // An existing GNX may denote several indistinguishable clone
            // occurrences. Only the unambiguous one-sided case was handled.
            return None;
        }
        let mut merged = b.to_vec();
        // An earlier merge may already contain this side's additions.
        if subsequence(left, right) {
            merged.extend_from_slice(right);
        } else if subsequence(right, left) {
            merged.extend_from_slice(left);
        } else {
            let other: HashSet<_> = right.iter().collect();
            if left.iter().any(|id| other.contains(id)) {
                return None;
            }
            // Separate additions may each contain repeated clone references.
            merged.extend_from_slice(right);
            merged.extend_from_slice(left);
        }
        return Some(merged);
    }

    let old: HashSet<_> = b.iter().collect();
    let left: HashSet<_> = l.iter().collect();
    let right: HashSet<_> = r.iter().collect();
    if old.len() != b.len() || left.len() != l.len() || right.len() != r.len() {
        return None; // Cannot unambiguously match repeated occurrences.
    }
    let reordered_left = !l.iter().filter(|g| old.contains(g)).eq(b.iter().filter(|g| left.contains(g)));
    let reordered_right = !r.iter().filter(|g| old.contains(g)).eq(b.iter().filter(|g| right.contains(g)));
    if reordered_left || reordered_right {
        // A move is compatible with independent insertions only if both
        // neighbours of every insertion still delimit the same gap.
        return match (reordered_left, reordered_right) {
            (true, false) if left == old && right.is_superset(&old) => insert_after_move(b, l, r),
            (false, true) if right == old && left.is_superset(&old) => insert_after_move(b, r, l),
            _ => None,
        };
    }
    let anchors = b.iter().filter(|g| left.contains(g) && right.contains(g));
    let mut li = l.iter().filter(|g| !old.contains(g) || right.contains(g)).peekable();
    let mut ri = r.iter().filter(|g| !old.contains(g) || left.contains(g)).peekable();
    let mut out = Vec::new();
    for anchor in anchors.map(Some).chain([None]) {
        let mut gap = Vec::new();
        while li.peek().copied() != anchor {
            gap.push(li.next()?);
        }
        let mut other = Vec::new();
        while ri.peek().copied() != anchor {
            other.push(ri.next()?);
        }
        if !gap.is_empty() && !other.is_empty() && gap != other {
            return None;
        }
        out.extend(if gap.is_empty() { other } else { gap }.into_iter().cloned());
        if let Some(id) = anchor {
            li.next();
            ri.next();
            out.push(id.clone());
        }
    }
    // The same new GNX inserted at different gaps must not become a clone.
    let unique: HashSet<_> = out.iter().collect();
    (unique.len() == out.len()).then_some(out)
}

fn insert_after_move(base: &[String], moved: &[String], edited: &[String]) -> Option<Vec<String>> {
    let positions: HashMap<_, _> = moved.iter().enumerate().map(|(i, g)| (g, i)).collect();
    let mut gaps = HashMap::new();
    let mut start = 0;
    for (i, anchor) in edited.iter().enumerate() {
        let Some(&index) = positions.get(anchor) else { continue };
        if start < i {
            let previous = start.checked_sub(1).map(|k| &edited[k]);
            if previous != index.checked_sub(1).map(|k| &moved[k]) {
                return None;
            }
            gaps.insert(anchor, &edited[start..i]);
        }
        start = i + 1;
    }
    if start < edited.len() && moved.last() != base.last() {
        return None;
    }
    let mut out = Vec::with_capacity(edited.len());
    for id in moved {
        if let Some(items) = gaps.get(id) {
            out.extend_from_slice(items);
        }
        out.push(id.clone());
    }
    out.extend_from_slice(&edited[start..]);
    Some(out)
}

/// Topological validation also visits components disconnected by a merge.
/// It does not enumerate all paths underneath clones or recurse through
/// arbitrary user data. Reject depths beyond the XML writer's cutoff.
pub(super) fn validate(doc: &Outline) -> Result<(), Conflict> {
    let mut indegree: HashMap<_, usize> = doc.nodes.keys().map(|id| (id, 0)).collect();
    let mut depths = HashMap::new();
    for id in &doc.root_children {
        if !doc.nodes.contains_key(id) {
            return Err(Conflict::Dangling { gnx: id.clone() });
        }
        depths.insert(id, 1);
    }
    for node in doc.nodes.values() {
        for id in &node.children {
            *indegree.get_mut(id).ok_or_else(|| Conflict::Dangling { gnx: id.clone() })? += 1;
        }
    }
    let mut ready: Vec<_> = indegree.iter().filter_map(|(&id, &count)| (count == 0).then_some(id)).collect();
    while let Some(id) = ready.pop() {
        let depth = depths.get(id).copied().unwrap_or(0);
        if depth > crate::xml::MAX_VNODE_DEPTH {
            return Err(Conflict::DepthLimit);
        }
        for child in &doc.nodes[id].children {
            if depth > 0 {
                let next = depths.entry(child).or_default();
                *next = (*next).max(depth + 1);
            }
            let count = indegree.get_mut(child).unwrap();
            *count -= 1;
            if *count == 0 {
                ready.push(child);
            }
        }
    }
    if let Some(mut id) = indegree.iter().filter_map(|(&id, &count)| (count > 0).then_some(id)).min() {
        // A blocked node can be downstream of a cycle. Walk backwards
        // among the remaining edges to name an actual member of the loop.
        let incoming = parents(doc);
        let mut seen = HashSet::new();
        while seen.insert(id) {
            id = incoming[id]
                .keys()
                .filter_map(|&p| doc.nodes.get(p))
                .map(|n| &n.gnx)
                .filter(|p| indegree[*p] > 0)
                .min()
                .unwrap();
        }
        return Err(Conflict::Cycle { gnx: id.clone() });
    }
    if doc.root_children.is_empty() {
        return Err(Conflict::EmptyOutline);
    }
    if let Some(id) = doc.nodes.keys().filter(|id| !depths.contains_key(*id)).min() {
        return Err(Conflict::Unreachable { gnx: id.clone() });
    }
    Ok(())
}
