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
}

/// Parses a `.leojs` JSON string into an [`Outline`].
pub fn parse_leojs(json_str: &str) -> Result<Outline, String> {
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

    let mut outline = Outline::new_empty();
    outline.nodes = nodes.into_iter().collect();
    outline.root_children = root_children;
    outline.expanded_gnxs.clear();
    outline.selected = vec![0];
    outline.hoist_stack.clear();
    outline.changed = false;
    outline.logs.clear();
    outline.ensure_non_empty();
    Ok(outline)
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

/// Serializes an [`Outline`] to standard Leo `.leojs` JSON.
pub fn write_leojs(outline: &Outline) -> Result<String, String> {
    let mut written: HashSet<String> = HashSet::new();
    let mut vnodes = Vec::with_capacity(outline.root_children.len());
    for gnx in &outline.root_children {
        if let Some(vn) = build_leojs_vnode(outline, gnx, &mut written) {
            vnodes.push(vn);
        }
    }

    let mut tnodes = BTreeMap::new();
    for gnx in &written {
        if let Some(n) = outline.nodes.get(gnx) {
            if !n.body.is_empty() {
                tnodes.insert(gnx.clone(), n.body.clone());
            }
        }
    }

    let file = LeoJsFile {
        leo_header: LeoJsHeader { file_format: 2 },
        vnodes,
        tnodes,
    };

    serde_json::to_string_pretty(&file).map_err(|e| format!("Failed serializing .leojs: {e}"))
}

fn build_leojs_vnode(
    outline: &Outline,
    gnx: &str,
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
    let mut children = Vec::new();
    for ch in &node.children {
        if let Some(cv) = build_leojs_vnode(outline, ch, written) {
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
}
