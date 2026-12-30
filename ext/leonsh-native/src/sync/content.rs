//! Interpret file relationships only on the client. All reads are from the
//! selected snapshot, including when comparing a historical group.
use super::*;
use crate::{
    atfile, leojs, merge,
    model::{Outline, PosPath},
    xml,
};

pub(crate) type Payload = BTreeMap<String, Option<Vec<u8>>>;
type Document = (Outline, leojs::LaterUas, bool);

fn parse(path: &str, bytes: &[u8]) -> Result<Document> {
    let src = std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}');
    if path.to_ascii_lowercase().ends_with(".leojs") {
        let value: serde_json::Value = serde_json::from_str(src)?;
        if value["leoHeader"]["fileFormat"] != 2 || value["vnodes"].as_array().is_none_or(Vec::is_empty) {
            return Err("unsupported or empty Leo JSON".into());
        }
        let (o, later) = leojs::parse_leojs_keeping(src)?;
        merge::validate_graph(&o)?;
        // The interactive reader repairs incomplete JSON and ignores unknown
        // fields. Do not turn those repairs into a destructive merge.
        let canonical: serde_json::Value =
            serde_json::from_str(&leojs::write_leojs_with(&o, &Default::default(), &later)?)?;
        let mut orig = value;
        for key in ["tnodes", "uas"] {
            if orig[key].as_object().is_some_and(|m| m.is_empty()) && canonical.get(key).is_none() {
                orig.as_object_mut().unwrap().remove(key);
            }
        }
        if orig != canonical {
            return Err("non-round-trippable Leo JSON".into());
        }
        Ok((o, later, true))
    } else {
        Ok((merge::parse_group_xml(src)?, Default::default(), false))
    }
}

// Resolve slash-separated paths lexically before any filesystem operation.
// Allow ../assets within the workspace, never home or absolute overrides.
fn relative(path: &str, segments: &[String], name: &str) -> Result<String> {
    let mut parts: Vec<_> = path.split('/').collect();
    parts.pop();
    for s in segments.iter().map(String::as_str).chain([name]) {
        if s.starts_with(['~', '/', '\\']) || s.contains(':') || (!cfg!(windows) && s.contains('\\')) {
            return Err(format!("unsafe external path: {s}").into());
        }
        for p in s.split(['/', '\\']) {
            match p {
                "" | "." => (),
                ".." => {
                    parts.pop().ok_or("external path leaves workspace")?;
                }
                _ => {
                    path_key(p)?;
                    parts.push(p);
                }
            }
        }
    }
    let target = parts.join("/");
    path_key(&target)?;
    if !files::supported(&target) || files::outline(&target) || files::binary(&target) {
        return Err(format!("unsupported external source: {target}").into());
    }
    Ok(target)
}

fn links(path: &str, o: &Outline) -> Result<Vec<(PosPath, String)>> {
    let mut todo: Vec<_> = (0..o.root_children.len()).rev().map(|i| (vec![i], Vec::<String>::new())).collect();
    let mut targets = BTreeMap::new();
    let mut result = vec![];
    let mut visited = 0;
    while let Some((pos, mut parts)) = todo.pop() {
        visited += 1;
        if visited > 250_000 {
            return Err("too many clone positions".into());
        }
        let n = o.node_at(&pos).ok_or("invalid external position")?;
        if n.is_ignored() {
            continue;
        }
        parts.extend(atfile::node_at_path_segments(n));
        if let Some((kind, rel)) = n.at_file_directive() {
            if kind == "@nosent" {
                return Err("write-only @nosent is not supported".into());
            }
            let dest = relative(path, &parts, rel)?;
            if let Some(previous) = targets.insert(n.gnx.clone(), dest.clone()) {
                if previous != dest {
                    return Err("clone has different external targets".into());
                }
            } else {
                result.push((pos, dest));
            }
            continue;
        }
        let directive = n.headline.split_whitespace().next().unwrap_or("");
        if directive.starts_with("@auto-")
            || matches!(
                directive,
                "@file"
                    | "@edit"
                    | "@thin"
                    | "@auto"
                    | "@clean"
                    | "@shadow"
                    | "@asis"
                    | "@jupytext"
                    | "@file-asis"
                    | "@file-thin"
                    | "@file-nosent"
                    | "@nosent"
            )
        {
            return Err(format!("unsupported external directive: {directive}").into());
        }
        for i in (0..n.children.len()).rev() {
            let mut p = pos.clone();
            p.push(i);
            todo.push((p, parts.clone()));
        }
    }
    Ok(result)
}

pub(super) fn dependencies(path: &str, data: &[u8]) -> Result<Vec<String>> {
    let (o, _, _) = parse(path, data)?;
    Ok(links(path, &o)?.into_iter().map(|(_, name)| name).collect())
}

pub(super) fn preview(scope: &Scope, path: &str, data: &[u8], disk: &BTreeSet<String>) -> Result<Vec<String>> {
    if !scope.extras {
        validate(data, Version::Local)?;
        return Ok(vec![]);
    }
    if files::outline(path) {
        let deps = dependencies(path, data)?;
        for dep in &deps {
            if !scope.allows(dep) || !disk.contains(dep) {
                return Err(format!("missing or excluded: {dep}").into());
            }
        }
        return Ok(deps);
    }
    if !files::binary(path) {
        std::str::from_utf8(data)?;
    }
    Ok(vec![])
}

pub(crate) fn hydrate(path: &str, data: &[u8], group: &Payload) -> Result<Document> {
    let (mut o, mut later, json) = parse(path, data)?;
    let deps = links(path, &o)?;
    let settings = o.parse_settings();
    for (pos, name) in &deps {
        let bytes =
            group.get(name).and_then(Option::as_deref).ok_or_else(|| format!("missing group member: {name}"))?;
        let text = std::str::from_utf8(bytes)?;
        let node = o.node_at(pos).ok_or("external position disappeared")?;
        if matches!(node.at_file_directive(), Some(("@file" | "@thin", _)))
            && (!node.children.is_empty() || !node.body.is_empty())
        {
            let ext = atfile::compose_external(&o, pos, Some(&settings))?;
            if !ext.errors.is_empty() || ext.content != text.trim_start_matches('\u{feff}').replace('\r', "") {
                return Err("embedded tree differs from its external source".into());
            }
        }
        atfile::import_external(&mut o, pos, false, Some(&settings), Some(text))?;
        o.garbage_collect();
        merge::validate_graph(&o)?;
    }
    if links(path, &o)? != deps || atfile::find_all_external_positions(&o).len() != deps.len() {
        return Err("import changed external targets or introduced nested directives".into());
    }
    leojs::give_uas(&mut o, &mut later);
    o.repair_positions();
    Ok((o, later, json))
}

pub(super) fn check_sizes(limits: Limits, sizes: impl IntoIterator<Item = u64>) -> Result<()> {
    let mut total = 0u64;
    for (i, size) in sizes.into_iter().enumerate() {
        if i >= leo_sync_protocol::MAX_MEMBERS {
            return Err("file group exceeds 256 members".into());
        }
        files::check_size(size, limits)?;
        total += size;
        if total > limits.group_bytes() as u64 {
            return Err(format!("file group exceeds the {} MiB sync limit", limits.max_group_mib).into());
        }
    }
    Ok(())
}

pub(super) fn check(group: &Payload, limits: Limits) -> Result<()> {
    check_sizes(limits, group.values().map(|b| b.as_ref().map_or(0, |data| data.len() as u64)))?;
    for (path, bytes) in group {
        if let Some(data) = bytes {
            if files::outline(path) {
                hydrate(path, data, group)?;
            } else if !files::binary(path) {
                std::str::from_utf8(data)?;
            }
        }
    }
    Ok(())
}

fn skeleton(path: &str, data: &[u8]) -> Result<Outline> {
    let (mut o, later, _) = parse(path, data)?;
    if !later.is_empty() {
        return Err("cannot merge unresolved external attributes".into());
    }
    for (pos, _) in links(path, &o)? {
        let node = o.node_at(&pos).ok_or("missing source root")?;
        let id = node.gnx.clone();
        let (kind, _) = node.at_file_directive().unwrap();
        if kind.starts_with("@auto") {
            let root = o.nodes.get_mut(&id).unwrap();
            root.children.clear();
            root.body = root.body.split_inclusive('\n').filter(|s| s.trim_start().starts_with('@')).collect();
        }
    }
    o.garbage_collect();
    Ok(o)
}

pub(super) fn merge_file(path: &str, b: &[u8], l: &[u8], r: &[u8], sources: &Payload) -> Result<Vec<u8>> {
    if files::outline(path) {
        let mut doc = merge::combine_group(&skeleton(path, b)?, &skeleton(path, l)?, &skeleton(path, r)?)?;
        let settings = doc.parse_settings();
        for (pos, source) in links(path, &doc)? {
            if doc.node_at(&pos).and_then(|n| n.at_file_directive()).is_some_and(|(kind, _)| kind.starts_with("@auto"))
            {
                let data = sources.get(&source).and_then(Option::as_deref).ok_or("missing merged source")?;
                atfile::import_external(&mut doc, &pos, false, Some(&settings), Some(std::str::from_utf8(data)?))?;
            }
        }
        crate::model::update_nodes(&mut doc.nodes, |n| n.dirty, |n| n.dirty = false);
        let xml = if path.to_ascii_lowercase().ends_with(".leojs") {
            leojs::write_leojs(&doc)?
        } else {
            xml::write_leo_xml(&doc)?
        };
        let (check, _, _) = parse(path, xml.as_bytes())?;
        if check.root_children != doc.root_children || check.nodes != doc.nodes {
            return Err("outline round trip mismatch".into());
        }
        Ok(xml.into_bytes())
    } else {
        let merged = merge::merge_lines(std::str::from_utf8(b)?, std::str::from_utf8(l)?, std::str::from_utf8(r)?)
            .ok_or("overlapping text edits; compare versions")?;
        Ok(merged.into_bytes())
    }
}
