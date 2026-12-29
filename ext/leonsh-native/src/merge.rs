//! Offline, three-way merge of standalone Leo XML. No workspace, file I/O or script execution.
//! Callers supply snapshots of the same file, keep all three until a result is accepted,
//! and check that neither destination has advanced before publishing the result.

mod input;
mod lines;
pub(crate) use lines::merge_lines;
mod structure;
#[cfg(test)]
mod tests;

use crate::model::{HIDDEN_ROOT_GNX, Outline, VNode};
use crate::xml;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use structure::{merge_children, parents};

/// Only the caller can know that a file was initially empty. Missing data, an
/// empty string and an actual "New Outline" node must never imply this state.
#[derive(Clone, Copy)]
pub enum MergeBase<'a> {
    Xml(&'a str),
    Empty,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Version {
    Base,
    Local,
    Remote,
    Result,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub enum Field {
    Headline,
    Body,
    Marked,
    VAttribute(String),
    TAttribute(String),
}

/// GNXs refer to the caller's original snapshots. A field is reported once
/// per shared vnode. Children of HIDDEN_ROOT_GNX are top-level occurrences.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind")]
pub enum Conflict {
    Field { gnx: String, field: Field },
    Identity { gnx: String },
    DeleteModify { gnx: String, deleted_in: Version },
    Placement { gnx: String },
    Children { parent: String },
    Cycle { gnx: String },
    Dangling { gnx: String },
    Unreachable { gnx: String },
    EmptyOutline,
    DepthLimit,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "error")]
pub enum MergeError {
    MissingBase,
    InvalidXml { version: Version, message: String },
    ExternalFiles { version: Version, headlines: Vec<String> },
    Conflicts { conflicts: Vec<Conflict> },
    RoundTrip,
}

pub struct LeoMerge;

#[cfg(feature = "sync")]
pub(crate) fn parse_group_xml(s: &str) -> Result<Outline, String> {
    input::raw(s, Version::Result).map_err(|e| format!("{e:?}"))
}

#[cfg(feature = "sync")]
pub(crate) fn validate_graph(o: &Outline) -> Result<(), String> {
    structure::validate(o).map_err(|e| format!("{e:?}"))
}

#[cfg(feature = "sync")]
pub(crate) fn combine_group(base: &Outline, local: &Outline, remote: &Outline) -> Result<Outline, String> {
    combine(base, local, remote).map_err(|e| serde_json::to_string(&e).unwrap())
}

impl LeoMerge {
    /// Check a standalone snapshot before a first upload or a one-sided
    /// download, without normalizing its XML or following external paths.
    pub fn validate(source: &str, version: Version) -> Result<(), MergeError> {
        input::read(source, version).map(|_| ())
    }

    /// Apply explicit text choices to both sides, then run the normal
    /// structural merge. All untouched fields still follow three-way rules.
    #[cfg(feature = "sync")]
    pub(crate) fn resolve_fields(
        base: &str,
        local: &str,
        remote: &str,
        choices: &[(String, String, String)],
    ) -> Result<String, MergeError> {
        let base = input::read(base, Version::Base)?;
        let mut local = input::read(local, Version::Local)?;
        let mut remote = input::read(remote, Version::Remote)?;
        let Err(MergeError::Conflicts { conflicts }) = combine(&base, &local, &remote) else {
            return Err(MergeError::RoundTrip);
        };
        if choices.len() != conflicts.len() {
            return Err(MergeError::RoundTrip);
        }
        for ((id, name, text), conflict) in choices.iter().zip(conflicts) {
            let Conflict::Field { gnx, field } = conflict else { return Err(MergeError::RoundTrip) };
            if &gnx != id {
                return Err(MergeError::RoundTrip);
            }
            for side in [&mut local, &mut remote] {
                let node = side.nodes.get_mut(id).ok_or(MergeError::RoundTrip)?;
                match (&field, name.as_str()) {
                    (Field::Body, "Body") => node.body.clone_from(text),
                    (Field::Headline, "Headline") if !text.contains(['\r', '\n']) => node.headline.clone_from(text),
                    _ => return Err(MergeError::RoundTrip),
                }
            }
        }
        Self::checked(combine(&base, &local, &remote)?)
    }

    /// Produce a checked, standalone `.leo` document. Local expansion flags
    /// are presentation only. Remote precedes local for concurrent appends.
    pub fn merge(base: MergeBase<'_>, local: &str, remote: &str) -> Result<String, MergeError> {
        let base = match base {
            MergeBase::Missing => return Err(MergeError::MissingBase),
            MergeBase::Empty => {
                let mut empty = Outline::new_empty();
                empty.nodes.clear();
                empty.root_children.clear();
                empty
            }
            MergeBase::Xml(source) => input::read(source, Version::Base)?,
        };
        let local = input::read(local, Version::Local)?;
        let remote = input::read(remote, Version::Remote)?;
        Self::checked(combine(&base, &local, &remote)?)
    }

    fn checked(merged: Outline) -> Result<String, MergeError> {
        input::check_dependencies(&merged, Version::Result)?;

        let xml = xml::write_leo_xml(&merged)
            .map_err(|message| MergeError::InvalidXml { version: Version::Result, message })?;
        let check = input::read(&xml, Version::Result)?;
        if merged.root_children != check.root_children || merged.nodes != check.nodes {
            return Err(MergeError::RoundTrip);
        }
        Ok(xml)
    }
}

fn combine(base: &Outline, local: &Outline, remote: &Outline) -> Result<Outline, MergeError> {
    let bp = parents(base);
    let lp = parents(local);
    let rp = parents(remote);
    let mut out = local.clone();
    let mut conflicts = Vec::new();
    let ids: BTreeSet<_> = base.nodes.keys().chain(local.nodes.keys()).chain(remote.nodes.keys()).collect();
    for id in ids {
        let b = base.nodes.get(id);
        let l = local.nodes.get(id);
        let r = remote.nodes.get(id);
        match (b, l, r) {
            (None, Some(left), Some(right)) => {
                if left != right || lp[id] != rp[id] {
                    conflicts.push(Conflict::Identity { gnx: id.clone() });
                }
            }
            (None, None, Some(new)) => {
                out.nodes.insert(id.clone(), new.clone());
            }
            (Some(orig), Some(left), Some(right)) => {
                if structure::competing_moves(&bp[id], &lp[id], &rp[id]) {
                    conflicts.push(Conflict::Placement { gnx: id.clone() });
                }
                // Keep untouched nodes shared with the local persistent map.
                if right != orig && left != right {
                    let node =
                        if left == orig { right.clone() } else { merge_node(orig, left, right, base, &mut conflicts) };
                    out.nodes.insert(id.clone(), node);
                }
            }
            (Some(orig), Some(survivor), None) | (Some(orig), None, Some(survivor)) => {
                let (deleted_in, parents) = if l.is_none() { (Version::Local, &rp) } else { (Version::Remote, &lp) };
                if survivor != orig || bp[id] != parents[id] {
                    conflicts.push(Conflict::DeleteModify { gnx: id.clone(), deleted_in });
                }
                out.nodes.remove(id);
            }
            // Deleted on both sides or added on local only.
            _ => {}
        }
    }
    out.root_children = merge_children(
        HIDDEN_ROOT_GNX,
        base,
        &base.root_children,
        &local.root_children,
        &remote.root_children,
        &mut conflicts,
    );
    if conflicts.is_empty() {
        // Never garbage-collect first. A lost last reference or a detached
        // cycle can be the result of combining two individually legal edits.
        if let Err(problem) = structure::validate(&out) {
            conflicts.push(problem);
        }
    }
    if !conflicts.is_empty() {
        return Err(MergeError::Conflicts { conflicts });
    }
    Ok(out)
}

// The provisional value on a conflict is never returned to the caller.
// Continuing lets the user see all conflicting fields in one comparison.
fn field<T: Eq + Clone>(gnx: &str, name: Field, base: &T, local: &T, remote: &T, conflicts: &mut Vec<Conflict>) -> T {
    if local == remote || remote == base {
        return local.clone();
    }
    if local == base {
        return remote.clone();
    }
    conflicts.push(Conflict::Field { gnx: gnx.to_owned(), field: name });
    local.clone()
}

type Attributes = BTreeMap<String, String>;

fn attributes(
    gnx: &str,
    name: fn(String) -> Field,
    b: &Attributes,
    l: &Attributes,
    r: &Attributes,
    conflicts: &mut Vec<Conflict>,
) -> Attributes {
    let keys: BTreeSet<_> = b.keys().chain(l.keys()).chain(r.keys()).collect();
    keys.into_iter()
        .filter_map(|key| {
            // None is a removed attribute, distinct from Some("").
            field(gnx, name(key.clone()), &b.get(key), &l.get(key), &r.get(key), conflicts)
                .map(|v| (key.clone(), v.clone()))
        })
        .collect()
}

fn merge_node(b: &VNode, l: &VNode, r: &VNode, base: &Outline, conflicts: &mut Vec<Conflict>) -> VNode {
    let id = &b.gnx;
    VNode {
        gnx: id.clone(),
        headline: field(id, Field::Headline, &b.headline, &l.headline, &r.headline, conflicts),
        body: merge_lines(&b.body, &l.body, &r.body)
            .unwrap_or_else(|| field(id, Field::Body, &b.body, &l.body, &r.body, conflicts)),
        marked: field(id, Field::Marked, &b.marked, &l.marked, &r.marked, conflicts),
        ua: attributes(id, Field::VAttribute, &b.ua, &l.ua, &r.ua, conflicts),
        tua: attributes(id, Field::TAttribute, &b.tua, &l.tua, &r.tua, conflicts),
        children: merge_children(id, base, &b.children, &l.children, &r.children, conflicts),
        dirty: false,
    }
}
