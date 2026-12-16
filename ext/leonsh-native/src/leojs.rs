//! Official Leo `.leojs` (JSON, fileFormat 2) parser and serializer.

use crate::model::{Outline, VNode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LeoJsHeader {
    file_format: u32,
}

#[derive(Debug, Serialize, Deserialize)]
struct LeoJsVNode {
    gnx: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    vh: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    children: Option<Vec<LeoJsVNode>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LeoJsFile {
    leo_header: LeoJsHeader,
    vnodes: Vec<LeoJsVNode>,
    #[serde(default)]
    tnodes: BTreeMap<String, String>,
    /// The user attributes of the nodes that have any (Leo's `v.u`), by gnx.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    uas: BTreeMap<String, serde_json::Value>,
}

/// The attributes a `.leojs` file has for nodes that are not in it: the nodes of an `@file`
/// tree, which come from the external file. By gnx, each in the form a `.leo` file writes.
pub type LaterUas = BTreeMap<String, BTreeMap<String, String>>;

/// Parses a `.leojs` JSON string into an [`Outline`].
pub fn parse_leojs(json_str: &str) -> Result<Outline, String> {
    parse_leojs_keeping(json_str).map(|(outline, _)| outline)
}

/// Gives the nodes that are in the outline by now their attributes from `later`, and takes
/// those out of it. What stays is for nodes that are (still) not there.
pub fn give_uas(outline: &mut Outline, later: &mut LaterUas) {
    later.retain(|gnx, attrs| match outline.nodes.get_mut(gnx) {
        Some(node) => {
            for (key, value) in attrs.iter() {
                node.tua.entry(key.clone()).or_insert_with(|| value.clone());
            }
            false
        }
        None => true,
    });
}

/// As `parse_leojs`, and with it the attributes of the nodes the file does not hold (Leo
/// writes the attributes of every node, also of those whose text is in an external file).
pub fn parse_leojs_keeping(json_str: &str) -> Result<(Outline, LaterUas), String> {
    let file: LeoJsFile =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid .leojs JSON: {e}"))?;

    let mut nodes: HashMap<String, VNode> = HashMap::new();
    let mut root_children: Vec<String> = Vec::new();

    for vn in file.vnodes {
        let gnx = insert_leojs_vnode(vn, &mut nodes);
        root_children.push(gnx);
    }

    for (gnx, body) in file.tnodes {
        if let Some(n) = nodes.get_mut(&gnx) {
            n.body = body;
        }
    }
    let mut later = LaterUas::new();
    for (gnx, entry) in &file.uas {
        let attrs = crate::ua::from_json(entry);
        match nodes.get_mut(gnx) {
            Some(n) => n.tua = attrs,
            None if !attrs.is_empty() => {
                later.insert(gnx.clone(), attrs);
            }
            None => {}
        }
    }

    let mut outline = Outline::new_empty();
    outline.nodes = nodes.into_iter().collect();
    outline.root_children = root_children;
    outline.expanded_gnxs.clear();
    outline.selected = vec![0];
    outline.hoist_stack.clear();
    outline.changed = false;
    outline.logs.clear();
    outline.ensure_non_empty();
    Ok((outline, later))
}

fn insert_leojs_vnode(vn: LeoJsVNode, nodes: &mut HashMap<String, VNode>) -> String {
    let gnx = vn.gnx;
    let is_first = !nodes.contains_key(&gnx);
    if is_first {
        let headline = vn.vh.unwrap_or_default();
        nodes.insert(gnx.clone(), VNode::new(gnx.clone(), headline, ""));
        if let Some(children) = vn.children {
            let mut child_gnxs = Vec::with_capacity(children.len());
            for ch in children {
                child_gnxs.push(insert_leojs_vnode(ch, nodes));
            }
            if let Some(n) = nodes.get_mut(&gnx) {
                n.children = child_gnxs;
            }
        }
    }
    gnx
}

/// Serializes an [`Outline`] to standard Leo `.leojs` JSON, every node included.
pub fn write_leojs(outline: &Outline) -> Result<String, String> {
    write_leojs_thin(outline, &HashSet::new())
}

/// Serializes an [`Outline`] to standard Leo `.leojs` JSON, omitting the body and descendants
/// of synced `@file` / `@thin` / `@edit` roots in `thin_roots` (matching `write_leo_xml_thin`).
pub fn write_leojs_thin(outline: &Outline, thin_roots: &HashSet<String>) -> Result<String, String> {
    write_leojs_with(outline, thin_roots, &LaterUas::new())
}

/// As `write_leojs_thin`. `later`: the attributes the file had for nodes that are not in the
/// outline (see `LaterUas`); they are written again, so that reading and saving loses none.
pub fn write_leojs_with(outline: &Outline, thin_roots: &HashSet<String>, later: &LaterUas) -> Result<String, String> {
    let mut written: HashSet<String> = HashSet::new();
    let mut vnodes = Vec::with_capacity(outline.root_children.len());
    for gnx in &outline.root_children {
        if let Some(vn) = build_leojs_vnode(outline, gnx, thin_roots, &mut written) {
            vnodes.push(vn);
        }
    }

    let mut tnodes = BTreeMap::new();
    for gnx in &written {
        if thin_roots.contains(gnx) {
            continue;
        }
        if let Some(n) = outline.nodes.get(gnx) {
            if !n.body.is_empty() {
                tnodes.insert(gnx.clone(), n.body.clone());
            }
        }
    }

    // A node's attributes are on its <t> element in a .leo file, and for a node of an @file
    // tree on its <v> element: both are the node's uAs, and .leojs has one place for them.
    // The nodes below a thin root are not in the file, but their attributes are: the external
    // file has no place for them, and Leo writes the attributes of every node here.
    let mut with_attrs: Vec<&str> = written.iter().map(|g| g.as_str()).collect();
    let mut below: Vec<&str> = thin_roots.iter().filter(|g| written.contains(*g)).map(|g| g.as_str()).collect();
    let mut seen: HashSet<&str> = written.iter().map(|g| g.as_str()).collect();
    while let Some(gnx) = below.pop() {
        let Some(n) = outline.nodes.get(gnx) else { continue };
        for child in &n.children {
            if seen.insert(child.as_str()) {
                with_attrs.push(child.as_str());
                below.push(child.as_str());
            }
        }
    }
    let mut uas = BTreeMap::new();
    for gnx in with_attrs {
        let Some(n) = outline.nodes.get(gnx) else { continue };
        // Not what Leo keeps on a <v> element for its own use (`FastRead.nativeVnodeAttributes`):
        // that is about the .leo file, not about the node.
        const NATIVE: [&str; 5] = ["descendentTnodeUnknownAttributes", "descendentVnodeUnknownAttributes", "expanded", "marks", "tnodeList"];
        let mut attrs = n.ua.clone();
        attrs.retain(|key, _| !NATIVE.contains(&key.as_str()));
        attrs.extend(n.tua.clone());
        if let Some(entry) = crate::ua::to_json(&attrs) {
            uas.insert(gnx.to_string(), entry);
        }
    }
    for (gnx, attrs) in later {
        if !outline.nodes.contains_key(gnx) {
            if let Some(entry) = crate::ua::to_json(attrs) {
                uas.insert(gnx.clone(), entry);
            }
        }
    }
    // Leo also writes, on a node's <v> element, the attributes of the nodes below it that the
    // .leo file may not hold (the tree of an @file node): by place under the node, or by gnx.
    // They go to those nodes, where the node does not have the attribute already.
    for gnx in &written {
        let Some(n) = outline.nodes.get(gnx) else { continue };
        let mut found: Vec<(String, serde_json::Value)> = Vec::new();
        if let Some(serde_json::Value::Object(by_place)) = n.ua.get("descendentVnodeUnknownAttributes").and_then(|t| crate::ua::unpickle_hex(t)) {
            for (place, attrs) in by_place {
                // "0" is the node itself, "0.2.1" the second child of its third child.
                let mut steps = place.split('.').map(|s| s.parse::<usize>().ok());
                if steps.next() != Some(Some(0)) {
                    continue;
                }
                let mut at = Some(gnx.clone());
                for step in steps {
                    at = at.and_then(|g| outline.nodes.get(&g)).and_then(|node| node.children.get(step?).cloned());
                }
                if let Some(at) = at {
                    found.push((at, attrs));
                }
            }
        }
        if let Some(serde_json::Value::Object(by_gnx)) = n.ua.get("descendentTnodeUnknownAttributes").and_then(|t| crate::ua::unpickle_hex(t)) {
            found.extend(by_gnx.into_iter().filter(|(g, _)| outline.nodes.contains_key(g)));
        }
        for (at, attrs) in found {
            let serde_json::Value::Object(attrs) = attrs else { continue };
            let entry = uas.entry(at).or_insert_with(|| serde_json::Value::Object(Default::default()));
            if let serde_json::Value::Object(entry) = entry {
                for (key, value) in attrs {
                    entry.entry(key).or_insert(value);
                }
            }
        }
    }
    uas.retain(|_, entry| entry.as_object().is_some_and(|m| !m.is_empty()));

    let file = LeoJsFile {
        leo_header: LeoJsHeader { file_format: 2 },
        vnodes,
        tnodes,
        uas,
    };

    serde_json::to_string_pretty(&file).map_err(|e| format!("Failed serializing .leojs: {e}"))
}

fn build_leojs_vnode(
    outline: &Outline,
    gnx: &str,
    thin_roots: &HashSet<String>,
    written: &mut HashSet<String>,
) -> Option<LeoJsVNode> {
    let node = outline.nodes.get(gnx)?;
    if !written.insert(gnx.to_string()) {
        // Clone occurrence: emit compact `{ "gnx": "..." }`
        return Some(LeoJsVNode {
            gnx: gnx.to_string(),
            vh: None,
            children: None,
        });
    }
    if thin_roots.contains(gnx) {
        return Some(LeoJsVNode {
            gnx: gnx.to_string(),
            vh: Some(node.headline.clone()),
            children: None,
        });
    }
    let mut children = Vec::new();
    for ch in &node.children {
        if let Some(cv) = build_leojs_vnode(outline, ch, thin_roots, written) {
            children.push(cv);
        }
    }
    Some(LeoJsVNode {
        gnx: gnx.to_string(),
        vh: Some(node.headline.clone()),
        children: if children.is_empty() {
            None
        } else {
            Some(children)
        },
    })
}

pub fn is_leojs_path(path: &str) -> bool {
    path.trim().to_lowercase().ends_with(".leojs")
}

/// A name that says the file is JSON: `.leojs`, and `.json` (a `.json` file holding XML could
/// be read by nothing but this program).
pub fn is_json_name(path: &str) -> bool {
    let lower = path.trim().to_lowercase();
    lower.ends_with(".leojs") || lower.ends_with(".json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_starter_outline_in_leojs_with_clones() {
        let orig = Outline::new_starter();
        let json = write_leojs(&orig).unwrap();
        let parsed = parse_leojs(&json).unwrap();

        assert_eq!(parsed.root_children, orig.root_children);
        assert_eq!(parsed.nodes.len(), orig.nodes.len());
        let g1 = parsed.gnx_at(&[1, 1]).unwrap();
        let g2 = parsed.gnx_at(&[2, 0]).unwrap();
        assert_eq!(g1, g2);
        assert!(parsed.is_clone(g1));
        for (gnx, orig_n) in &orig.nodes {
            let pn = parsed.nodes.get(gnx).unwrap();
            assert_eq!(pn.headline, orig_n.headline);
            assert_eq!(pn.body, orig_n.body);
            assert_eq!(pn.children, orig_n.children);
        }
    }

    #[test]
    fn user_attributes_go_between_leo_and_leojs() {
        // A .leo file as Leo writes it: an empty dict, a pickled dict, text, JSON, and a set
        // (which is no plain value).
        let set = "635f5f6275696c74696e5f5f0a7365740a7100285d71014b01617471025271032e";
        let leo = format!(r#"<?xml version="1.0" encoding="utf-8"?>
<leo_file xmlns:leo="https://leo-editor.github.io/leo-editor/namespaces/leo-python-editor/1.1" >
<leo_header file_format="2"/>
<vnodes>
<v t="a.1"><vh>one</vh></v>
<v t="a.2" descendentVnodeUnknownAttributes="7d71002858010000003071017d71025801000000757103580300000074776f7104735803000000302e3071057d71066803580500000062656c6f77710773752e"><vh>two</vh>
<v t="a.3"><vh>below</vh></v>
</v>
</vnodes>
<tnodes>
<t tx="a.1" annotate="7d71002e" icons="{set}" json_tags="[&quot;a&quot;,&quot;b&quot;]" prio="7d71002858010000006171015d71022858010000007871036803655801000000627104473fe0000000000000752e" str_note="as &lt;it&gt; is">body</t>
<t tx="a.2"></t>
<t tx="a.3"></t>
</tnodes>
</leo_file>
"#);
        let from_leo = crate::xml::parse_leo_xml(&leo).unwrap();
        let json = write_leojs(&from_leo).unwrap();
        let file: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(file["uas"], serde_json::json!({
            "a.1": {
                "annotate": {},
                "json_tags": ["a", "b"],
                "prio": {"a": ["x", "x"], "b": 0.5},
                "str_note": "as <it> is",
                crate::ua::KEPT_KEY: {"icons": set},
            },
            // What Leo wrote on the <v> element for the node and for the one below it.
            "a.2": {"u": "two"},
            "a.3": {"u": "below"},
        }));

        // Read from .leojs, the node has the same attributes, and a .leo file written from it
        // has the values Leo reads: the same text where the form is fixed, the same value where
        // it is a pickle.
        let from_leojs = parse_leojs(&json).unwrap();
        let (was, now) = (&from_leo.nodes["a.1"].tua, &from_leojs.nodes["a.1"].tua);
        assert_eq!(now.keys().collect::<Vec<_>>(), was.keys().collect::<Vec<_>>());
        for key in ["annotate", "icons", "json_tags", "str_note"] {
            assert_eq!(now[key], was[key], "{key}");
        }
        assert_eq!(crate::ua::to_json(now), crate::ua::to_json(was));
        assert_eq!(from_leojs.nodes["a.3"].tua["u"], "580500000062656c6f7771002e");
        assert_eq!(write_leojs(&from_leojs).unwrap(), json);

        // A .leojs file of Leo's with uas keeps them, and an outline without any has no `uas`.
        let theirs = r#"{"leoHeader":{"fileFormat":2},"vnodes":[{"gnx":"b.1","vh":"n"}],"tnodes":{},"uas":{"b.1":{"k":[1,2],"deep":{"x":null}}}}"#;
        let again: serde_json::Value = serde_json::from_str(&write_leojs(&parse_leojs(theirs).unwrap()).unwrap()).unwrap();
        assert_eq!(again["uas"], serde_json::json!({"b.1": {"k": [1, 2], "deep": {"x": null}}}));
        assert!(!write_leojs(&Outline::new_starter()).unwrap().contains("\"uas\""));
    }
}
