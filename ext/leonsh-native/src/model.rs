//! Leo's fundamental DAG data model: VNode, Position (path), Clones, Hoist, and Outline operations.

use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const HIDDEN_ROOT_GNX: &str = "hidden-root-vnode-gnx";

/// The nodes of an outline, by gnx. A copy of the map shares its nodes with the original until
/// one of them is changed, which is what lets every undo step keep a whole outline: a step
/// costs the nodes that changed, not the outline.
pub type NodeMap = imbl::HashMap<String, VNode>;

/// Changes the nodes that `wanted` picks. The others are not touched, so they stay shared with
/// the undo steps.
pub fn update_nodes(nodes: &mut NodeMap, wanted: impl Fn(&VNode) -> bool, mut change: impl FnMut(&mut VNode)) -> usize {
    let keys: Vec<String> = nodes.iter().filter(|(_, n)| wanted(n)).map(|(k, _)| k.clone()).collect();
    for k in &keys {
        if let Some(n) = nodes.get_mut(k) {
            change(n);
        }
    }
    keys.len()
}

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
    /// Unknown attributes of the node's `<v>` element, preserved for lossless .leo round-trips.
    #[serde(default)]
    pub ua: BTreeMap<String, String>,
    /// Attributes of the node's `<t>` element: Leo keeps a node's uAs (`v.u`) there.
    #[serde(default)]
    pub tua: BTreeMap<String, String>,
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
            tua: BTreeMap::new(),
        }
    }

    pub(crate) fn is_ignored(&self) -> bool {
        self.headline.split_whitespace().next() == Some("@ignore")
            || (self.body.contains("@ignore") && self.body.lines().any(|l| l.trim() == "@ignore"))
    }

    pub(crate) fn command_name(&self) -> Option<&str> {
        let rest = self.headline.trim().strip_prefix("@command ")?;
        let name = rest.split("@key").next()?.trim();
        (!name.is_empty()).then_some(name)
    }

    /// Returns the `@file`/`@clean`/`@edit`/`@auto`/`@auto-md` directive kind and relative path if present.
    pub fn at_file_directive(&self) -> Option<(&'static str, &str)> {
        let h = self.headline.trim();
        for prefix in ["@clean ", "@file ", "@thin ", "@nosent ", "@edit ", "@auto-markdown ", "@auto-md ", "@auto "] {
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

/// One `@<kind> name = value` node under `@settings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingValue {
    /// `bool`, `int`, `float`, `string`, `color`, ... as the headline wrote it (without `@`).
    pub kind: String,
    /// The name as written.
    pub name: String,
    pub value: String,
}

/// Leo's way of comparing setting names: case, `-`, `_` and blanks do not count
/// (`tab_width`, `tab-width` and `TabWidth` are one setting).
pub fn canonical_setting_name(name: &str) -> String {
    name.chars().filter(|c| !matches!(c, '-' | '_') && !c.is_whitespace()).flat_map(|c| c.to_lowercase()).collect()
}

/// Settings in effect for an outline: those of its `@settings` trees, over the user's own
/// (which the app hands to the core) for the ones the core itself uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutlineSettings {
    pub gnx_kind: Option<GnxKind>,
    pub target_language: Option<String>,
    pub body_pane_wraps: Option<bool>,
    pub tab_width: Option<i32>,
    /// Every setting the outline's `@settings` trees define, by canonical name.
    pub values: BTreeMap<String, SettingValue>,
}

impl OutlineSettings {
    /// Takes one setting, if it is one the core uses and its value reads.
    pub fn take(&mut self, name: &str, value: &str) {
        let val = value.trim();
        match canonical_setting_name(name).as_str() {
            "gnxkind" => {
                self.gnx_kind = match val.to_ascii_lowercase().as_str() {
                    "uuid" => Some(GnxKind::Uuid),
                    "none" | "legacy" => Some(GnxKind::Legacy),
                    _ => None,
                };
            }
            "targetlanguage" => {
                if !val.is_empty() {
                    self.target_language = Some(normalize_editor_language(&val.to_lowercase()));
                }
            }
            "bodypanewraps" => match val.to_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => self.body_pane_wraps = Some(true),
                "false" | "0" | "no" | "off" => self.body_pane_wraps = Some(false),
                _ => {}
            },
            "tabwidth" => {
                if let Ok(n) = val.parse::<i32>() {
                    if n != 0 {
                        self.tab_width = Some(n.clamp(-16, 16));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Reads a setting's headline: `@bool name = value`, `@int name = 3`, `@string name = text`,
/// `@color name = #rrggbb`, also Leo's `@strings[a,b] name = a` and `@ints[1,2] name = 1`.
/// Gives the kind (without `@` and choices), the name and the value.
pub fn parse_setting_headline(headline: &str) -> Option<(String, String, String)> {
    let h = headline.trim();
    let rest = h.strip_prefix('@')?;
    let (lhs, value) = rest.split_once('=')?;
    let lhs = lhs.trim();
    let (kind_part, name) = match lhs.find(']') {
        // @strings[a, b] name
        Some(close) if lhs[..close].contains('[') => (&lhs[..=close], lhs[close + 1..].trim()),
        _ => lhs.split_once(char::is_whitespace).map(|(k, n)| (k, n.trim()))?,
    };
    let mut kind = kind_part.split('[').next().unwrap_or("").to_lowercase();
    if kind == "strings" {
        kind = "string".into();
    } else if kind == "ints" {
        kind = "int".into();
    }
    if !matches!(kind.as_str(), "bool" | "int" | "float" | "string" | "color" | "ratio" | "path" | "font") || name.is_empty() {
        return None;
    }
    Some((kind, name.to_string(), value.trim().to_string()))
}

/// A Leo-compatible fallback for new GNXs when LeoNSH has no configured leo_id.
/// Do not consult Leo Editor's separate identity file.
pub fn default_user_id() -> String {
    let clean = |raw: &str| -> String {
        raw.trim().chars().filter(|c| !c.is_whitespace() && !matches!(c, '.' | ',' | '"' | '\'')).collect()
    };
    for var in ["LEOID", "USER", "USERNAME", "LOGNAME"] {
        if let Ok(name) = std::env::var(var) {
            let id = clean(&name);
            if id.chars().count() >= 3 {
                return id;
            }
        }
    }
    "leo".to_string()
}

/// Leo's `@string gnx-kind`. LeoNSH defaults to independent UUIDs for offline edits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GnxKind {
    #[default]
    Uuid,
    Legacy,
}

/// State for Leo's legacy `<user>.<YYYYMMDDHHMMSS>.<seq>` format.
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

    pub fn next(&mut self, existing: &NodeMap, kind: GnxKind) -> String {
        if kind == GnxKind::Uuid {
            loop {
                let candidate = uuid::Uuid::new_v4().to_string();
                if !existing.contains_key(&candidate) {
                    return candidate;
                }
            }
        }
        let now = Local::now().format("%Y%m%d%H%M%S").to_string();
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

/// The effective script command shown in the minibuffer, including its source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomCommandDto {
    pub name: String,
    pub source: String,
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

// A trail names a position even when unrelated siblings are inserted or sorted.
type Trail = Vec<(String, usize)>;

/// Like Leo's v.expandedPositions, this is view state, not part of a VNode's content.
/// Only positions that differ from the GNX's default expansion need an entry.
type ExpansionOverrides = HashMap<String, HashSet<Trail>>;

/// Snapshot of outline state stored in the undo/redo stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineSnapshot {
    pub nodes: NodeMap,
    pub root_children: Vec<String>,
    pub selected: PosPath,
    pub expanded_gnxs: HashSet<String>,
    expansion_overrides: ExpansionOverrides,
    pub hoist_stack: Vec<PosPath>,
}

/// A headline is one line: line ends are taken out of it, as Leo's `v.setHeadString` does. (A
/// line end in a headline would break the sentinel line that carries it in an `@file`.)
pub fn one_line(headline: &str) -> String {
    if headline.contains(['\n', '\r']) {
        headline.replace(['\n', '\r'], "")
    } else {
        headline.to_string()
    }
}

/// The complete Leo outline document state.
#[derive(Debug, Clone)]
pub struct Outline {
    pub nodes: NodeMap,
    pub root_children: Vec<String>,
    pub selected: PosPath,
    pub expanded_gnxs: HashSet<String>,
    expansion_overrides: ExpansionOverrides,
    pub hoist_stack: Vec<PosPath>,
    pub gnx_gen: GnxGenerator,
    pub file_path: Option<String>,
    pub changed: bool,
    pub logs: Vec<String>,
    /// The user's own settings, used where the outline's `@settings` say nothing.
    pub defaults: OutlineSettings,
}

impl Default for Outline {
    fn default() -> Self {
        Self::new_starter()
    }
}

impl Outline {
    /// Creates an empty outline with a single root node (enforcing Leo's non-empty invariant).
    pub fn new_empty() -> Self {
        Self::new_empty_with_settings(default_user_id(), OutlineSettings::default())
    }

    pub(crate) fn new_empty_with_settings(user_id: String, defaults: OutlineSettings) -> Self {
        let mut gnx_gen = GnxGenerator::new(user_id);
        let mut nodes = NodeMap::new();
        let gnx = gnx_gen.next(&nodes, defaults.gnx_kind.unwrap_or_default());
        nodes.insert(gnx.clone(), VNode::new(gnx.clone(), "New Outline", ""));
        Self {
            nodes,
            root_children: vec![gnx],
            selected: vec![0],
            expanded_gnxs: HashSet::new(),
            expansion_overrides: HashMap::new(),
            hoist_stack: Vec::new(),
            gnx_gen,
            file_path: None,
            changed: false,
            logs: vec!["Created new outline.".to_string()],
            defaults,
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
        self.alloc_node_with_kind(self.gnx_kind(), headline, body)
    }

    pub(crate) fn gnx_kind(&self) -> GnxKind {
        self.parse_settings().gnx_kind.unwrap_or_default()
    }

    /// Resolve the setting once when importing many nodes into the same outline.
    pub(crate) fn alloc_node_with_kind(
        &mut self, kind: GnxKind, headline: impl Into<String>, body: impl Into<String>,
    ) -> String {
        let gnx = self.gnx_gen.next(&self.nodes, kind);
        let headline = one_line(&headline.into());
        self.nodes.insert(gnx.clone(), VNode::new(gnx.clone(), headline, body));
        gnx
    }

    pub fn snapshot(&self) -> OutlineSnapshot {
        OutlineSnapshot {
            nodes: self.nodes.clone(),
            root_children: self.root_children.clone(),
            selected: self.selected.clone(),
            expanded_gnxs: self.expanded_gnxs.clone(),
            expansion_overrides: self.expansion_overrides.clone(),
            hoist_stack: self.hoist_stack.clone(),
        }
    }

    /// A move is defined by visible rows, so a change in expansion or hoist
    /// can invalidate a pending edit even when the node map is unchanged.
    pub(crate) fn shares_snapshot(&self, snap: &OutlineSnapshot) -> bool {
        self.nodes.ptr_eq(&snap.nodes)
            && self.root_children == snap.root_children
            && self.selected == snap.selected
            && self.expanded_gnxs == snap.expanded_gnxs
            && self.expansion_overrides == snap.expansion_overrides
            && self.hoist_stack == snap.hoist_stack
    }

    pub fn restore(&mut self, snap: OutlineSnapshot) {
        self.nodes = snap.nodes;
        self.root_children = snap.root_children;
        self.selected = snap.selected;
        self.expanded_gnxs = snap.expanded_gnxs;
        self.expansion_overrides = snap.expansion_overrides;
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

    /// As [`Outline::ref_counts`], without copying the gnxs.
    pub fn ref_counts_ref(&self) -> HashMap<&str, usize> {
        let mut counts: HashMap<&str, usize> = HashMap::with_capacity(self.nodes.len());
        for gnx in &self.root_children {
            *counts.entry(gnx.as_str()).or_insert(0) += 1;
        }
        for node in self.nodes.values() {
            for child in &node.children {
                *counts.entry(child.as_str()).or_insert(0) += 1;
            }
        }
        counts
    }

    pub fn is_clone(&self, gnx: &str) -> bool {
        let mut count = self.root_children.iter().filter(|g| g.as_str() == gnx).count();
        for node in self.nodes.values() {
            count += node.children.iter().filter(|g| g.as_str() == gnx).count();
            if count > 1 {
                return true;
            }
        }
        false
    }

    /// Visits every node once, in outline order, at the first place it appears (a clone's
    /// other places are skipped). `visit` returns false to stop.
    pub fn walk_unique<'a>(&'a self, mut visit: impl FnMut(&[usize], &'a str, &'a VNode) -> bool) {
        fn go<'a>(
            o: &'a Outline,
            gnx: &'a str,
            path: &mut PosPath,
            seen: &mut HashSet<&'a str>,
            visit: &mut dyn FnMut(&[usize], &'a str, &'a VNode) -> bool,
        ) -> bool {
            if !seen.insert(gnx) {
                return true;
            }
            let Some(node) = o.nodes.get(gnx) else { return true };
            if !visit(path, gnx, node) {
                return false;
            }
            for (i, ch) in node.children.iter().enumerate() {
                path.push(i);
                let on = go(o, ch, path, seen, visit);
                path.pop();
                if !on {
                    return false;
                }
            }
            true
        }
        let mut seen: HashSet<&str> = HashSet::new();
        for (i, gnx) in self.root_children.iter().enumerate() {
            if !go(self, gnx, &mut vec![i], &mut seen, &mut visit) {
                return;
            }
        }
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
        self.expansion_overrides.retain(|gnx, _| reachable.contains(gnx));
    }

    /// Gives the node `old` the gnx `new` everywhere in the outline. Refused when `new` is taken.
    pub fn rename_gnx(&mut self, old: &str, new: &str) -> bool {
        if old == new || new.is_empty() || self.nodes.contains_key(new) {
            return false;
        }
        let Some(mut node) = self.nodes.remove(old) else {
            return false;
        };
        node.gnx = new.to_string();
        self.nodes.insert(new.to_string(), node);
        for g in self.root_children.iter_mut() {
            if g == old {
                *g = new.to_string();
            }
        }
        update_nodes(
            &mut self.nodes,
            |n| n.children.iter().any(|g| g == old),
            |n| {
                for g in n.children.iter_mut() {
                    if g == old {
                        *g = new.to_string();
                    }
                }
            },
        );
        if self.expanded_gnxs.remove(old) {
            self.expanded_gnxs.insert(new.to_string());
        }
        self.remap_expansions(|trail| {
            for (g, _) in trail {
                if g == old {
                    *g = new.to_string();
                }
            }
            true
        });
        true
    }

    /// After the tree changed under them: keeps the selection and the hoists on existing nodes.
    pub fn repair_positions(&mut self) {
        while self.selected.len() > 1 && self.gnx_at(&self.selected).is_none() {
            self.selected.pop();
        }
        self.ensure_non_empty();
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

    /// Whether `pos` is the node the outline is hoisted to. That node stays where it is: what
    /// would put a node beside it puts it inside, and what would take it away is refused (as
    /// Leo does: `c.insertHeadline`, `c.canClone`, `c.canDeleteHeadline`, `c.canMoveOutlineRight`).
    pub fn is_hoist_root(&self, pos: &[usize]) -> bool {
        self.hoist_stack.last().is_some_and(|h| h.as_slice() == pos)
    }

    /// The hoisted nodes as they can be found again after the outline changed: see `restore_hoist`.
    pub fn hoist_marks(&self) -> Vec<(PosPath, Option<Vec<(String, usize)>>)> {
        self.hoist_stack.iter().map(|p| (p.clone(), self.trail_of(p))).collect()
    }

    /// Puts each hoist back on the node it was on when `marks` were taken, wherever that node is
    /// now; a hoist whose node is gone ends, and those inside it with it. Does nothing when the
    /// hoists themselves changed since (hoist, dehoist).
    pub fn restore_hoist(&mut self, marks: Vec<(PosPath, Option<Vec<(String, usize)>>)>) {
        if marks.len() != self.hoist_stack.len() || marks.iter().zip(&self.hoist_stack).any(|((was, _), now)| was != now) {
            return;
        }
        let mut stack = Vec::with_capacity(marks.len());
        for (_, trail) in marks {
            match trail.and_then(|t| self.follow_trail(&t)) {
                Some(path) => stack.push(path),
                None => break,
            }
        }
        if stack != self.hoist_stack {
            self.hoist_stack = stack;
            // The selection stays inside what is shown.
            if let Some(top) = self.hoist_stack.last() {
                if !self.selected.starts_with(top) {
                    self.selected = top.clone();
                }
            }
        }
    }

    /// Inserts a new sibling right after `pos` (or as first child if `pos` is expanded and has children,
    /// matching classic Leo `insert-node` behavior). The node the outline is hoisted to gets it
    /// as its first child: beside it, it would not show.
    pub fn insert_node(&mut self, pos: &[usize], headline: &str) -> Result<PosPath, String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let has_children = self
            .nodes
            .get(&gnx)
            .map(|n| !n.children.is_empty())
            .unwrap_or(false);

        if (has_children && self.row_expanded(pos, &gnx)) || self.is_hoist_root(pos) {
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
        self.set_expanded(parent_pos, true);
        let mut new_path = parent_pos.to_vec();
        new_path.push(bounded);
        self.selected = new_path.clone();
        self.changed = true;
        Ok(new_path)
    }

    /// Creates a live Clone of `pos` as its immediate next sibling.
    pub fn clone_node(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        if self.is_hoist_root(pos) {
            return Err("Cannot clone the hoisted node: its clone would be outside the hoist".to_string());
        }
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
        self.new_clone_expansion(&new_path);
        self.selected = new_path.clone();
        self.changed = true;
        Ok(new_path)
    }

    /// Deletes the occurrence at `pos`. If it was a clone, other occurrences remain intact.
    pub fn delete_node(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        if self.gnx_at(pos).is_none() {
            return Err("Invalid position".to_string());
        }
        if self.hoist_stack.iter().any(|h| h.starts_with(pos)) {
            return Err("Cannot delete the hoisted node: de-hoist first".to_string());
        }
        let parent_path = pos[..pos.len() - 1].to_vec();
        let idx = pos[pos.len() - 1];
        if parent_path.is_empty() && self.root_children.len() <= 1 {
            return Err("Cannot delete the only root node".to_string());
        }
        let old = self.expansion_trail(pos);
        let list = self
            .children_list_mut(&parent_path)
            .ok_or("Invalid parent")?;
        list.remove(idx);
        let remaining = list.len();
        self.relocate_expansions(old, None);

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

    /// The nodes on the way to `pos`, each as its gnx and which of its siblings of that gnx it is
    /// (0 but for a node that stands more than once in one list): a way to name a place that
    /// still holds after nodes before it come and go. `follow_trail` finds the place again.
    pub fn trail_of(&self, pos: &[usize]) -> Option<Vec<(String, usize)>> {
        let mut trail = Vec::with_capacity(pos.len());
        let mut list: &[String] = &self.root_children;
        for &i in pos {
            let gnx = list.get(i)?;
            let nth = list[..i].iter().filter(|g| *g == gnx).count();
            trail.push((gnx.clone(), nth));
            list = &self.nodes.get(gnx)?.children;
        }
        Some(trail)
    }

    /// Where the place that `trail_of` named is now; `None` when a node on the way is gone.
    pub fn follow_trail(&self, trail: &[(String, usize)]) -> Option<PosPath> {
        let mut path = Vec::with_capacity(trail.len());
        let mut list: &[String] = &self.root_children;
        for (gnx, nth) in trail {
            let mut same = list.iter().enumerate().filter(|(_, g)| *g == gnx).map(|(i, _)| i);
            let first = same.next()?;
            // One of several equal siblings may have gone: the last of them stands in for it.
            let i = same.take(*nth).last().unwrap_or(first);
            path.push(i);
            list = &self.nodes.get(gnx)?.children;
        }
        Some(path)
    }

    fn expansion_trail(&self, pos: &[usize]) -> Option<Trail> {
        if self.expansion_overrides.is_empty() {
            return None;
        }
        self.trail_of(pos)
    }

    fn remap_expansions(&mut self, mut keep: impl FnMut(&mut Trail) -> bool) {
        for mut trail in std::mem::take(&mut self.expansion_overrides).into_values().flatten() {
            if keep(&mut trail) {
                let gnx = &trail.last().unwrap().0;
                self.expansion_overrides.entry(gnx.clone()).or_default().insert(trail);
            }
        }
    }

    /// Move the subtree's view state with it. Only equal-GNX siblings change
    /// their ordinal in a trail when a link is removed or inserted.
    fn relocate_expansions(&mut self, old: Option<Trail>, new: Option<Trail>) {
        if self.expansion_overrides.is_empty() {
            return;
        }
        self.remap_expansions(|trail| {
            if let Some(old) = &old && trail.starts_with(old) {
                let Some(new) = &new else { return false };
                trail.splice(..old.len(), new.iter().cloned());
                return true;
            }
            for (link, inserting) in [(&old, false), (&new, true)] {
                let Some(((gnx, nth), parent)) = link.as_ref().and_then(|t| t.split_last()) else {
                    continue;
                };
                if !trail.starts_with(parent) {
                    continue;
                }
                let Some((g, i)) = trail.get_mut(parent.len()) else { continue };
                if g != gnx {
                    continue;
                }
                if inserting && *i >= *nth {
                    *i += 1;
                } else if !inserting && *i > *nth {
                    *i -= 1;
                }
            }
            true
        });
    }

    fn new_clone_expansion(&mut self, pos: &[usize]) {
        self.relocate_expansions(None, self.expansion_trail(pos));
        self.set_expanded(pos, false);
    }

    /// Takes the node at `pos` out of its parent and puts it at `index` among the children of
    /// `new_parent` (an empty path: the top level). Returns where it now is.
    fn relocate(&mut self, pos: &[usize], new_parent: &[usize], index: usize) -> Result<PosPath, String> {
        let gnx = self.gnx_at(pos).ok_or("Invalid position")?.to_string();
        let old_parent = pos[..pos.len() - 1].to_vec();
        let old_idx = pos[pos.len() - 1];
        if new_parent.starts_with(pos) {
            return Err("Cannot move a node into itself".to_string());
        }
        let same_parent = old_parent == new_parent;
        if !same_parent && self.would_create_cycle(new_parent, &gnx) {
            return Err("Cannot move: would create cycle".to_string());
        }
        if !new_parent.is_empty() && self.gnx_at(new_parent).is_none() {
            return Err("Invalid new parent".to_string());
        }
        // Taking the node out shifts what came after it in its list. A clone of the old parent
        // shows that same list, so every step of the way to the new parent that goes through
        // the list is put right, wherever it is in the outline, and so is the index when the
        // node stays in the list. (`None`: the list of the top level.)
        let owner = |o: &Self, parent: &[usize]| if parent.is_empty() { None } else { o.gnx_at(parent).map(str::to_string) };
        let left = owner(self, &old_parent);
        let mut parent = new_parent.to_vec();
        for depth in 0..parent.len() {
            if owner(self, &new_parent[..depth]) == left && parent[depth] > old_idx {
                parent[depth] -= 1;
            }
        }
        let mut index = index;
        if owner(self, new_parent) == left && index > old_idx {
            index -= 1;
        }
        let old = self.expansion_trail(pos);
        self.children_list_mut(&old_parent).ok_or("Invalid parent")?.remove(old_idx);
        let list = self.children_list_mut(&parent).ok_or("Invalid new parent")?;
        let index = index.min(list.len());
        list.insert(index, gnx);
        let mut next = parent;
        next.push(index);
        self.relocate_expansions(old, self.expansion_trail(&next));
        self.selected = next.clone();
        self.changed = true;
        Ok(next)
    }

    fn is_open_parent(&self, pos: &[usize]) -> bool {
        match self.gnx_at(pos) {
            Some(g) => self.row_expanded(pos, g) && self.nodes.get(g).is_some_and(|n| !n.children.is_empty()),
            None => false,
        }
    }

    /// Leo's `move-outline-up`: the node goes one line up in the outline as shown, changing
    /// level when the line above belongs to another parent.
    pub fn move_up(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        if self.gnx_at(pos).is_none() {
            return Err("Invalid position".to_string());
        }
        self.reveal_position(pos); // The move is by lines shown, so the node's line must show.
        let vis: Vec<PosPath> = self.visible_positions().into_iter().map(|(p, _)| p).collect();
        let i = vis.iter().position(|p| p.as_slice() == pos).ok_or("Node is not visible")?;
        let hoisted = !self.hoist_stack.is_empty();
        if i == 0 || (hoisted && i == 1) {
            return Err("Already at the top".to_string());
        }
        if i == 1 {
            return self.relocate(pos, &[], 0); // Above the first node: it becomes the first node.
        }
        let back2 = vis[i - 2].clone();
        if self.is_open_parent(&back2) {
            self.relocate(pos, &back2, 0)
        } else {
            let idx = back2[back2.len() - 1];
            let parent = back2[..back2.len() - 1].to_vec();
            self.relocate(pos, &parent, idx + 1)
        }
    }

    /// Leo's `move-outline-down`: the node goes below the next line that is not its own,
    /// becoming the first child of that node when it is open.
    pub fn move_down(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        if self.gnx_at(pos).is_none() {
            return Err("Invalid position".to_string());
        }
        self.reveal_position(pos); // The move is by lines shown, so the node's line must show.
        let vis: Vec<PosPath> = self.visible_positions().into_iter().map(|(p, _)| p).collect();
        let i = vis.iter().position(|p| p.as_slice() == pos).ok_or("Node is not visible")?;
        let Some(next) = vis[i + 1..].iter().find(|p| !p.starts_with(pos)).cloned() else {
            return Err("Already at the bottom".to_string());
        };
        if let Some(hoist) = self.hoist_stack.last() {
            if !next.starts_with(hoist) || next.len() == hoist.len() {
                return Err("Already at the bottom".to_string());
            }
        }
        if self.is_open_parent(&next) {
            self.relocate(pos, &next, 0)
        } else {
            let idx = next[next.len() - 1];
            let parent = next[..next.len() - 1].to_vec();
            self.relocate(pos, &parent, idx + 1)
        }
    }

    /// Moves `pos` out one level to become the next sibling of its parent.
    pub fn move_left(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        if pos.len() < 2 {
            return Err("Node is already at top level".to_string());
        }
        // Leo's c.canMoveOutlineLeft: a node may not leave the hoisted tree.
        if let Some(hoist) = self.hoist_stack.last() {
            if !(pos.starts_with(hoist) && pos.len() >= hoist.len() + 2) {
                return Err("Cannot move left: the node would leave the hoisted tree".to_string());
            }
        }
        let parent_idx = pos[pos.len() - 2];
        self.relocate(pos, &pos[..pos.len() - 2], parent_idx + 1)
    }

    /// Make the node the last child of its previous sibling.
    pub fn move_right(&mut self, pos: &[usize]) -> Result<PosPath, String> {
        self.gnx_at(pos).ok_or("Invalid position")?;
        let idx = pos[pos.len() - 1];
        if self.is_hoist_root(pos) {
            return Err("Cannot move the hoisted node".to_string());
        }
        if idx == 0 {
            return Err("No previous sibling to move under".to_string());
        }
        let mut prev_sib_path = pos.to_vec();
        *prev_sib_path.last_mut().unwrap() -= 1;
        let index = self.node_at(&prev_sib_path).ok_or("Invalid previous sibling")?.children.len();
        let next = self.relocate(pos, &prev_sib_path, index)?;
        self.set_expanded(&prev_sib_path, true);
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
        self.set_expanded(pos, true);
        self.changed = true;
        Ok(())
    }

    pub fn set_headline(&mut self, pos: &[usize], headline: String) -> Result<(), String> {
        let headline = one_line(&headline);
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

    fn row_expanded(&self, pos: &[usize], gnx: &str) -> bool {
        let default = self.expanded_gnxs.contains(gnx);
        match self.expansion_overrides.get(gnx) {
            Some(rows) if self.trail_of(pos).is_some_and(|t| rows.contains(&t)) => !default,
            _ => default,
        }
    }

    pub(crate) fn is_expanded(&self, pos: &[usize]) -> bool {
        self.gnx_at(pos).is_some_and(|g| self.row_expanded(pos, g))
    }

    pub(crate) fn set_expanded(&mut self, pos: &[usize], open: bool) {
        let Some(gnx) = self.gnx_at(pos) else { return };
        if self.row_expanded(pos, gnx) != open {
            let cloned = self.is_clone(gnx);
            self.set_row_expanded(pos, gnx.to_owned(), cloned, open);
        }
    }

    fn set_row_expanded(&mut self, pos: &[usize], gnx: String, cloned: bool, open: bool) {
        if !cloned {
            self.expansion_overrides.remove(&gnx);
            if open {
                self.expanded_gnxs.insert(gnx);
            } else {
                self.expanded_gnxs.remove(&gnx);
            }
        } else if let Some(trail) = self.trail_of(pos) {
            if open != self.expanded_gnxs.contains(&gnx) {
                self.expansion_overrides.entry(gnx).or_default().insert(trail);
            } else if let Some(rows) = self.expansion_overrides.get_mut(&gnx) {
                rows.remove(&trail);
                if rows.is_empty() {
                    self.expansion_overrides.remove(&gnx);
                }
            }
        }
    }

    pub fn expand_all(&mut self) {
        self.expansion_overrides.clear();
        for (gnx, node) in &self.nodes {
            if !node.children.is_empty() {
                self.expanded_gnxs.insert(gnx.clone());
            }
        }
    }

    pub fn collapse_all(&mut self) {
        self.expansion_overrides.clear();
        self.expanded_gnxs.clear();
    }

    /// Expands only the ancestors along the requested route through the outline.
    pub fn reveal_position(&mut self, pos: &[usize]) {
        for depth in 1..pos.len() {
            self.set_expanded(&pos[..depth], true);
        }
    }

    /// A regenerated Markdown subtree has new GNXs. Use a headline trail
    /// only for navigation, and only where both trees have unique matches.
    #[cfg(feature = "sync")]
    fn imported_position(&self, old: &Self, pos: &[usize]) -> Option<PosPath> {
        let depth = (1..pos.len()).find(|&d| {
            matches!(old.node_at(&pos[..d]).and_then(|n| n.at_file_directive()), Some(("@auto-md" | "@auto-markdown", _)))
        })?;
        let root = &pos[..depth];
        let mut next = self.follow_trail(&old.trail_of(root)?)?;
        if self.node_at(&next)?.headline != old.node_at(root)?.headline {
            return None;
        }
        for d in depth..pos.len() {
            let title = &old.node_at(&pos[..=d])?.headline;
            let unique = |o: &Self, parent: &[usize]| {
                let mut hits = o.node_at(parent)?.children.iter().enumerate()
                    .filter(|(_, id)| &o.nodes[*id].headline == title);
                let index = hits.next()?.0;
                hits.next().is_none().then_some(index)
            };
            unique(old, &pos[..d])?;
            next.push(unique(self, &next)?);
        }
        Some(next)
    }

    /// Reuse local view state across a content-only sync. A trail includes
    /// clone ordinals, so inserting a sibling doesn't jump to the first clone.
    #[cfg(feature = "sync")]
    pub(crate) fn restore_sync_view(&mut self, old: &Self) {
        let locate = |pos: &[usize]| {
            old.trail_of(pos).and_then(|t| self.follow_trail(&t))
                .or_else(|| self.find_position_of_gnx(old.gnx_at(pos)?))
                .or_else(|| self.imported_position(old, pos))
        };
        let selected = locate(&old.selected);
        let hoists = old.hoist_stack.iter().map_while(|p| locate(p)).collect::<Vec<_>>();
        self.expanded_gnxs.retain(|g| !old.nodes.contains_key(g));
        self.expanded_gnxs.extend(old.expanded_gnxs.iter().filter(|g| self.nodes.contains_key(*g)).cloned());
        self.expansion_overrides = old.expansion_overrides.clone();
        self.expansion_overrides.retain(|g, _| self.nodes.contains_key(g));
        if let Some(pos) = selected {
            self.hoist_stack = hoists.into_iter().take_while(|h| pos.starts_with(h)).collect();
            self.reveal_position(&pos);
            self.selected = pos;
        }
    }

    /// The settings in effect: the outline's own (`@settings` trees), then the user's.
    pub fn parse_settings(&self) -> OutlineSettings {
        let mut settings = self.own_settings();
        settings.gnx_kind = settings.gnx_kind.or(self.defaults.gnx_kind);
        if settings.target_language.is_none() {
            settings.target_language = self.defaults.target_language.clone();
        }
        if settings.body_pane_wraps.is_none() {
            settings.body_pane_wraps = self.defaults.body_pane_wraps;
        }
        if settings.tab_width.is_none() {
            settings.tab_width = self.defaults.tab_width;
        }
        settings
    }

    /// The settings the outline itself defines: every `@<kind> name = value` node under an
    /// `@settings` node. Where a name is defined twice, the last in outline order counts, as in
    /// Leo (each definition replaces the one before).
    pub fn own_settings(&self) -> OutlineSettings {
        let mut settings = OutlineSettings::default();
        self.visit_settings(|node| {
            if let Some((kind, name, value)) = parse_setting_headline(&node.headline) {
                let key = canonical_setting_name(&name);
                if !key.is_empty() {
                    settings.take(&name, &value);
                    settings.values.insert(key, SettingValue { kind, name, value });
                }
            }
        });
        settings
    }

    pub(crate) fn visit_settings(&self, mut visit: impl FnMut(&VNode)) {
        // The @settings nodes of the outline, in outline order.
        let mut roots: Vec<String> = Vec::new();
        {
            let mut walk: Vec<&str> = self.root_children.iter().rev().map(|g| g.as_str()).collect();
            let mut visited: HashSet<&str> = HashSet::new();
            while let Some(g) = walk.pop() {
                if !visited.insert(g) {
                    continue;
                }
                if let Some(n) = self.nodes.get(g) {
                    if n.headline.split_whitespace().next() == Some("@ignore") {
                        continue;
                    }
                    if n.headline.trim() == "@settings" {
                        roots.push(g.to_string());
                    } else {
                        walk.extend(n.children.iter().rev().map(|c| c.as_str()));
                    }
                }
            }
        }
        let mut stack: Vec<String> = roots.into_iter().rev().collect();
        let mut seen = HashSet::new();
        while let Some(g) = stack.pop() {
            if !seen.insert(g.clone()) {
                continue;
            }
            let Some(node) = self.nodes.get(&g) else { continue };
            // Leo leaves out what is under @ignore.
            if node.headline.split_whitespace().next() == Some("@ignore") {
                continue;
            }
            visit(node);
            for ch in node.children.iter().rev() {
                stack.push(ch.clone());
            }
        }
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
    /// The outline as the tree view needs it: the rows that show (every ancestor open), each
    /// with its children, so that a closed node can be opened. What lies deeper inside closed
    /// nodes is left out, which keeps this small however large the outline is. The nodes on
    /// the way to the selected node are always there.
    pub fn build_tree_view(&self) -> (Vec<TreeNodeDto>, Vec<String>) {
        let counts = self.ref_counts_ref();
        let mut expanded_ids = Vec::new();
        let mut roots = Vec::new();
        let mut ancestors: HashSet<&str> = HashSet::new();

        if let Some(hoist_path) = self.hoist_stack.last() {
            if let Some(gnx) = self.gnx_at(hoist_path) {
                let mut path = hoist_path.clone();
                if let Some(dto) = self.build_dto(gnx, &mut path, &counts, &mut ancestors, &mut expanded_ids, true) {
                    roots.push(dto);
                }
            }
        } else {
            for (i, gnx) in self.root_children.iter().enumerate() {
                let mut path = vec![i];
                if let Some(dto) = self.build_dto(gnx, &mut path, &counts, &mut ancestors, &mut expanded_ids, true) {
                    roots.push(dto);
                }
            }
        }

        (roots, expanded_ids)
    }

    /// `shown`: the node's row shows, or the node is on the way to the selected node.
    fn build_dto<'a>(
        &'a self,
        gnx: &'a str,
        path: &mut PosPath,
        counts: &HashMap<&str, usize>,
        ancestors: &mut HashSet<&'a str>,
        expanded_ids: &mut Vec<String>,
        shown: bool,
    ) -> Option<TreeNodeDto> {
        if !ancestors.insert(gnx) {
            return None;
        }
        let node = self.nodes.get(gnx)?;
        let id = encode_pos(path);
        let open = !node.children.is_empty() && self.row_expanded(path, gnx);
        if open && shown {
            expanded_ids.push(id.clone());
        }
        let mut children = Vec::new();
        if shown {
            children.reserve(node.children.len());
            for (i, ch_gnx) in node.children.iter().enumerate() {
                path.push(i);
                let child_shown = open || self.selected.starts_with(path);
                if let Some(ch_dto) = self.build_dto(ch_gnx, path, counts, ancestors, expanded_ids, child_shown) {
                    children.push(ch_dto);
                }
                path.pop();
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

    /// Takes the tree view's list of open rows: the rows that show are opened or closed to
    /// match it. Nodes inside closed nodes are not in the view, and keep their state.
    pub fn set_expanded_rows(&mut self, open_ids: &HashSet<String>) {
        let mut changes = Vec::new();
        let mut closed: Option<PosPath> = None;
        for (path, gnx) in self.visible_positions() {
            // A tree can drop all descendant IDs when a branch closes.
            if closed.as_ref().is_some_and(|p| path.starts_with(p)) {
                continue;
            }
            let open = open_ids.contains(&encode_pos(&path));
            if open != self.row_expanded(&path, &gnx) {
                if !open {
                    closed = Some(path.clone());
                }
                changes.push((path, open));
            }
        }
        // Compare all rows against the same pre-click state. Ordinary children of
        // a cloned parent can appear twice without being clones themselves.
        for (path, open) in changes {
            self.set_expanded(&path, open);
        }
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

    /// Leo's getWrap checks each position before its ancestors, headline before body.
    /// Return the controlling directive so the UI can explain a locked preference.
    pub fn detect_wrap(&self, pos: &[usize]) -> (bool, Option<&'static str>) {
        for depth in (1..=pos.len()).rev() {
            if let Some(node) = self.node_at(&pos[..depth]) {
                for text in [&node.headline, &node.body] {
                    if !text.contains('@') { continue; }
                    let mut nowrap = false;
                    for line in text.lines() {
                        match line.split_whitespace().next() {
                            Some("@wrap") => return (true, Some("@wrap")),
                            Some("@nowrap") => nowrap = true,
                            _ => {}
                        }
                    }
                    if nowrap { return (false, Some("@nowrap")); }
                }
            }
        }
        (self.parse_settings().body_pane_wraps.unwrap_or(false), None)
    }

    /// Returns the visible positions in pre-order, respecting each row's expansion and the hoist.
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
        if self.row_expanded(path, gnx) {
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

    pub(crate) fn expand_rows(&mut self, rows: impl IntoIterator<Item = (PosPath, String)>) {
        let clones: HashSet<String> = self.ref_counts_ref().into_iter()
            .filter(|(_, count)| *count > 1)
            .map(|(gnx, _)| gnx.to_owned())
            .collect();
        for (path, gnx) in rows {
            let cloned = clones.contains(&gnx);
            self.set_row_expanded(&path, gnx, cloned, true);
        }
    }

    pub fn expand_all_subheads(&mut self, pos: &[usize]) {
        if let Some(gnx) = self.gnx_at(pos) {
            let mut rows = Vec::new();
            self.collect_positions(gnx, &mut pos.to_vec(), &mut HashSet::new(), &mut rows);
            rows.retain(|(_, g)| self.nodes.get(g).is_some_and(|n| !n.children.is_empty()));
            self.expand_rows(rows);
        }
    }

    pub fn contract_all_other_nodes(&mut self, pos: &[usize]) {
        self.collapse_all();
        self.reveal_position(pos);
    }

    pub fn expand_to_level(&mut self, max_level: usize) {
        self.collapse_all();
        let mut rows = self.all_positions();
        rows.retain(|(path, g)| path.len() <= max_level && self.nodes.get(g).is_some_and(|n| !n.children.is_empty()));
        self.expand_rows(rows);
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
        if self.is_open_parent(&self.selected) {
            self.set_expanded(&self.selected.clone(), false);
            return true;
        }
        // Not out of the hoist: the parent of the hoisted node does not show.
        if self.selected.len() > 1 && !self.is_hoist_root(&self.selected) {
            self.selected.pop();
            return true;
        }
        false
    }

    pub fn expand_and_go_right(&mut self) -> bool {
        if !self.node_at(&self.selected).is_some_and(|n| !n.children.is_empty()) {
            return false;
        }
        if self.is_expanded(&self.selected) {
            self.selected.push(0);
        } else {
            self.set_expanded(&self.selected.clone(), true);
        }
        true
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
        let count = update_nodes(&mut self.nodes, |n| n.dirty && !n.marked, |n| n.marked = true);
        if count > 0 {
            self.changed = true;
        }
        count
    }

    pub fn unmark_all(&mut self) -> usize {
        let count = update_nodes(&mut self.nodes, |n| n.marked, |n| n.marked = false);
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
        // Pasted after the node at `pos`; into the node the outline is hoisted to, as beside it
        // the pasted node would not show.
        let inside = self.is_hoist_root(pos);
        let parent_path = if pos.is_empty() {
            Vec::new()
        } else if inside {
            pos.to_vec()
        } else {
            pos[..pos.len() - 1].to_vec()
        };
        let insert_idx = if pos.is_empty() {
            self.root_children.len()
        } else if inside {
            0
        } else {
            pos[pos.len() - 1] + 1
        };
        if inside {
            self.set_expanded(pos, true);
        }

        let live_clone = as_clone && self.nodes.contains_key(&clip.root_gnx);
        let pasted_root_gnx = if live_clone {
            if self.would_create_cycle(&parent_path, &clip.root_gnx) {
                return Err("Cannot paste as clone: would create cycle".to_string());
            }
            clip.root_gnx.clone()
        } else {
            // Deep copy with fresh GNXs (preserving internal clones inside the clipped subtree!)
            let kind = self.gnx_kind();
            let mut gnx_map: HashMap<String, String> = HashMap::new();
            for old_gnx in clip.nodes.keys() {
                let new_gnx = self.gnx_gen.next(&self.nodes, kind);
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
        if live_clone {
            self.new_clone_expansion(&new_path);
        }
        self.selected = new_path.clone();
        self.changed = true;
        Ok(new_path)
    }

    /// Scans the outline for `@button <name>` nodes and their `@rclick` submenus.
    pub fn scan_script_buttons(&self) -> Vec<ScriptButtonDto> {
        let mut out = Vec::new();
        self.walk_unique(|_, gnx, node| {
            if let Some(rest) = node.headline.trim().strip_prefix("@button ") {
                let name = rest.trim();
                if !name.is_empty() {
                    out.push(ScriptButtonDto {
                        index: out.len(),
                        name: name.to_string(),
                        gnx: gnx.to_string(),
                        rclicks: self.collect_rclicks(gnx),
                    });
                }
            }
            true
        });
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

    /// Scans `@chapters` nodes for `@chapter <name>` children.
    pub fn scan_chapters(&self) -> Vec<ChapterDto> {
        let mut out = Vec::new();
        self.walk_unique(|path, _, n| {
            if n.headline.trim() == "@chapters" {
                for (idx, ch_gnx) in n.children.iter().enumerate() {
                    if let Some(ch) = self.nodes.get(ch_gnx) {
                        if let Some(rest) = ch.headline.trim().strip_prefix("@chapter ") {
                            let name = rest.trim();
                            if !name.is_empty() {
                                let mut ch_path = path.to_vec();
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
            true
        });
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
        let mut found = None;
        self.walk_unique(|path, gnx, _| {
            if gnx == target_gnx {
                found = Some(path.to_vec());
                return false;
            }
            true
        });
        found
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
    fn tree_view_sends_the_rows_that_show_and_keeps_hidden_state() {
        // a [b [c [d]]]
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "a".into()).unwrap();
        let b = o.insert_child(&[0], "b").unwrap();
        let c = o.insert_child(&b, "c").unwrap();
        o.insert_child(&c, "d").unwrap();
        let gnx = |o: &Outline, p: &[usize]| o.gnx_at(p).unwrap().to_string();
        let (ga, gb, gc) = (gnx(&o, &[0]), gnx(&o, &[0, 0]), gnx(&o, &[0, 0, 0]));
        o.selected = vec![0];

        // Everything open: everything is sent.
        let (tree, open) = o.build_tree_view();
        assert_eq!(open, ["0", "0/0", "0/0/0"]);
        assert_eq!(tree[0].children[0].children[0].children[0].label, "d");

        // The view closes b: its list of open rows no longer has b. c, inside b, stays open.
        o.set_expanded_rows(&["0".to_string(), "0/0/0".to_string()].into_iter().collect());
        assert!(o.expanded_gnxs.contains(&ga) && !o.expanded_gnxs.contains(&gb) && o.expanded_gnxs.contains(&gc));
        let (tree, open) = o.build_tree_view();
        assert_eq!(open, ["0"]);
        let b_row = &tree[0].children[0];
        // b shows, closed: its child is sent so that b can be opened, but nothing deeper.
        assert_eq!(b_row.children.len(), 1);
        assert!(b_row.children[0].has_children && b_row.children[0].children.is_empty());

        // Opening b again (the view knows only the rows it was sent) shows c open, as it was left.
        o.set_expanded_rows(&["0".to_string(), "0/0".to_string()].into_iter().collect());
        let (_, open) = o.build_tree_view();
        assert_eq!(open, ["0", "0/0", "0/0/0"]);

        // The selected node is always sent, even inside closed nodes.
        o.expanded_gnxs.clear();
        o.selected = vec![0, 0, 0, 0];
        let (tree, open) = o.build_tree_view();
        assert!(open.is_empty());
        assert_eq!(tree[0].children[0].children[0].children[0].label, "d");
    }

    #[test]
    fn move_up_and_down_cross_levels_as_in_leo() {
        // a [a1, a2]   b   c
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "a".into()).unwrap();
        let b = o.insert_node(&[0], "b").unwrap();
        o.insert_node(&b, "c").unwrap();
        let a1 = o.insert_child(&[0], "a1").unwrap();
        o.insert_node(&a1, "a2").unwrap();
        let ga = o.gnx_at(&[0]).unwrap().to_string();
        o.expanded_gnxs.insert(ga.clone());
        let heads = |o: &Outline| -> Vec<String> {
            o.visible_positions()
                .into_iter()
                .map(|(p, g)| format!("{}{}", "-".repeat(p.len() - 1), o.nodes[&g].headline))
                .collect()
        };
        assert_eq!(heads(&o), ["a", "-a1", "-a2", "b", "c"]);
        // b goes up: it becomes the last child of the open node above.
        let p = o.move_up(&[1]).unwrap();
        assert_eq!(heads(&o), ["a", "-a1", "-b", "-a2", "c"]);
        let p = o.move_up(&p).unwrap();
        assert_eq!(heads(&o), ["a", "-b", "-a1", "-a2", "c"]);
        let p = o.move_up(&p).unwrap();
        assert_eq!(heads(&o), ["b", "a", "-a1", "-a2", "c"]);
        assert!(o.move_up(&p).is_err());
        // And down again: into the open node, through it, and out below it.
        let p = o.move_down(&p).unwrap();
        assert_eq!(heads(&o), ["a", "-b", "-a1", "-a2", "c"]);
        let p = o.move_down(&p).unwrap();
        let p = o.move_down(&p).unwrap();
        assert_eq!(heads(&o), ["a", "-a1", "-a2", "-b", "c"]);
        let p = o.move_down(&p).unwrap();
        assert_eq!(heads(&o), ["a", "-a1", "-a2", "c", "b"]);
        assert!(o.move_down(&p).is_err());
        // A closed node is stepped over, not entered.
        o.expanded_gnxs.remove(&ga);
        let p = o.move_up(&p).unwrap();
        let _ = o.move_up(&p).unwrap();
        assert_eq!(heads(&o), ["b", "a", "c"]);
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
    fn keeps_every_setting_of_the_outline_and_falls_back_to_the_users() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "@settings".into()).unwrap();
        o.insert_child(&[0], "@ignore").unwrap();
        o.insert_child(&[0, 0], "@int tab_width = 8").unwrap();
        o.insert_child(&[0], "@strings[light, dark] Color-Scheme = dark").unwrap();
        o.insert_child(&[0], "@color accent = #ff8800").unwrap();
        o.insert_child(&[0], "@int editor_font_size = 15").unwrap();
        o.insert_child(&[0], "@int editor-font-size = 99").unwrap();
        o.insert_child(&[0], "not a setting = 1").unwrap();
        let node = o.insert_node(&[0], "Plain Node").unwrap();

        let own = o.own_settings();
        // Names compare as Leo compares them, the last definition counts, @ignore hides its tree.
        assert_eq!(own.values["editorfontsize"].value, "99");
        assert_eq!(own.values["editorfontsize"].kind, "int");
        assert_eq!(own.values["colorscheme"].value, "dark");
        assert_eq!(own.values["colorscheme"].kind, "string");
        assert_eq!(own.values["accent"].value, "#ff8800");
        assert!(!own.values.contains_key("tabwidth"));
        assert_eq!(own.values.len(), 3);

        // Nothing in the outline says how wide a tab is: the user's setting does, then Leo's -4.
        assert_eq!(o.detect_tabwidth(&node), -4);
        o.defaults.take("tab_width", "2");
        o.defaults.take("body-pane-wraps", "true");
        o.defaults.take("target_language", "rust");
        assert_eq!(o.detect_tabwidth(&node), 2);
        assert_eq!(o.detect_wrap(&node), (true, None));
        assert_eq!(o.detect_language(&node), "rust");

        // The outline's own setting wins over the user's.
        o.insert_child(&[0], "@int tab_width = -3").unwrap();
        let node = o.find_position_of_gnx(&o.gnx_at(&node).map(str::to_string).unwrap_or_default()).unwrap_or(node);
        assert_eq!(o.detect_tabwidth(&node), -3);
    }

    #[test]
    fn wrap_directives_follow_the_current_position_and_leave_the_default_alone() {
        let mut o = Outline::new_empty();
        o.defaults.take("body-pane-wraps", "true");
        o.set_body(&[0], "@nowrap\nparent".into()).unwrap();
        let child = o.insert_child(&[0], "child").unwrap();
        assert_eq!(o.detect_wrap(&child), (false, Some("@nowrap")));
        o.set_body(&child, "@wrap\nlong line".into()).unwrap();
        assert_eq!(o.detect_wrap(&child), (true, Some("@wrap")));
        o.set_headline(&child, "@nowrap code".into()).unwrap();
        assert_eq!(o.detect_wrap(&child), (false, Some("@nowrap")));
        o.set_headline(&child, "@wrapper".into()).unwrap();
        o.set_body(&child, "inline @nowrap".into()).unwrap();
        o.set_body(&[0], String::new()).unwrap();
        assert_eq!(o.detect_wrap(&child), (true, None));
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
        assert_eq!(o.detect_wrap(&node), (true, None));
        assert_eq!(o.detect_tabwidth(&node), -2);
    }

    #[test]
    fn clone_rows_expand_independently_and_share_content() {
        let mut o = Outline::new_empty();
        let child = o.insert_child(&[0], "abc").unwrap();
        let second = o.clone_node(&[0]).unwrap();
        assert_eq!(o.build_tree_view().1, ["0"]);
        o.set_expanded_rows(&HashSet::from(["1".into()]));
        assert_eq!(o.build_tree_view().1, ["1"]);
        let visible: Vec<_> = o.visible_positions().into_iter().map(|(p, _)| encode_pos(&p)).collect();
        assert_eq!(visible, ["0", "1", "1/0"]);
        o.set_body(&child, "shared".into()).unwrap();
        assert_eq!(o.node_at(&[1, 0]).unwrap().body, "shared");

        o.selected = vec![0];
        assert!(o.expand_and_go_right());
        assert_eq!(o.build_tree_view().1, ["0", "1"]);
        o.selected = second;
        assert!(o.contract_or_go_left());
        assert_eq!(o.build_tree_view().1, ["0"]);
        assert!(o.goto_prev_visible());
        assert_eq!(o.selected, child);
        o.collapse_all();
        o.reveal_position(&[1, 0]);
        assert_eq!(o.build_tree_view().1, ["1"]);
        o.expand_all();
        assert_eq!(o.build_tree_view().1, ["0", "1"]);
        o.contract_all_other_nodes(&child);
        assert_eq!(o.build_tree_view().1, ["0"]);
    }

    #[test]
    fn a_clone_under_another_parent_keeps_its_state_when_hidden() {
        let mut o = Outline::new_empty();
        let parent = o.insert_node(&[0], "parent").unwrap();
        o.insert_child(&[0], "abc").unwrap();
        let first = o.insert_child(&parent, "first").unwrap();
        let clip = o.copy_subtree(&[0]).unwrap();
        let pasted = o.paste_subtree(&first, &clip, true).unwrap();
        assert_eq!(pasted, vec![1, 1]);
        assert_eq!(o.build_tree_view().1, ["0", "1"]);
        o.set_expanded_rows(&HashSet::from(["1".into(), "1/1".into()]));
        assert_eq!(o.build_tree_view().1, ["1", "1/1"]);
        o.selected = parent.clone();
        o.set_expanded_rows(&HashSet::new());
        assert!(o.build_tree_view().1.is_empty());
        o.set_expanded(&parent, true);
        assert_eq!(o.build_tree_view().1, ["1", "1/1"]);
        o.delete_node(&first).unwrap();
        assert_eq!(o.build_tree_view().1, ["1", "1/0"]);
        assert_eq!(o.gnx_at(&[1, 0]), o.gnx_at(&[0]));
    }

    #[test]
    fn expansion_follows_clones_through_edits_and_undo() {
        let mut o = Outline::new_empty();
        o.insert_child(&[0], "abc").unwrap();
        o.clone_node(&[0]).unwrap();
        let snapshot = o.snapshot();
        o.delete_node(&[0]).unwrap();
        assert!(o.build_tree_view().1.is_empty());
        o.restore(snapshot);
        assert_eq!(o.build_tree_view().1, ["0"]);
        o.clone_node(&[0]).unwrap();
        o.set_expanded(&[1], true);
        assert_eq!(o.build_tree_view().1, ["0", "1"]);
        o.delete_node(&[0]).unwrap();
        assert_eq!(o.build_tree_view().1, ["0"]);
        o.insert_node(&[1], "parent").unwrap();
        o.move_down(&[1]).unwrap();
        assert_eq!(o.build_tree_view().1, ["0"]);
        o.move_right(&[2]).unwrap();
        assert_eq!(o.build_tree_view().1, ["0", "1"]);
        o.collapse_all();
        o.expand_all_subheads(&[1]);
        assert_eq!(o.build_tree_view().1, ["1", "1/0"]);
        o.expand_to_level(1);
        assert_eq!(o.build_tree_view().1, ["0", "1"]);
    }

    #[test]
    fn a_node_does_not_move_left_out_of_the_hoisted_tree() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "H".into()).unwrap();
        let kid = o.insert_child(&[0], "kid").unwrap();
        let grandkid = o.insert_child(&kid, "grandkid").unwrap();
        o.hoist(&[0]).unwrap();
        assert!(o.move_left(&kid).is_err());
        assert_eq!(o.root_children.len(), 1);
        // Inside the hoisted tree it moves as ever.
        let moved = o.move_left(&grandkid).unwrap();
        assert_eq!(moved, vec![0, 1]);
        o.dehoist();
        assert_eq!(o.move_left(&[0, 0]).unwrap(), vec![1]);
    }

    #[test]
    fn a_node_moves_up_into_another_clone_of_its_parent() {
        // P holds X and Y, Y holds Z; P stands twice. The line above the second P's X is Z, in
        // the first P: X goes below Z, out of the list that both P's show.
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "P".into()).unwrap();
        o.insert_child(&[0], "X").unwrap();
        let y = o.insert_child(&[0], "Y").unwrap();
        o.insert_child(&y, "Z").unwrap();
        o.clone_node(&[0]).unwrap();
        o.expand_all();
        let heads = |o: &Outline, pos: &[usize]| -> Vec<String> {
            o.node_at(pos).unwrap().children.iter().map(|g| o.nodes[g].headline.clone()).collect()
        };
        assert_eq!(heads(&o, &[1]), ["X", "Y"]);

        let moved = o.move_up(&[1, 0]).unwrap();
        assert_eq!(moved, vec![0, 0, 1]);
        assert_eq!(o.node_at(&moved).unwrap().headline, "X");
        assert_eq!(heads(&o, &[0]), ["Y"]);
        assert_eq!(heads(&o, &[1]), ["Y"]);
        assert_eq!(heads(&o, &[0, 0]), ["Z", "X"]);
        assert_eq!(o.selected, moved);

        // And down again: the next line is the second P, which is open, so X is its first
        // child (Leo's rule), and with that the first child of both.
        let back = o.move_down(&moved).unwrap();
        assert_eq!(back, vec![1, 0]);
        assert_eq!(o.node_at(&back).unwrap().headline, "X");
        assert_eq!(heads(&o, &[0]), ["X", "Y"]);
        assert_eq!(heads(&o, &[0, 1]), ["Z"]);
    }

    #[test]
    fn a_trail_finds_a_place_again_after_nodes_before_it_went() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "root".into()).unwrap();
        for h in ["A", "B", "C"] {
            o.insert_child(&[0], h).unwrap();
        }
        let c = o.trail_of(&[0, 2]).unwrap();
        let a = o.trail_of(&[0, 0]).unwrap();
        o.delete_node(&[0, 0]).unwrap();
        assert_eq!(o.follow_trail(&c), Some(vec![0, 1]));
        assert_eq!(o.follow_trail(&a), None);
        assert_eq!(o.trail_of(&[0, 7]), None);
    }

    #[test]
    fn the_hoisted_node_stays_where_it_is() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "A".into()).unwrap();
        o.insert_node(&[0], "B").unwrap();
        o.insert_node(&[1], "C").unwrap();
        o.insert_child(&[1], "b1").unwrap();
        let clip = o.copy_subtree(&[2]).unwrap();
        o.hoist(&[1]).unwrap();
        let tops = |o: &Outline| -> Vec<String> { o.root_children.iter().map(|g| o.nodes[g].headline.clone()).collect() };
        let in_b = |o: &Outline| -> Vec<String> { o.node_at(&[1]).unwrap().children.iter().map(|g| o.nodes[g].headline.clone()).collect() };

        // It is not deleted, cloned or moved under its neighbour: the hoist would be on nothing,
        // or on another node.
        assert!(o.delete_node(&[1]).is_err());
        assert!(o.clone_node(&[1]).is_err());
        assert!(o.move_right(&[1]).is_err());
        assert!(o.move_left(&[1]).is_err());
        assert_eq!(tops(&o), ["A", "B", "C"]);
        assert_eq!(o.hoist_stack, vec![vec![1]]);

        // A node made or pasted "after" it goes inside, where it shows.
        let b = o.gnx_at(&[1]).unwrap().to_string();
        o.expanded_gnxs.remove(&b);
        assert_eq!(o.insert_node(&[1], "new").unwrap(), vec![1, 0]);
        assert_eq!(o.paste_subtree(&[1], &clip, false).unwrap(), vec![1, 0]);
        assert_eq!(in_b(&o), ["C", "new", "b1"]);
        assert_eq!(tops(&o), ["A", "B", "C"]);

        // Left from it does not leave the hoist.
        o.selected = vec![1];
        o.expanded_gnxs.remove(&b);
        assert!(!o.contract_or_go_left());
        assert_eq!(o.selected, vec![1]);

        // Its children are deleted as ever.
        o.delete_node(&[1, 0]).unwrap();
        assert_eq!(in_b(&o), ["new", "b1"]);
    }

    #[test]
    fn a_hoist_stays_on_its_node_when_the_node_moves() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "A".into()).unwrap();
        o.insert_node(&[0], "B").unwrap();
        o.hoist(&[1]).unwrap();
        o.selected = vec![1];

        // A script puts a node before the hoisted one.
        let marks = o.hoist_marks();
        o.insert_child_at(&[], 0, "first").ok();
        if o.root_children.len() == 2 {
            // No inserting at the top level by a parent path: put it there by hand.
            let g = o.alloc_node("first", "");
            o.root_children.insert(0, g);
        }
        o.restore_hoist(marks);
        assert_eq!(o.hoist_stack, vec![vec![2]]);
        assert_eq!(o.node_at(&o.hoist_stack[0]).unwrap().headline, "B");
        assert_eq!(o.selected, vec![2]);

        // A hoist whose node is gone ends.
        let marks = o.hoist_marks();
        o.root_children.remove(2);
        o.restore_hoist(marks);
        assert!(o.hoist_stack.is_empty());

        // After hoist or dehoist the marks are of another time: nothing is done with them.
        o.hoist(&[0]).unwrap();
        let marks = o.hoist_marks();
        o.dehoist();
        o.restore_hoist(marks);
        assert!(o.hoist_stack.is_empty());
    }

    #[test]
    fn a_headline_is_one_line() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "one\ntwo\r\n".into()).unwrap();
        assert_eq!(o.node_at(&[0]).unwrap().headline, "onetwo");
        let child = o.insert_child(&[0], "child\n").unwrap();
        assert_eq!(o.node_at(&child).unwrap().headline, "child");
        let next = o.insert_node(&child, "next\n").unwrap();
        assert_eq!(o.node_at(&next).unwrap().headline, "next");
    }
}
