//! Leo's fundamental DAG data model: VNode, Position (path), Clones, Hoist, and Outline operations.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const HIDDEN_ROOT_GNX: &str = "hidden-root-vnode-gnx";

/// A unique path from the hidden root to a specific occurrence of a VNode in the outline.
/// Each element is a 0-based child index in its parent's `children` list.
/// Using index paths guarantees every clone occurrence has a distinct position identity.
pub type PosPath = Vec<usize>;

pub fn encode_pos(path: &[usize]) -> String {
    path.iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("/")
}

pub fn decode_pos(id: &str) -> Option<PosPath> {
    if id.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for part in id.split('/') {
        out.push(part.parse::<usize>().ok()?);
    }
    Some(out)
}

/// Core shared node in Leo's DAG. Multiple positions can point to the same VNode (Clones).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VNode {
    pub gnx: String,
    pub headline: String,
    pub body: String,
    pub children: Vec<String>,
    pub marked: bool,
    pub dirty: bool,
    /// Unknown XML attributes preserved for lossless .leo round-trips.
    #[serde(default)]
    pub ua: BTreeMap<String, String>,
}

impl VNode {
    pub fn new(gnx: impl Into<String>, headline: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            gnx: gnx.into(),
            headline: headline.into(),
            body: body.into(),
            children: Vec::new(),
            marked: false,
            dirty: false,
            ua: BTreeMap::new(),
        }
    }

    /// Returns the `@file`/`@clean`/`@edit`/`@auto`/`@auto-md` directive kind and relative path if present.
    pub fn at_file_directive(&self) -> Option<(&'static str, &str)> {
        let h = self.headline.trim();
        for prefix in ["@clean ", "@file ", "@edit ", "@auto-markdown ", "@auto-md ", "@auto "] {
            if let Some(rest) = h.strip_prefix(prefix) {
                let path = rest.trim();
                if !path.is_empty() {
                    return Some((prefix.trim(), path));
                }
            }
        }
        None
    }
}

/// Basic outline-local settings parsed from descendants of `@settings` nodes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutlineSettings {
    pub target_language: Option<String>,
    pub body_pane_wraps: Option<bool>,
    pub tab_width: Option<i32>,
}

/// Generates Leo-compatible global node indices: `<user>.<YYYYMMDDHHMMSS>.<seq>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GnxGenerator {
    pub user_id: String,
    pub last_timestamp: String,
    pub last_index: u64,
}

impl GnxGenerator {
    pub fn new(user_id: impl Into<String>) -> Self {
        Self {
            user_id: user_id.into(),
            last_timestamp: String::new(),
            last_index: 0,
        }
    }

    pub fn next(&mut self, existing: &HashMap<String, VNode>) -> String {
        let now = Utc::now().format("%Y%m%d%H%M%S").to_string();
        if now != self.last_timestamp {
            self.last_timestamp = now;
            self.last_index = 1;
        } else {
            self.last_index += 1;
        }
        loop {
            let candidate = format!("{}.{}.{}", self.user_id, self.last_timestamp, self.last_index);
            if !existing.contains_key(&candidate) && candidate != HIDDEN_ROOT_GNX {
                return candidate;
            }
            self.last_index += 1;
        }
    }
}

/// Serializable tree node view sent to the NSH Tree UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeNodeDto {
    pub id: String,
    pub gnx: String,
    pub label: String,
    pub is_clone: bool,
    pub is_dirty: bool,
    pub is_marked: bool,
    pub has_body: bool,
    pub is_at_file: bool,
    pub has_children: bool,
    pub children: Vec<TreeNodeDto>,
}

/// A `@button` script button discovered in the outline (with optional `@rclick` submenu items).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptButtonDto {
    pub index: usize,
    pub name: String,
    pub gnx: String,
    pub rclicks: Vec<ButtonChoiceDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonChoiceDto {
    pub name: String,
    pub gnx: String,
    pub children: Vec<ButtonChoiceDto>,
}

/// A `@command <name>` custom user command discovered in the outline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomCommandDto {
    pub name: String,
    pub gnx: String,
}

/// A `@chapter <name>` node under `@chapters`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterDto {
    pub name: String,
    pub pos_id: String,
}

/// Deep-copied subtree for Cut / Copy / Paste / Paste-as-Clone operations.
#[derive(Debug, Clone)]
pub struct SubtreeClip {
    pub root_gnx: String,
    pub nodes: HashMap<String, VNode>,
}

/// Snapshot of outline state stored in the undo/redo stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineSnapshot {
    pub nodes: HashMap<String, VNode>,
    pub root_children: Vec<String>,
    pub selected: PosPath,
    pub expanded_gnxs: HashSet<String>,
    pub hoist_stack: Vec<PosPath>,
}

/// The complete Leo outline document state.
#[derive(Debug, Clone)]
pub struct Outline {
    pub nodes: HashMap<String, VNode>,
    pub root_children: Vec<String>,
    pub selected: PosPath,
    pub expanded_gnxs: HashSet<String>,
    pub hoist_stack: Vec<PosPath>,
    pub gnx_gen: GnxGenerator,
    pub file_path: Option<String>,
    pub changed: bool,
    pub logs: Vec<String>,
}

impl Default for Outline {
    fn default() -> Self {
        Self::new_starter()
    }
}

impl Outline {
    /// Creates an empty outline with a single root node (enforcing Leo's non-empty invariant).
    pub fn new_empty() -> Self {
        let mut gnx_gen = GnxGenerator::new("leo");
        let mut nodes = HashMap::new();
        let gnx = gnx_gen.next(&nodes);
        nodes.insert(gnx.clone(), VNode::new(gnx.clone(), "New Outline", ""));
        Self {
            nodes,
            root_children: vec![gnx],
            selected: vec![0],
            expanded_gnxs: HashSet::new(),
            hoist_stack: Vec::new(),
            gnx_gen,
            file_path: None,
            changed: false,
            logs: vec!["Created new outline.".to_string()],
        }
    }

    /// Creates a rich starter outline demonstrating Leo's core features (Clones, @others, sections, syntax highlighting).
    pub fn new_starter() -> Self {
        let mut o = Self::new_empty();
        o.nodes.clear();
        o.root_children.clear();
        o.logs.clear();

        let g_welcome = o.alloc_node(
            "Welcome to Leo NSH",
            "# Leo NSH — Native Rust + NSH Rewrite of Leo Editor\n\n\
             Core features ready to use:\n\
             - DAG Outline with live Clones (try editing the cloned node under 'Shared Config' or 'Active View'!)\n\
             - Native .leo XML open & save (100% compatible with LeoPyRef.leo)\n\
             - External files: @edit, @file (sentinels), @clean (sentinel-free sync), @others & << section >>\n\
             - Unified Undo/Redo, Hoist/De-hoist, Global Search & Clone-Find\n\
             - Built-in Command Palette (Cmd/Ctrl+P) & Keyboard Shortcuts\n\n\
             @language markdown\n",
        );

        let g_project = o.alloc_node(
            "Project Demo",
            "@language rust\n// Top-level project notes.\n// Expand children to inspect sections and clones.\n",
        );

        let g_file = o.alloc_node(
            "@clean demo_app.rs",
            "@language rust\n// Generated by Leo NSH @clean\n<< imports >>\n\n@others\n\nfn main() {\n    greet(\"Leo NSH\");\n}\n",
        );

        let g_imports = o.alloc_node(
            "<< imports >>",
            "use std::collections::HashMap;\n",
        );

        let g_fn = o.alloc_node(
            "fn greet",
            "fn greet(name: &str) {\n    println!(\"Hello from {}!\", name);\n}\n",
        );

        let g_shared = o.alloc_node(
            "Shared Config (Clone Demo)",
            "@language json\n{\n  \"theme\": \"native\",\n  \"autoSave\": true,\n  \"indent\": 4\n}\n",
        );

        let g_view = o.alloc_node(
            "Active View (Clones)",
            "This subtree holds a live clone of 'Shared Config (Clone Demo)'.\n\
             Edit either node's headline or body and watch both stay in sync!\n",
        );

        o.nodes.get_mut(&g_file).unwrap().children = vec![g_imports.clone(), g_fn.clone()];
        o.nodes.get_mut(&g_project).unwrap().children = vec![g_file.clone(), g_shared.clone()];
        o.nodes.get_mut(&g_view).unwrap().children = vec![g_shared.clone()];

        o.root_children = vec![g_welcome, g_project.clone(), g_view.clone()];
        o.expanded_gnxs.insert(g_project);
        o.expanded_gnxs.insert(g_file);
        o.expanded_gnxs.insert(g_view);
        o.selected = vec![0];
        o.changed = false;
        o.logs.push("Leo NSH ready. Rust core + native NSH UI initialized.".to_string());
        o
    }

    pub fn alloc_node(&mut self, headline: impl Into<String>, body: impl Into<String>) -> String {
        let gnx = self.gnx_gen.next(&self.nodes);
        self.nodes.insert(gnx.clone(), VNode::new(gnx.clone(), headline, body));
        gnx
    }

    pub fn snapshot(&self) -> OutlineSnapshot {
        OutlineSnapshot {
            nodes: self.nodes.clone(),
            root_children: self.root_children.clone(),
            selected: self.selected.clone(),
            expanded_gnxs: self.expanded_gnxs.clone(),
            hoist_stack: self.hoist_stack.clone(),
        }
    }

    pub fn restore(&mut self, snap: OutlineSnapshot) {
        self.nodes = snap.nodes;
        self.root_children = snap.root_children;
        self.selected = snap.selected;
        self.expanded_gnxs = snap.expanded_gnxs;
        self.hoist_stack = snap.hoist_stack;
        self.ensure_non_empty();
        self.changed = true;
    }

    pub fn log(&mut self, msg: impl Into<String>) {
        self.logs.push(msg.into());
        if self.logs.len() > 200 {
            let drain = self.logs.len() - 200;
            self.logs.drain(0..drain);
        }
    }

    /// Ensures the outline always has at least one root node and a valid selected path.
    pub fn ensure_non_empty(&mut self) {
        if self.root_children.is_empty() {
            let gnx = self.alloc_node("newHeadline", "");
            self.root_children.push(gnx);
        }
        if self.gnx_at(&self.selected).is_none() {
            self.selected = vec![0];
        }
        let hoist_stack = std::mem::take(&mut self.hoist_stack);
        self.hoist_stack = hoist_stack
            .into_iter()
            .filter(|p| self.gnx_at(p).is_some())
            .collect();
    }

    /// Resolves a `PosPath` to the `gnx` at that position.
    pub fn gnx_at(&self, path: &[usize]) -> Option<&str> {
        if path.is_empty() {
            return None;
        }
        let mut gnx = self.root_children.get(path[0])?.as_str();
        for &idx in &path[1..] {
            let node = self.nodes.get(gnx)?;
            gnx = node.children.get(idx)?.as_str();
        }
        Some(gnx)
    }

    pub fn node_at(&self, path: &[usize]) -> Option<&VNode> {
        let gnx = self.gnx_at(path)?;
        self.nodes.get(gnx)
    }

    /// Counts how many parent-child edges point to each `gnx` in the entire outline.
    /// Any `gnx` with count > 1 is a Clone.
    pub fn ref_counts(&self) -> HashMap<String, usize> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for gnx in &self.root_children {
            *counts.entry(gnx.clone()).or_insert(0) += 1;
        }
        for node in self.nodes.values() {
            for child in &node.children {
                *counts.entry(child.clone()).or_insert(0) += 1;
            }
        }
        counts
    }

    pub fn is_clone(&self, gnx: &str) -> bool {
        self.ref_counts().get(gnx).copied().unwrap_or(0) > 1
    }

    /// Returns true if `ancestor_gnx` equals `target_gnx` or is an ancestor of `target_gnx`
    /// in the DAG, which prevents cycles when cloning or moving nodes.
    pub fn reaches(&self, start_gnx: &str, target_gnx: &str) -> bool {
        if start_gnx == target_gnx {
            return true;
        }
        let mut stack = vec![start_gnx];
        let mut visited = HashSet::new();
        while let Some(curr) = stack.pop() {
            if !visited.insert(curr) {
                continue;
            }
            if let Some(node) = self.nodes.get(curr) {
                for ch in &node.children {
                    if ch == target_gnx {
                        return true;
                    }
                    stack.push(ch.as_str());
                }
            }
        }
        false
    }

    /// Checks whether inserting `child_gnx` under `parent_path` (empty = root) would create a cycle.
    pub fn would_create_cycle(&self, parent_path: &[usize], child_gnx: &str) -> bool {
        // Every ancestor along parent_path would become an ancestor of child_gnx.
        // A cycle occurs iff child_gnx can already reach any ancestor on parent_path.
        for depth in 1..=parent_path.len() {
            if let Some(anc_gnx) = self.gnx_at(&parent_path[..depth]) {
                if self.reaches(child_gnx, anc_gnx) {
                    return true;
                }
            }
        }
        false
    }

    /// Removes any VNodes that are no longer reachable from `root_children`.
    pub fn garbage_collect(&mut self) {
        let mut reachable = HashSet::new();
        let mut stack: Vec<String> = self.root_children.clone();
        while let Some(gnx) = stack.pop() {
            if reachable.insert(gnx.clone()) {
                if let Some(node) = self.nodes.get(&gnx) {
                    for ch in &node.children {
                        stack.push(ch.clone());
                    }
                }
            }
        }
        self.nodes.retain(|gnx, _| reachable.contains(gnx));
        self.expanded_gnxs.retain(|gnx| reachable.contains(gnx));
    }

    fn children_list_mut(&mut self, parent_path: &[usize]) -> Option<&mut Vec<String>> {
        if parent_path.is_empty() {
            return Some(&mut self.root_children);
        }
        let parent_gnx = self.gnx_at(parent_path)?.to_string();
        self.nodes.get_mut(&parent_gnx).map(|n| &mut n.children)
    }

    fn children_list(&self, parent_path: &[usize]) -> Option<&[String]> {
        if parent_path.is_empty() {
            return Some(&self.root_children);
        }
        let parent_gnx = self.gnx_at(parent_path)?;
        self.nodes.get(parent_gnx).map(|n| n.children.as_slice())
    }

    /// Inserts a new sibling right after `pos` (or as first child if `pos` is expanded and has children,
    /// matching classic Leo `insert-node` behavior).
    pub fn insert_node(&mut self, pos: &[usize], headline: &str) -> Result<PosPath, String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let has_children = self
            .nodes
            .get(&gnx)
            .map(|n| !n.children.is_empty())
            .unwrap_or(false);

        if has_children && self.expanded_gnxs.contains(&gnx) {
            return self.insert_child_at(pos, 0, headline);
        }

        let parent_path = &pos[..pos.len() - 1];
        let insert_idx = pos[pos.len() - 1] + 1;
        let new_gnx = self.alloc_node(headline, "");
        if let Some(v) = self.nodes.get_mut(&new_gnx) {
            v.dirty = true;
        }
        let list = self
            .children_list_mut(parent_path)
            .ok_or("Invalid parent path")?;
        let idx = insert_idx.min(list.len());
        list.insert(idx, new_gnx);
        let mut new_path = parent_path.to_vec();
        new_path.push(idx);
        self.selected = new_path.clone();
        self.changed = true;
        Ok(new_path)
    }

    pub fn insert_child(&mut self, pos: &[usize], headline: &str) -> Result<PosPath, String> {
        let parent_gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let idx = self
            .nodes
            .get(&parent_gnx)
            .map(|n| n.children.len())
            .unwrap_or(0);
        self.insert_child_at(pos, idx, headline)
    }

    pub fn insert_child_at(
        &mut self,
        parent_pos: &[usize],
        idx: usize,
        headline: &str,
    ) -> Result<PosPath, String> {
        let parent_gnx = self.gnx_at(parent_pos).ok_or("Invalid parent")?.to_string();
        let new_gnx = self.alloc_node(headline, "");
        if let Some(v) = self.nodes.get_mut(&new_gnx) {
            v.dirty = true;
        }
        let node = self.nodes.get_mut(&parent_gnx).ok_or("Missing parent node")?;
        let bounded = idx.min(node.children.len());
        node.children.insert(bounded, new_gnx);
        node.dirty = true;
        self.expanded_gnxs.insert(parent_gnx);
        let mut new_path = parent_pos.to_vec();
        new_path.push(bounded);
        self.selected = new_path.clone();
        self.changed = true;
        Ok(new_path)
    }

    /// Creates a live Clone of `pos` as its immediate next sibling.
    pub fn clone_node(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let parent_path = &pos[..pos.len() - 1];
        if self.would_create_cycle(parent_path, &gnx) {
            return Err("Cannot clone node: would create cycle".to_string());
        }
        let insert_idx = pos[pos.len() - 1] + 1;
        let list = self
            .children_list_mut(parent_path)
            .ok_or("Invalid parent path")?;
        let idx = insert_idx.min(list.len());
        list.insert(idx, gnx.clone());
        if let Some(v) = self.nodes.get_mut(&gnx) {
            v.dirty = true;
        }
        let mut new_path = parent_path.to_vec();
        new_path.push(idx);
        self.selected = new_path.clone();
        self.changed = true;
        Ok(new_path)
    }

    /// Deletes the occurrence at `pos`. If it was a clone, other occurrences remain intact.
    pub fn delete_node(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        if self.gnx_at(pos).is_none() {
            return Err("Invalid position".to_string());
        }
        let parent_path = pos[..pos.len() - 1].to_vec();
        let idx = pos[pos.len() - 1];
        if parent_path.is_empty() && self.root_children.len() <= 1 {
            return Err("Cannot delete the only root node".to_string());
        }
        let list = self
            .children_list_mut(&parent_path)
            .ok_or("Invalid parent")?;
        list.remove(idx);
        let remaining = list.len();

        let next_sel = if remaining == 0 {
            if parent_path.is_empty() {
                vec![0]
            } else {
                parent_path
            }
        } else {
            let mut p = parent_path;
            p.push(idx.min(remaining - 1));
            p
        };

        self.garbage_collect();
        self.selected = next_sel.clone();
        self.ensure_non_empty();
        self.changed = true;
        Ok(self.selected.clone())
    }

    pub fn move_up(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        if self.gnx_at(pos).is_none() {
            return Err("Invalid position".to_string());
        }
        let idx = pos[pos.len() - 1];
        if idx == 0 {
            return Err("Already at top of siblings".to_string());
        }
        let parent_path = &pos[..pos.len() - 1];
        let list = self.children_list_mut(parent_path).ok_or("Invalid parent")?;
        list.swap(idx - 1, idx);
        let mut next = parent_path.to_vec();
        next.push(idx - 1);
        self.selected = next.clone();
        self.changed = true;
        Ok(next)
    }

    pub fn move_down(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        if self.gnx_at(pos).is_none() {
            return Err("Invalid position".to_string());
        }
        let idx = pos[pos.len() - 1];
        let parent_path = &pos[..pos.len() - 1];
        let list = self.children_list_mut(parent_path).ok_or("Invalid parent")?;
        if idx + 1 >= list.len() {
            return Err("Already at bottom of siblings".to_string());
        }
        list.swap(idx, idx + 1);
        let mut next = parent_path.to_vec();
        next.push(idx + 1);
        self.selected = next.clone();
        self.changed = true;
        Ok(next)
    }

    /// Moves `pos` out one level to become the next sibling of its parent.
    pub fn move_left(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        if pos.len() < 2 {
            return Err("Node is already at top level".to_string());
        }
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let parent_path = pos[..pos.len() - 1].to_vec();
        let grandparent_path = pos[..pos.len() - 2].to_vec();
        let parent_idx = pos[pos.len() - 2];
        let child_idx = pos[pos.len() - 1];

        if self.would_create_cycle(&grandparent_path, &gnx) {
            return Err("Cannot move left: would create cycle".to_string());
        }

        self.children_list_mut(&parent_path)
            .ok_or("Invalid parent")?
            .remove(child_idx);

        let gp_list = self
            .children_list_mut(&grandparent_path)
            .ok_or("Invalid grandparent")?;
        let insert_at = (parent_idx + 1).min(gp_list.len());
        gp_list.insert(insert_at, gnx);

        let mut next = grandparent_path;
        next.push(insert_at);
        self.selected = next.clone();
        self.changed = true;
        Ok(next)
    }

    /// Moves `pos` in one level to become the last child of its previous sibling.
    pub fn move_right(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let idx = pos[pos.len() - 1];
        if idx == 0 {
            return Err("No previous sibling to move under".to_string());
        }
        let parent_path = pos[..pos.len() - 1].to_vec();
        let mut prev_sib_path = parent_path.clone();
        prev_sib_path.push(idx - 1);
        let prev_sib_gnx = self
            .gnx_at(&prev_sib_path)
            .ok_or("Invalid previous sibling")?
            .to_string();

        if self.would_create_cycle(&prev_sib_path, &gnx) {
            return Err("Cannot move right: would create cycle".to_string());
        }

        self.children_list_mut(&parent_path)
            .ok_or("Invalid parent")?
            .remove(idx);

        let prev_node = self
            .nodes
            .get_mut(&prev_sib_gnx)
            .ok_or("Missing previous sibling node")?;
        let new_child_idx = prev_node.children.len();
        prev_node.children.push(gnx);
        self.expanded_gnxs.insert(prev_sib_gnx);

        let mut next = prev_sib_path;
        next.push(new_child_idx);
        self.selected = next.clone();
        self.changed = true;
        Ok(next)
    }

    /// Promotes all children of `pos` to become siblings immediately following `pos`.
    pub fn promote(&mut self, pos: &[usize]) -> Result<(), String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let parent_path = pos[..pos.len() - 1].to_vec();
        let idx = pos[pos.len() - 1];

        let children = self
            .nodes
            .get(&gnx)
            .ok_or("Missing node")?
            .children
            .clone();
        if children.is_empty() {
            return Err("Node has no children to promote".to_string());
        }
        for ch in &children {
            if self.would_create_cycle(&parent_path, ch) {
                return Err("Cannot promote: would create cycle".to_string());
            }
        }
        self.nodes.get_mut(&gnx).unwrap().children.clear();
        let list = self.children_list_mut(&parent_path).ok_or("Invalid parent")?;
        for (offset, ch) in children.into_iter().enumerate() {
            list.insert(idx + 1 + offset, ch);
        }
        self.changed = true;
        Ok(())
    }

    /// Demotes all following siblings of `pos` to become children of `pos`.
    pub fn demote(&mut self, pos: &[usize]) -> Result<(), String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let parent_path = pos[..pos.len() - 1].to_vec();
        let idx = pos[pos.len() - 1];

        let siblings_after: Vec<String> = {
            let list = self.children_list(&parent_path).ok_or("Invalid parent")?;
            if idx + 1 >= list.len() {
                return Err("No following siblings to demote".to_string());
            }
            list[idx + 1..].to_vec()
        };

        for sib in &siblings_after {
            if self.would_create_cycle(pos, sib) {
                return Err("Cannot demote: would create cycle".to_string());
            }
        }

        let list = self.children_list_mut(&parent_path).ok_or("Invalid parent")?;
        list.truncate(idx + 1);
        let node = self.nodes.get_mut(&gnx).ok_or("Missing node")?;
        node.children.extend(siblings_after);
        self.expanded_gnxs.insert(gnx);
        self.changed = true;
        Ok(())
    }

    pub fn set_headline(&mut self, pos: &[usize], headline: String) -> Result<(), String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let node = self.nodes.get_mut(&gnx).ok_or("Missing node")?;
        if node.headline != headline {
            node.headline = headline;
            node.dirty = true;
            self.changed = true;
        }
        Ok(())
    }

    pub fn set_body(&mut self, pos: &[usize], body: String) -> Result<(), String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let node = self.nodes.get_mut(&gnx).ok_or("Missing node")?;
        if node.body != body {
            node.body = body;
            node.dirty = true;
            self.changed = true;
        }
        Ok(())
    }

    pub fn toggle_mark(&mut self, pos: &[usize]) -> Result<bool, String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let node = self.nodes.get_mut(&gnx).ok_or("Missing node")?;
        node.marked = !node.marked;
        self.changed = true;
        Ok(node.marked)
    }

    pub fn hoist(&mut self, pos: &[usize]) -> Result<(), String> {
        if self.gnx_at(pos).is_none() {
            return Err("Invalid position".to_string());
        }
        self.hoist_stack.push(pos.to_vec());
        self.selected = pos.to_vec();
        Ok(())
    }

    pub fn dehoist(&mut self) -> bool {
        if let Some(prev) = self.hoist_stack.pop() {
            if self.gnx_at(&prev).is_some() {
                self.selected = prev;
            }
            true
        } else {
            false
        }
    }

    pub fn expand_all(&mut self) {
        for (gnx, node) in &self.nodes {
            if !node.children.is_empty() {
                self.expanded_gnxs.insert(gnx.clone());
            }
        }
    }

    pub fn collapse_all(&mut self) {
        self.expanded_gnxs.clear();
    }

    /// Expands all ancestors of `pos` so it is visible in the outline tree.
    pub fn reveal_position(&mut self, pos: &[usize]) {
        for depth in 1..pos.len() {
            if let Some(gnx) = self.gnx_at(&pos[..depth]) {
                self.expanded_gnxs.insert(gnx.to_string());
            }
        }
    }

    /// Parses basic Leo settings under any `@settings` node in the outline.
    pub fn parse_settings(&self) -> OutlineSettings {
        let mut settings = OutlineSettings::default();
        let mut in_settings_gnxs = Vec::new();
        for (_, gnx) in self.all_positions() {
            if let Some(n) = self.nodes.get(&gnx) {
                if n.headline.trim() == "@settings" {
                    in_settings_gnxs.push(gnx);
                }
            }
        }
        let mut stack = in_settings_gnxs;
        let mut seen = HashSet::new();
        while let Some(g) = stack.pop() {
            if !seen.insert(g.clone()) {
                continue;
            }
            if let Some(node) = self.nodes.get(&g) {
                let h = node.headline.trim();
                if let Some((lhs, rhs)) = h.split_once('=') {
                    let key = lhs.trim().to_lowercase();
                    let val = rhs.trim();
                    if key == "@string target_language" || key == "@string target-language" {
                        if !val.is_empty() {
                            settings.target_language = Some(normalize_editor_language(&val.to_lowercase()));
                        }
                    } else if key == "@bool body_pane_wraps" || key == "@bool body-pane-wraps" {
                        match val.to_lowercase().as_str() {
                            "true" | "1" => settings.body_pane_wraps = Some(true),
                            "false" | "0" => settings.body_pane_wraps = Some(false),
                            _ => {}
                        }
                    } else if key == "@int tab_width" || key == "@int tab-width" {
                        if let Ok(n) = val.parse::<i32>() {
                            if n != 0 {
                                settings.tab_width = Some(n.clamp(-16, 16));
                            }
                        }
                    }
                }
                for ch in &node.children {
                    stack.push(ch.clone());
                }
            }
        }
        settings
    }

    /// Detects the active programming language for `pos` by scanning `@language <lang>`
    /// directives or `@file`/`@clean`/`@edit` extensions up the ancestor chain,
    /// falling back to `@settings` -> `@string target_language`.
    pub fn detect_language(&self, pos: &[usize]) -> String {
        for depth in (1..=pos.len()).rev() {
            if let Some(node) = self.node_at(&pos[..depth]) {
                // 1. Check @language directive in body
                for line in node.body.lines() {
                    let trimmed = line.trim();
                    if let Some(rest) = trimmed.strip_prefix("@language ") {
                        let lang = rest.split_whitespace().next().unwrap_or("").to_lowercase();
                        if !lang.is_empty() {
                            return normalize_editor_language(&lang);
                        }
                    }
                }
                // 2. Check @file / @clean / @edit headline extension
                if let Some((_, path)) = node.at_file_directive() {
                    if let Some(ext) = path.rsplit('.').next() {
                        if ext != path {
                            return normalize_editor_language(&ext.to_lowercase());
                        }
                    }
                }
            }
        }
        self.parse_settings()
            .target_language
            .unwrap_or_else(|| "plain".to_string())
    }

    /// Iterates every position in outline pre-order (depth-first), with cycle guard.
    pub fn all_positions(&self) -> Vec<(PosPath, String)> {
        let mut out = Vec::new();
        for (i, gnx) in self.root_children.iter().enumerate() {
            let mut path = vec![i];
            let mut ancestors = HashSet::new();
            self.collect_positions(gnx, &mut path, &mut ancestors, &mut out);
        }
        out
    }

    fn collect_positions(
        &self,
        gnx: &str,
        path: &mut PosPath,
        ancestors: &mut HashSet<String>,
        out: &mut Vec<(PosPath, String)>,
    ) {
        if !ancestors.insert(gnx.to_string()) {
            return;
        }
        out.push((path.clone(), gnx.to_string()));
        if let Some(node) = self.nodes.get(gnx) {
            for (i, ch) in node.children.iter().enumerate() {
                path.push(i);
                self.collect_positions(ch, path, ancestors, out);
                path.pop();
            }
        }
        ancestors.remove(gnx);
    }

    /// Builds the nested tree DTO for NSH `<Tree>` (respecting active Hoist if any),
    /// plus the list of expanded position IDs.
    pub fn build_tree_view(&self) -> (Vec<TreeNodeDto>, Vec<String>) {
        let counts = self.ref_counts();
        let mut expanded_ids = Vec::new();
        let mut roots = Vec::new();

        if let Some(hoist_path) = self.hoist_stack.last() {
            if let Some(gnx) = self.gnx_at(hoist_path) {
                let mut ancestors = HashSet::new();
                if let Some(dto) = self.build_dto(
                    gnx,
                    hoist_path,
                    &counts,
                    &mut ancestors,
                    &mut expanded_ids,
                ) {
                    roots.push(dto);
                }
            }
        } else {
            for (i, gnx) in self.root_children.iter().enumerate() {
                let path = vec![i];
                let mut ancestors = HashSet::new();
                if let Some(dto) = self.build_dto(
                    gnx,
                    &path,
                    &counts,
                    &mut ancestors,
                    &mut expanded_ids,
                ) {
                    roots.push(dto);
                }
            }
        }

        (roots, expanded_ids)
    }

    fn build_dto(
        &self,
        gnx: &str,
        path: &[usize],
        counts: &HashMap<String, usize>,
        ancestors: &mut HashSet<String>,
        expanded_ids: &mut Vec<String>,
    ) -> Option<TreeNodeDto> {
        if !ancestors.insert(gnx.to_string()) {
            return None;
        }
        let node = self.nodes.get(gnx)?;
        let id = encode_pos(path);
        if self.expanded_gnxs.contains(gnx) && !node.children.is_empty() {
            expanded_ids.push(id.clone());
        }
        let mut children = Vec::with_capacity(node.children.len());
        for (i, ch_gnx) in node.children.iter().enumerate() {
            let mut ch_path = path.to_vec();
            ch_path.push(i);
            if let Some(ch_dto) = self.build_dto(ch_gnx, &ch_path, counts, ancestors, expanded_ids) {
                children.push(ch_dto);
            }
        }
        ancestors.remove(gnx);
        Some(TreeNodeDto {
            id,
            gnx: node.gnx.clone(),
            label: node.headline.clone(),
            is_clone: counts.get(gnx).copied().unwrap_or(0) > 1,
            is_dirty: node.dirty,
            is_marked: node.marked,
            has_body: !node.body.is_empty(),
            is_at_file: node.at_file_directive().is_some(),
            has_children: !node.children.is_empty(),
            children,
        })
    }

    /// Returns the breadcrumb path for `pos`, e.g. `/Project Demo/@clean demo_app.rs/fn greet`.
    pub fn breadcrumb_path(&self, pos: &[usize]) -> String {
        let mut parts = Vec::with_capacity(pos.len());
        for depth in 1..=pos.len() {
            if let Some(n) = self.node_at(&pos[..depth]) {
                parts.push(n.headline.as_str());
            }
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("/{}", parts.join("/"))
        }
    }

    /// Detects `@tabwidth <n>` up the ancestor chain (negative = spaces, positive = hard tabs; default -4).
    pub fn detect_tabwidth(&self, pos: &[usize]) -> i32 {
        for depth in (1..=pos.len()).rev() {
            if let Some(node) = self.node_at(&pos[..depth]) {
                for line in node.body.lines() {
                    if let Some(rest) = line.trim().strip_prefix("@tabwidth ") {
                        if let Ok(n) = rest.trim().parse::<i32>() {
                            if n != 0 {
                                return n.clamp(-16, 16);
                            }
                        }
                    }
                }
            }
        }
        self.parse_settings().tab_width.unwrap_or(-4)
    }

    /// Detects `@wrap` / `@nowrap` up the ancestor chain (falling back to `@settings` -> `@bool body_pane_wraps`).
    pub fn detect_wrap(&self, pos: &[usize]) -> bool {
        for depth in (1..=pos.len()).rev() {
            if let Some(node) = self.node_at(&pos[..depth]) {
                for line in node.body.lines() {
                    match line.trim() {
                        "@wrap" => return true,
                        "@nowrap" => return false,
                        _ => {}
                    }
                }
            }
        }
        self.parse_settings().body_pane_wraps.unwrap_or(false)
    }

    /// Returns all currently visible positions in pre-order (respecting `expanded_gnxs` & `hoist_stack`).
    pub fn visible_positions(&self) -> Vec<(PosPath, String)> {
        let mut out = Vec::new();
        if let Some(hoist_path) = self.hoist_stack.last() {
            if let Some(gnx) = self.gnx_at(hoist_path) {
                let mut path = hoist_path.clone();
                let mut ancestors = HashSet::new();
                self.collect_visible(gnx, &mut path, &mut ancestors, &mut out);
            }
        } else {
            for (i, gnx) in self.root_children.iter().enumerate() {
                let mut path = vec![i];
                let mut ancestors = HashSet::new();
                self.collect_visible(gnx, &mut path, &mut ancestors, &mut out);
            }
        }
        out
    }

    fn collect_visible(
        &self,
        gnx: &str,
        path: &mut PosPath,
        ancestors: &mut HashSet<String>,
        out: &mut Vec<(PosPath, String)>,
    ) {
        if !ancestors.insert(gnx.to_string()) {
            return;
        }
        out.push((path.clone(), gnx.to_string()));
        if self.expanded_gnxs.contains(gnx) {
            if let Some(node) = self.nodes.get(gnx) {
                for (i, ch) in node.children.iter().enumerate() {
                    path.push(i);
                    self.collect_visible(ch, path, ancestors, out);
                    path.pop();
                }
            }
        }
        ancestors.remove(gnx);
    }

    pub fn sort_siblings(&mut self, pos: &[usize]) -> Result<(), String> {
        if self.gnx_at(pos).is_none() {
            return Err("Invalid position".to_string());
        }
        let sel_gnx = self.gnx_at(pos).unwrap().to_string();
        let parent_path = pos[..pos.len() - 1].to_vec();
        let mut children = self
            .children_list(&parent_path)
            .ok_or("Invalid parent")?
            .to_vec();
        children.sort_by(|a, b| {
            let ha = self.nodes.get(a).map(|n| n.headline.to_lowercase()).unwrap_or_default();
            let hb = self.nodes.get(b).map(|n| n.headline.to_lowercase()).unwrap_or_default();
            ha.cmp(&hb)
        });
        let new_idx = children.iter().position(|g| g == &sel_gnx).unwrap_or(0);
        *self.children_list_mut(&parent_path).unwrap() = children;
        let mut next = parent_path;
        next.push(new_idx);
        self.selected = next;
        self.changed = true;
        Ok(())
    }

    pub fn sort_children(&mut self, pos: &[usize]) -> Result<(), String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let mut children = self.nodes.get(&gnx).ok_or("Missing node")?.children.clone();
        if children.len() < 2 {
            return Ok(());
        }
        children.sort_by(|a, b| {
            let ha = self.nodes.get(a).map(|n| n.headline.to_lowercase()).unwrap_or_default();
            let hb = self.nodes.get(b).map(|n| n.headline.to_lowercase()).unwrap_or_default();
            ha.cmp(&hb)
        });
        self.nodes.get_mut(&gnx).unwrap().children = children;
        self.changed = true;
        Ok(())
    }

    pub fn expand_all_subheads(&mut self, pos: &[usize]) {
        if let Some(root_gnx) = self.gnx_at(pos).map(|s| s.to_string()) {
            let mut stack = vec![root_gnx];
            let mut seen = HashSet::new();
            while let Some(g) = stack.pop() {
                if !seen.insert(g.clone()) {
                    continue;
                }
                if let Some(n) = self.nodes.get(&g) {
                    if !n.children.is_empty() {
                        self.expanded_gnxs.insert(g);
                        for ch in &n.children {
                            stack.push(ch.clone());
                        }
                    }
                }
            }
        }
    }

    pub fn contract_all_other_nodes(&mut self, pos: &[usize]) {
        self.expanded_gnxs.clear();
        self.reveal_position(pos);
    }

    pub fn expand_to_level(&mut self, max_level: usize) {
        self.expanded_gnxs.clear();
        for (path, gnx) in self.all_positions() {
            if path.len() <= max_level {
                if self.nodes.get(&gnx).map(|n| !n.children.is_empty()).unwrap_or(false) {
                    self.expanded_gnxs.insert(gnx);
                }
            }
        }
    }

    pub fn goto_next_visible(&mut self) -> bool {
        let vis = self.visible_positions();
        if let Some(idx) = vis.iter().position(|(p, _)| p == &self.selected) {
            if idx + 1 < vis.len() {
                self.selected = vis[idx + 1].0.clone();
                return true;
            }
        }
        false
    }

    pub fn goto_prev_visible(&mut self) -> bool {
        let vis = self.visible_positions();
        if let Some(idx) = vis.iter().position(|(p, _)| p == &self.selected) {
            if idx > 0 {
                self.selected = vis[idx - 1].0.clone();
                return true;
            }
        }
        false
    }

    pub fn contract_or_go_left(&mut self) -> bool {
        if let Some(gnx) = self.gnx_at(&self.selected).map(|s| s.to_string()) {
            let has_ch = self.nodes.get(&gnx).map(|n| !n.children.is_empty()).unwrap_or(false);
            if has_ch && self.expanded_gnxs.remove(&gnx) {
                return true;
            }
        }
        if self.selected.len() > 1 {
            self.selected.pop();
            return true;
        }
        false
    }

    pub fn expand_and_go_right(&mut self) -> bool {
        if let Some(gnx) = self.gnx_at(&self.selected).map(|s| s.to_string()) {
            let has_ch = self.nodes.get(&gnx).map(|n| !n.children.is_empty()).unwrap_or(false);
            if has_ch {
                if self.expanded_gnxs.insert(gnx) {
                    return true;
                }
                self.selected.push(0);
                return true;
            }
        }
        false
    }

    pub fn goto_first_node(&mut self) {
        if let Some(h) = self.hoist_stack.last().cloned() {
            self.selected = h;
        } else if !self.root_children.is_empty() {
            self.selected = vec![0];
        }
    }

    pub fn goto_last_node(&mut self) {
        let vis = self.visible_positions();
        if let Some((last, _)) = vis.last() {
            self.selected = last.clone();
        }
    }

    fn goto_next_matching<F: Fn(&VNode, &HashMap<String, usize>) -> bool>(&mut self, pred: F) -> bool {
        let all = self.all_positions();
        if all.is_empty() {
            return false;
        }
        let counts = self.ref_counts();
        let start = all
            .iter()
            .position(|(p, _)| p == &self.selected)
            .map(|i| i + 1)
            .unwrap_or(0);
        for offset in 0..all.len() {
            let idx = (start + offset) % all.len();
            let (ref path, ref gnx) = all[idx];
            if path == &self.selected {
                continue;
            }
            if let Some(node) = self.nodes.get(gnx) {
                if pred(node, &counts) {
                    let target = path.clone();
                    self.reveal_position(&target);
                    self.selected = target;
                    return true;
                }
            }
        }
        false
    }

    pub fn goto_next_marked(&mut self) -> bool {
        self.goto_next_matching(|n, _| n.marked)
    }

    pub fn goto_next_changed(&mut self) -> bool {
        self.goto_next_matching(|n, _| n.dirty)
    }

    pub fn goto_next_clone(&mut self) -> bool {
        let Some(cur_gnx) = self.gnx_at(&self.selected).map(|s| s.to_string()) else {
            return false;
        };
        self.goto_next_matching(|n, counts| n.gnx == cur_gnx && counts.get(&n.gnx).copied().unwrap_or(0) > 1)
    }

    pub fn mark_subheads(&mut self, pos: &[usize]) -> usize {
        let Some(root_gnx) = self.gnx_at(pos).map(|s| s.to_string()) else {
            return 0;
        };
        let mut stack = Vec::new();
        if let Some(r) = self.nodes.get(&root_gnx) {
            stack.extend(r.children.clone());
        }
        let mut seen = HashSet::new();
        let mut count = 0;
        while let Some(g) = stack.pop() {
            if !seen.insert(g.clone()) {
                continue;
            }
            if let Some(n) = self.nodes.get_mut(&g) {
                if !n.marked {
                    n.marked = true;
                    count += 1;
                }
                stack.extend(n.children.clone());
            }
        }
        if count > 0 {
            self.changed = true;
        }
        count
    }

    pub fn mark_changed_items(&mut self) -> usize {
        let mut count = 0;
        for n in self.nodes.values_mut() {
            if n.dirty && !n.marked {
                n.marked = true;
                count += 1;
            }
        }
        if count > 0 {
            self.changed = true;
        }
        count
    }

    pub fn unmark_all(&mut self) -> usize {
        let mut count = 0;
        for n in self.nodes.values_mut() {
            if n.marked {
                n.marked = false;
                count += 1;
            }
        }
        if count > 0 {
            self.changed = true;
        }
        count
    }

    /// Snapshots the subtree rooted at `pos` for Cut/Copy/Paste.
    pub fn copy_subtree(&self, pos: &[usize]) -> Option<SubtreeClip> {
        let root_gnx = self.gnx_at(pos)?.to_string();
        let mut map = HashMap::new();
        let mut stack = vec![root_gnx.clone()];
        while let Some(g) = stack.pop() {
            if map.contains_key(&g) {
                continue;
            }
            if let Some(n) = self.nodes.get(&g) {
                map.insert(g, n.clone());
                stack.extend(n.children.clone());
            }
        }
        Some(SubtreeClip { root_gnx, nodes: map })
    }

    /// Pastes a copied subtree after `pos` (either deep-cloned with fresh GNXs, or as a live Clone).
    pub fn paste_subtree(
        &mut self,
        pos: &[usize],
        clip: &SubtreeClip,
        as_clone: bool,
    ) -> Result<PosPath, String> {
        let parent_path = if pos.is_empty() {
            Vec::new()
        } else {
            pos[..pos.len() - 1].to_vec()
        };
        let insert_idx = if pos.is_empty() {
            self.root_children.len()
        } else {
            pos[pos.len() - 1] + 1
        };

        let pasted_root_gnx = if as_clone && self.nodes.contains_key(&clip.root_gnx) {
            if self.would_create_cycle(&parent_path, &clip.root_gnx) {
                return Err("Cannot paste as clone: would create cycle".to_string());
            }
            clip.root_gnx.clone()
        } else {
            // Deep copy with fresh GNXs (preserving internal clones inside the clipped subtree!)
            let mut gnx_map: HashMap<String, String> = HashMap::new();
            for old_gnx in clip.nodes.keys() {
                let new_gnx = self.gnx_gen.next(&self.nodes);
                // Reserve placeholder so subsequent next() calls don't collide
                self.nodes
                    .insert(new_gnx.clone(), VNode::new(new_gnx.clone(), "", ""));
                gnx_map.insert(old_gnx.clone(), new_gnx);
            }
            for (old_gnx, old_node) in &clip.nodes {
                let new_gnx = gnx_map[old_gnx].clone();
                let mut cloned = old_node.clone();
                cloned.gnx = new_gnx.clone();
                cloned.dirty = true;
                cloned.children = old_node
                    .children
                    .iter()
                    .filter_map(|c| gnx_map.get(c).cloned())
                    .collect();
                self.nodes.insert(new_gnx, cloned);
            }
            gnx_map
                .get(&clip.root_gnx)
                .cloned()
                .ok_or("Empty clipboard")?
        };

        let list = self
            .children_list_mut(&parent_path)
            .ok_or("Invalid parent path")?;
        let idx = insert_idx.min(list.len());
        list.insert(idx, pasted_root_gnx);
        let mut new_path = parent_path;
        new_path.push(idx);
        self.selected = new_path.clone();
        self.changed = true;
        Ok(new_path)
    }

    /// Scans the outline for `@button <name>` nodes and their `@rclick` submenus.
    pub fn scan_script_buttons(&self) -> Vec<ScriptButtonDto> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (_, gnx) in self.all_positions() {
            if !seen.insert(gnx.clone()) {
                continue;
            }
            if let Some(node) = self.nodes.get(&gnx) {
                let h = node.headline.trim();
                if let Some(rest) = h.strip_prefix("@button ") {
                    let name = rest.trim();
                    if !name.is_empty() {
                        let rclicks = self.collect_rclicks(&gnx);
                        out.push(ScriptButtonDto {
                            index: out.len(),
                            name: name.to_string(),
                            gnx: gnx.clone(),
                            rclicks,
                        });
                    }
                }
            }
        }
        out
    }

    fn collect_rclicks(&self, parent_gnx: &str) -> Vec<ButtonChoiceDto> {
        let mut out = Vec::new();
        if let Some(node) = self.nodes.get(parent_gnx) {
            for ch_gnx in &node.children {
                if let Some(ch) = self.nodes.get(ch_gnx) {
                    if ch.headline.trim().starts_with("@rclick") {
                        out.push(ButtonChoiceDto {
                            name: ch.headline.trim().to_string(),
                            gnx: ch_gnx.clone(),
                            children: self.collect_rclicks(ch_gnx),
                        });
                    }
                }
            }
        }
        out
    }

    /// Scans the outline for `@command <name>` custom user command nodes.
    pub fn scan_custom_commands(&self) -> Vec<CustomCommandDto> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (_, gnx) in self.all_positions() {
            if !seen.insert(gnx.clone()) {
                continue;
            }
            if let Some(node) = self.nodes.get(&gnx) {
                if let Some(rest) = node.headline.trim().strip_prefix("@command ") {
                    let name = rest.split("@key").next().unwrap_or(rest).trim();
                    if !name.is_empty() {
                        out.push(CustomCommandDto {
                            name: name.to_lowercase(),
                            gnx: gnx.clone(),
                        });
                    }
                }
            }
        }
        out
    }

    /// Scans `@chapters` nodes for `@chapter <name>` children.
    pub fn scan_chapters(&self) -> Vec<ChapterDto> {
        let mut out = Vec::new();
        for (path, gnx) in self.all_positions() {
            if let Some(n) = self.nodes.get(&gnx) {
                if n.headline.trim() == "@chapters" {
                    for (idx, ch_gnx) in n.children.iter().enumerate() {
                        if let Some(ch) = self.nodes.get(ch_gnx) {
                            if let Some(rest) = ch.headline.trim().strip_prefix("@chapter ") {
                                let name = rest.trim();
                                if !name.is_empty() {
                                    let mut ch_path = path.clone();
                                    ch_path.push(idx);
                                    out.push(ChapterDto {
                                        name: name.to_string(),
                                        pos_id: encode_pos(&ch_path),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// Selects a chapter by name (`"main"` returns to full outline).
    pub fn select_chapter(&mut self, name: &str) -> Result<(), String> {
        let target = name.trim();
        if target.eq_ignore_ascii_case("main") || target.is_empty() {
            self.hoist_stack.clear();
            self.ensure_non_empty();
            return Ok(());
        }
        let chapters = self.scan_chapters();
        let found = chapters
            .into_iter()
            .find(|c| c.name.eq_ignore_ascii_case(target))
            .ok_or_else(|| format!("Chapter not found: {target}"))?;
        let path = decode_pos(&found.pos_id).ok_or("Invalid chapter path")?;
        self.hoist_stack = vec![path.clone()];
        self.selected = path;
        Ok(())
    }

    /// Finds the first position of a given `gnx` in the outline.
    pub fn find_position_of_gnx(&self, target_gnx: &str) -> Option<PosPath> {
        self.all_positions()
            .into_iter()
            .find(|(_, g)| g == target_gnx)
            .map(|(p, _)| p)
    }
}

fn normalize_editor_language(raw: &str) -> String {
    match raw {
        "py" | "python" => "python",
        "rs" | "rust" => "rust",
        "ts" | "typescript" => "typescript",
        "tsx" => "tsx",
        "js" | "javascript" => "javascript",
        "jsx" => "jsx",
        "md" | "markdown" | "rest" | "rst" => "markdown",
        "json" => "json",
        "xml" | "leo" | "html" | "htm" => "xml",
        "css" => "css",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        "go" => "go",
        "sh" | "bash" | "zsh" | "shell" => "bash",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "sql" => "sql",
        _ => "plain",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_node_shares_vnode_and_syncs_edits() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "Original".into()).unwrap();
        o.set_body(&[0], "Body v1".into()).unwrap();

        let clone_pos = o.clone_node(&[0]).unwrap();
        assert_eq!(clone_pos, vec![1]);
        assert_eq!(o.gnx_at(&[0]), o.gnx_at(&[1]));
        assert!(o.is_clone(o.gnx_at(&[0]).unwrap()));

        // Edit via clone position -> original immediately reflects change!
        o.set_body(&[1], "Body v2".into()).unwrap();
        o.set_headline(&[1], "Renamed via clone".into()).unwrap();
        assert_eq!(o.node_at(&[0]).unwrap().body, "Body v2");
        assert_eq!(o.node_at(&[0]).unwrap().headline, "Renamed via clone");

        // Deleting one occurrence leaves the other intact
        o.delete_node(&[1]).unwrap();
        assert_eq!(o.root_children.len(), 1);
        assert_eq!(o.node_at(&[0]).unwrap().body, "Body v2");
        assert!(!o.is_clone(o.gnx_at(&[0]).unwrap()));
    }

    #[test]
    fn prevents_dag_cycle_on_move_right_into_clone() {
        let mut o = Outline::new_empty();
        let c1 = o.clone_node(&[0]).unwrap();
        assert_eq!(c1, vec![1]);
        // Moving clone [1] under its identical sibling [0] would create a self-cycle!
        assert!(o.move_right(&[1]).is_err());
    }

    #[test]
    fn move_promote_demote_operations() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "A".into()).unwrap();
        o.insert_node(&[0], "B").unwrap();
        o.insert_node(&[1], "C").unwrap();

        // Demote under A -> B and C become children of A
        o.demote(&[0]).unwrap();
        assert_eq!(o.root_children.len(), 1);
        assert_eq!(o.node_at(&[0, 0]).unwrap().headline, "B");
        assert_eq!(o.node_at(&[0, 1]).unwrap().headline, "C");

        // Move C up above B
        let moved = o.move_up(&[0, 1]).unwrap();
        assert_eq!(moved, vec![0, 0]);
        assert_eq!(o.node_at(&[0, 0]).unwrap().headline, "C");

        // Move C left out to root
        let left = o.move_left(&[0, 0]).unwrap();
        assert_eq!(left, vec![1]);
        assert_eq!(o.node_at(&[1]).unwrap().headline, "C");

        // Promote remaining child B out of A
        o.promote(&[0]).unwrap();
        assert_eq!(o.root_children.len(), 3);
        assert_eq!(o.node_at(&[1]).unwrap().headline, "B");
    }

    #[test]
    fn language_detection_inherits_from_ancestors() {
        let o = Outline::new_starter();
        // [1, 0, 1] is "fn greet" under "@clean demo_app.rs"
        assert_eq!(o.detect_language(&[1, 0, 1]), "rust");
        // [0] is "Welcome to Leo NSH" with @language markdown
        assert_eq!(o.detect_language(&[0]), "markdown");
    }

    #[test]
    fn parses_outline_at_settings_defaults() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "@settings".into()).unwrap();
        o.insert_child(&[0], "@string target_language = python").unwrap();
        o.insert_child(&[0], "@bool body_pane_wraps = True").unwrap();
        o.insert_child(&[0], "@int tab_width = -2").unwrap();
        let node = o.insert_node(&[0], "Plain Node").unwrap();
        assert_eq!(o.detect_language(&node), "python");
        assert!(o.detect_wrap(&node));
        assert_eq!(o.detect_tabwidth(&node), -2);
    }
}
