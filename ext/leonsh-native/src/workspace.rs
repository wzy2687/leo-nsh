//! Multi-document Leo workspace: manages open outline tabs, recent files, node clipboard,
//! visited history, `@button` / `+ script-button` script buttons, structured log lines,
//! and the complete Minibuffer command registry.

pub(crate) mod ai;
mod commands;
mod hooks;
mod personal;
#[cfg(feature = "sync")]
mod sync;

use crate::atfile;
use crate::find::{self, NavEntryDto, SearchHit, SearchOptions};
use crate::leojs;
use crate::model::{
    canonical_setting_name, decode_pos, default_user_id, encode_pos, ChapterDto, CustomCommandDto, Outline,
    OutlineSettings, PosPath, ScriptButtonDto, SubtreeClip, TreeNodeDto,
};
use crate::undo::UndoManager;
use crate::xml;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub modified_nanos: u128,
    pub len: u64,
}

impl FileStamp {
    pub fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        let modified_nanos = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Some(Self {
            modified_nanos,
            len: meta.len(),
        })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedExternalDto {
    pub pos_id: String,
    pub headline: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalChangesDto {
    pub leo_changed: bool,
    pub leo_path: Option<String>,
    pub external_changed: Vec<ChangedExternalDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLineDto {
    pub id: u64,
    /// "log" | "info" | "error"
    pub kind: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenFileDto {
    pub id: u32,
    pub path: String,
    pub has_path: bool,
    pub changed: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeoCommandDto {
    pub name: &'static str,
    pub does: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceStateDto {
    pub files: Vec<OpenFileDto>,
    pub recent_files: Vec<String>,
    pub active_file_id: Option<u32>,
    pub file_path: Option<String>,
    pub changed: bool,
    pub tree: Vec<TreeNodeDto>,
    pub expanded: Vec<String>,
    pub selected_id: Option<String>,
    pub selected_gnx: String,
    pub selected_headline: String,
    pub selected_body: String,
    pub selected_path: String,
    pub selected_language: String,
    pub selected_tab_width: i32,
    pub selected_wrap: bool,
    pub selected_wrap_directive: Option<&'static str>,
    pub selected_is_clone: bool,
    pub selected_is_marked: bool,
    pub selected_is_dirty: bool,
    pub selected_is_at_file: bool,
    pub hoist_depth: usize,
    pub hoist_label: Option<String>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub node_count: usize,
    pub clone_count: usize,
    pub script_buttons: Vec<ScriptButtonDto>,
    pub custom_commands: Vec<CustomCommandDto>,
    pub chapters: Vec<ChapterDto>,
    pub active_chapter: String,
    pub logs: Vec<LogLineDto>,
    /// The settings of the active outline's `@settings` trees: canonical name to value.
    pub outline_settings: BTreeMap<String, String>,
    pub personal_revision: u32,
}

pub struct OpenDoc {
    pub id: u32,
    pub display_name: String,
    pub outline: Outline,
    pub undo: UndoManager,
    pub history: Vec<String>,
    /// User-pinned script buttons created via `+ script-button`: (name, gnx)
    pub pinned_buttons: Vec<(String, String)>,
    pub last_find_key: Option<String>,
    /// Disk mtime/size stamps for `.leo` and synced external files to detect external modifications.
    pub file_stamps: HashMap<PathBuf, FileStamp>,
    // Ignoring a reload prompt must not authorize a later automatic overwrite.
    ignored_stamps: HashMap<PathBuf, FileStamp>,
    /// For each external file: a hash of the text its node composed when the file was last read
    /// or written. A node whose text no longer matches has changed, whatever kind of edit it was
    /// (typing, moving, deleting, undo), and its file is written on the next save.
    pub file_sigs: HashMap<PathBuf, u64>,
    /// Attributes a `.leojs` file had for nodes that are not in the outline (their external
    /// file is missing): kept, and written again.
    pub later_uas: leojs::LaterUas,
    /// The outline was read from JSON: a save to the same file writes JSON again, whatever
    /// the file is called.
    pub read_as_json: bool,
    is_personal: bool,
    trusted_hooks: Option<String>,
    /// The save hooks last reported as skipped because their command is not defined here.
    missing_hooks: Vec<String>,
}

pub(crate) fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

const MARKDOWN_EXAMPLES: &str = "md-ex.leo";

impl OpenDoc {
    pub(crate) fn is_markdown_example(&self) -> bool {
        self.outline.file_path.is_none() && self.display_name == MARKDOWN_EXAMPLES
    }

    fn new(id: u32, display_name: String, outline: Outline) -> Self {
        let mut history = Vec::new();
        if let Some(gnx) = outline.gnx_at(&outline.selected) {
            history.push(gnx.to_string());
        }
        Self {
            id,
            display_name,
            outline,
            undo: UndoManager::new(),
            history,
            pinned_buttons: Vec::new(),
            last_find_key: None,
            file_stamps: HashMap::new(),
            ignored_stamps: HashMap::new(),
            file_sigs: HashMap::new(),
            later_uas: leojs::LaterUas::new(),
            read_as_json: false,
            is_personal: false,
            trusted_hooks: None,
            missing_hooks: Vec::new(),
        }
    }

    /// Notes, for every file node (or just the one at `only`), the text it composes now.
    fn remember_file_texts(&mut self, only: Option<&[usize]>) {
        let settings = self.outline.parse_settings();
        let targets: Vec<Vec<usize>> = match only {
            Some(pos) => vec![pos.to_vec()],
            None => atfile::find_all_external_positions(&self.outline),
        };
        for pos in targets {
            if let Ok(ext) = atfile::compose_external(&self.outline, &pos, Some(&settings)) {
                self.file_sigs.insert(ext.path, text_hash(&ext.content));
            }
        }
    }

    /// The `@file` trees that were kept as the `.leo` file has them (see `keeps_own_tree`) are
    /// not in step with their files: nothing is recorded for them, so the next save stores them
    /// in the `.leo` file again and does not write over the files. Returns what to tell the user.
    fn keep_own_trees(&mut self, kept: &[(PosPath, PathBuf)]) -> Vec<String> {
        let mut notes = Vec::new();
        for (pos, path) in kept {
            self.file_sigs.remove(path);
            self.file_stamps.remove(path);
            let headline = self.outline.node_at(pos).map(|n| n.headline.clone()).unwrap_or_default();
            notes.push(format!(
                "kept the outline's own tree of {headline}: the .leo file holds it (it was not written to {} when the outline was saved), and the file says something else. Select the node and run refresh-from-disk to take the file, or write-selected-at-file to replace it.",
                path.display()
            ));
        }
        notes
    }

    /// The file nodes whose tree need not be stored in the `.leo` file, because their external
    /// file holds it (Leo's rule for `@file`), and holds exactly what the outline now has.
    fn thin_roots(&self) -> HashSet<String> {
        let settings = self.outline.parse_settings();
        let mut out = HashSet::new();
        for pos in atfile::find_all_external_positions(&self.outline) {
            let Ok(ext) = atfile::compose_external(&self.outline, &pos, Some(&settings)) else {
                continue;
            };
            let in_step = ext.errors.is_empty()
                && self.file_sigs.get(&ext.path) == Some(&text_hash(&ext.content))
                && match (self.file_stamps.get(&ext.path), FileStamp::of(&ext.path)) {
                    (Some(known), Some(now)) => *known == now,
                    _ => false,
                };
            if !in_step {
                continue;
            }
            let Some(node) = self.outline.node_at(&pos) else { continue };
            let thin = match ext.kind {
                "@file" | "@thin" => true,
                "@edit" => node.children.is_empty(),
                _ => false,
            };
            if thin {
                out.insert(node.gnx.clone());
            }
        }
        out
    }

    fn record_visit(&mut self) {
        if let Some(gnx) = self.outline.gnx_at(&self.outline.selected).map(|s| s.to_string()) {
            if self.history.last() != Some(&gnx) {
                self.history.retain(|g| g != &gnx);
                self.history.push(gnx);
                if self.history.len() > 80 {
                    self.history.remove(0);
                }
            }
        }
    }

    fn changed_on_disk(&self, path: &Path, on_focus: bool) -> bool {
        let Some(previous) = self.file_stamps.get(path) else { return false };
        let Some(current) = FileStamp::of(path) else { return !on_focus };
        current != *previous && !(on_focus && self.ignored_stamps.get(path) == Some(&current))
    }

    fn effective_path(&self) -> String {
        self.outline
            .file_path
            .clone()
            .unwrap_or_else(|| self.display_name.clone())
    }

    fn build_script_buttons(&self) -> Vec<ScriptButtonDto> {
        let mut out = Vec::new();
        // Always offer Leo's `+ script-button` creator first
        out.push(ScriptButtonDto {
            index: 0,
            name: "script-button".to_string(),
            gnx: String::new(),
            rclicks: Vec::new(),
        });
        for btn in self.outline.scan_script_buttons() {
            let mut b = btn;
            b.index = out.len();
            out.push(b);
        }
        for (name, gnx) in &self.pinned_buttons {
            if self.outline.nodes.contains_key(gnx) {
                out.push(ScriptButtonDto {
                    index: out.len(),
                    name: name.clone(),
                    gnx: gnx.clone(),
                    rclicks: Vec::new(),
                });
            }
        }
        out
    }
}

/// Whether the tree of the `@file` node at `pos` is to stay as the `.leo` file has it, instead
/// of being read from `file`. A `.leo` file holds no tree for an `@file` node whose file has it
/// (Leo's rule, and this program's): where it does hold one, the outline was saved while the
/// file could not be written (a node that no `@others` reaches, a change made outside that the
/// user chose to leave), and the tree is the newer of the two. It stays unless the file says
/// the very same.
fn keeps_own_tree(outline: &Outline, pos: &[usize], file: &Path, settings: Option<&OutlineSettings>) -> bool {
    let Some(node) = outline.node_at(pos) else {
        return false;
    };
    if !matches!(node.at_file_directive(), Some(("@file", _)) | Some(("@thin", _))) {
        return false;
    }
    if node.children.is_empty() && node.body.is_empty() {
        return false;
    }
    let same = match (atfile::compose_external(outline, pos, settings), atfile::read_text(file)) {
        (Ok(ext), Ok(text)) => ext.errors.is_empty() && ext.content == text.replace('\r', ""),
        _ => false,
    };
    !same
}

/// An outline from the text of its file: JSON (`.leojs`) by its name or by what it holds, else
/// XML. With it: the attributes the file has for nodes that are not in it, and whether it was JSON.
fn parse_outline(content: &str, path: &str) -> Result<(Outline, leojs::LaterUas, bool), String> {
    if leojs::is_leojs_path(path) || content.trim_start().starts_with('{') {
        let (outline, later) = leojs::parse_leojs_keeping(content)?;
        Ok((outline, later, true))
    } else {
        Ok((xml::parse_leo_xml(content)?, leojs::LaterUas::new(), false))
    }
}

/// What the log says of a file node whose file is not there (Leo: "can not open").
fn not_found_note(outline: &Outline, pos: &[usize], file: &Path) -> String {
    let headline = outline.node_at(pos).map(|n| n.headline.as_str()).unwrap_or_default();
    format!("not found: {} ({headline}). Its node has only what the outline file holds; saving the node writes the file again.", file.display())
}

/// How long a Python script may run before it is stopped. The program waits for the script
/// (the outline is given to it as it was, and its changes are applied when it ends), so one
/// that never ends would hold the program for good.
const PYTHON_SECONDS: f64 = 120.0;

#[derive(Default)]
struct PersonalSettings {
    hooks: Vec<hooks::SaveHook>,
    commands: commands::Registry,
    data: BTreeMap<String, serde_json::Value>,
    revision: u32,
    path: Option<PathBuf>,
    values: BTreeMap<String, String>,
    /// The file was read, or made, at the last load, and has its `@settings` node.
    loaded: bool,
}

// Only an explicit override may select a different trusted script source.
// Never search the current project or Leo Editor's configuration directories.
fn personal_settings_path(home: Option<PathBuf>, configured: Option<std::ffi::OsString>) -> Option<PathBuf> {
    match configured {
        Some(path) => (!path.is_empty()).then(|| PathBuf::from(path)),
        None => home.map(|p| p.join("leo-nsh").join("mySettings.leo")),
    }
}

/// Where the builds from cc53055 to 3c54a9e kept personal settings: the first of Leo Editor's
/// own `myLeoSettings` files, or `~/.leo/myLeoSettings.leo`, which they made when there was none.
fn legacy_personal_settings_path(home: &Path, machine: &str) -> Option<PathBuf> {
    let dirs = [home.to_owned(), home.join(".leo")];
    for prefix in ["", machine] {
        if prefix.contains(['/', '\\', ':']) {
            continue;
        }
        for dir in &dirs {
            for extension in ["leo", "leojs"] {
                let path = dir.join(format!("{prefix}myLeoSettings.{extension}"));
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}

/// The settings in that file, as `personal_settings_json` gives them, with its `path`. The file
/// is only read, and its hooks and commands are not taken: scripts stay where the user put them.
/// `None` when there is no such file, it does not read as an outline, or it is `current`.
fn legacy_personal_settings(home: &Path, machine: &str, current: Option<&Path>) -> Option<String> {
    let path = legacy_personal_settings_path(home, machine)?;
    if current.is_some_and(|now| now == path || now.canonicalize().is_ok_and(|a| path.canonicalize().is_ok_and(|b| a == b))) {
        return None;
    }
    let text = atfile::read_text(&path).ok()?;
    let (outline, _, _) = parse_outline(text.trim_start_matches('\u{feff}'), &path.to_string_lossy()).ok()?;
    let mut found = PersonalSettings::default();
    found.read_values(&outline);
    let mut json = serde_json::json!(found.data);
    json["path"] = serde_json::json!(path.to_string_lossy());
    json["values"] = serde_json::json!(found.values);
    // How many scripts stay behind, so the app can say so.
    json["scripts"] = serde_json::json!(hooks::collect(&outline).len() + commands::personal(&outline).len());
    Some(json.to_string())
}

pub struct Workspace {
    pub docs: Vec<OpenDoc>,
    pub active_id: Option<u32>,
    next_doc_id: u32,
    untitled_seq: u32,
    pub recent_files: Vec<String>,
    pub clipboard: Option<SubtreeClip>,
    pub logs: Vec<LogLineDto>,
    next_log_id: u64,
    personal: PersonalSettings,
    pub(crate) save_hook: Option<serde_json::Value>,
    pub(crate) script_params: commands::Parameters,
    /// Personal settings overlaid with the values from the app, by canonical name.
    pub user_settings: BTreeMap<String, String>,
    /// Those of them the core uses where an outline's `@settings` say nothing.
    defaults: OutlineSettings,
    /// How long a Python script may run before it is stopped (see `PYTHON_SECONDS`).
    pub python_seconds: f64,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    pub fn new() -> Self {
        let mut ws = Self {
            docs: Vec::new(),
            active_id: None,
            next_doc_id: 1,
            untitled_seq: 1,
            recent_files: Vec::new(),
            clipboard: None,
            logs: Vec::new(),
            next_log_id: 1,
            personal: PersonalSettings::default(),
            script_params: commands::Parameters::default(),
            save_hook: None,
            user_settings: BTreeMap::new(),
            defaults: OutlineSettings::default(),
            python_seconds: PYTHON_SECONDS,
        };
        let demo = Outline::new_starter();
        let doc = OpenDoc::new(ws.alloc_doc_id(), "demo.leo".to_string(), demo);
        ws.active_id = Some(doc.id);
        ws.docs.push(doc);
        ws.log_info("Leo NSH ready (Rust core + native NSH UI).");
        ws
    }

    pub fn load_personal_settings(&mut self) {
        let path = personal_settings_path(std::env::home_dir(), std::env::var_os("LEONSH_SETTINGS_FILE"));
        if let Some(path) = path {
            self.read_personal_settings(&path);
        }
    }

    /// What an earlier build left in Leo Editor's settings file (`legacy_personal_settings`), for
    /// the app to take over once: only while the personal file is there and holds no setting yet.
    /// Empty when the personal file is chosen by `LEONSH_SETTINGS_FILE`: those builds used that
    /// same file.
    pub fn legacy_personal_settings_json(&self) -> String {
        if std::env::var_os("LEONSH_SETTINGS_FILE").is_some() {
            return String::new();
        }
        let machine = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
        std::env::home_dir()
            .and_then(|home| self.legacy_personal_settings_in(&home, &machine))
            .unwrap_or_default()
    }

    fn legacy_personal_settings_in(&self, home: &Path, machine: &str) -> Option<String> {
        let personal = &self.personal;
        if !personal.loaded || !personal.values.is_empty() || personal.data.values().any(|v| !v.is_null()) {
            return None;
        }
        legacy_personal_settings(home, machine, personal.path.as_deref())
    }

    fn read_personal_settings(&mut self, path: &Path) {
        self.personal.path = Some(path.to_owned());
        // Parse only the settings outline itself. Do not open a tab or read external nodes.
        let name = path.to_string_lossy();
        let parsed = self.read_or_create_personal_outline(path);
        // A file of anything else can read as an outline of nothing.
        self.personal.loaded = parsed
            .as_ref()
            .is_ok_and(|outline| outline.nodes.values().any(|node| node.headline.trim() == "@settings"));
        match parsed {
            Ok(outline) => {
                self.personal.hooks = hooks::collect(&outline);
                self.personal.commands = commands::personal(&outline);
                self.personal.read_values(&outline);
                self.set_user_settings(&BTreeMap::new());
                self.log_info(format!("Loaded personal settings: {name}"));
            }
            Err(err) => {
                self.personal.revision = self.personal.revision.wrapping_add(1);
                self.log_err(format!("Could not load personal settings {name}: {err}"));
            }
        }
    }

    fn alloc_doc_id(&mut self) -> u32 {
        let id = self.next_doc_id;
        self.next_doc_id += 1;
        id
    }

    pub fn log_msg(&mut self, kind: &str, text: impl Into<String>) {
        let id = self.next_log_id;
        self.next_log_id += 1;
        self.logs.push(LogLineDto {
            id,
            kind: kind.to_string(),
            text: text.into(),
        });
        if self.logs.len() > 400 {
            let drain = self.logs.len() - 400;
            self.logs.drain(0..drain);
        }
    }

    pub fn log_info(&mut self, text: impl Into<String>) {
        self.log_msg("info", text);
    }

    pub fn log_out(&mut self, text: impl Into<String>) {
        self.log_msg("log", text);
    }

    pub fn log_err(&mut self, text: impl Into<String>) {
        self.log_msg("error", text);
    }

    pub fn active_doc(&self) -> Option<&OpenDoc> {
        let id = self.active_id?;
        self.docs.iter().find(|d| d.id == id)
    }

    pub fn active_doc_mut(&mut self) -> Option<&mut OpenDoc> {
        let id = self.active_id?;
        self.docs.iter_mut().find(|d| d.id == id)
    }

    fn push_recent(&mut self, path: &str) {
        if path.is_empty() {
            return;
        }
        self.recent_files.retain(|p| p != path);
        self.recent_files.insert(0, path.to_string());
        if self.recent_files.len() > 15 {
            self.recent_files.truncate(15);
        }
    }

    /// Gives an outline the user's settings: what it falls back to, and whose gnxs it makes.
    fn dress(&self, outline: &mut Outline) {
        outline.defaults = self.defaults.clone();
        if let Some(id) = self.leo_id() {
            outline.gnx_gen.user_id = id;
        }
    }

    /// The user's `leo_id` setting, if it is one Leo would take (no blanks, dots, commas or
    /// quotes, three characters or more).
    fn leo_id(&self) -> Option<String> {
        let raw = self.user_settings.get("leoid")?;
        let id: String = raw.trim().chars().filter(|c| !c.is_whitespace() && !matches!(c, '.' | ',' | '"' | '\'')).collect();
        (id.chars().count() >= 3).then_some(id)
    }

    /// The program that runs `@language python` scripts (the `python_path` setting).
    fn python_program(&self) -> String {
        match self.user_settings.get("pythonpath").map(|s| s.trim()) {
            Some(p) if !p.is_empty() => p.to_string(),
            _ => "python3".to_string(),
        }
    }

    /// Takes the user's settings (name to value, as text) in place of those it had. Names
    /// compare as Leo's do. Open outlines follow at once.
    pub fn set_user_settings(&mut self, settings: &BTreeMap<String, String>) {
        self.user_settings.clone_from(&self.personal.values);
        self.user_settings.extend(settings.iter().map(|(k, v)| (canonical_setting_name(k), v.clone())));
        let mut defaults = OutlineSettings::default();
        for (name, value) in &self.user_settings {
            defaults.take(name, value);
        }
        self.defaults = defaults;
        let id = self.leo_id().unwrap_or_else(default_user_id);
        for doc in &mut self.docs {
            doc.outline.defaults = self.defaults.clone();
            doc.outline.gnx_gen.user_id = id.clone();
        }
    }

    /// A setting as a script asks for it (`c.config.get`): the active outline's `@settings`
    /// first, then the user's. Names compare as Leo's do.
    pub fn setting(&self, name: &str) -> Option<String> {
        let key = canonical_setting_name(name);
        if let Some(doc) = self.active_doc() {
            if let Some(v) = doc.outline.own_settings().values.get(&key) {
                return Some(v.value.clone());
            }
        }
        self.user_settings.get(&key).cloned()
    }

    // Like demo.leo, edits belong to the tab until Save As. Never reload a dirty example.
    fn open_markdown_examples(&mut self) -> Result<(), String> {
        if let Some(doc) = self.docs.iter().find(|doc| doc.is_markdown_example()) {
            self.active_id = Some(doc.id);
            return Ok(());
        }
        let mut outline = xml::parse_leo_xml(include_str!("../../../docs/md-ex.leo"))?;
        self.dress(&mut outline);
        let id = self.alloc_doc_id();
        self.docs.push(OpenDoc::new(id, MARKDOWN_EXAMPLES.to_owned(), outline));
        self.active_id = Some(id);
        Ok(())
    }

    pub fn new_outline(&mut self) -> u32 {
        let name = format!("untitled-{}.leo", self.untitled_seq);
        self.untitled_seq += 1;
        let id = self.alloc_doc_id();
        let user_id = self.leo_id().unwrap_or_else(default_user_id);
        let outline = Outline::new_empty_with_settings(user_id, self.defaults.clone());
        let doc = OpenDoc::new(id, name.clone(), outline);
        self.docs.push(doc);
        self.active_id = Some(id);
        self.log_info(format!("created: {name}"));
        id
    }

    pub fn open_xml(&mut self, xml_content: &str, path: &str) -> Result<u32, String> {
        // If already open by exact path, switch to it
        if !path.is_empty() {
            if let Some(existing) = self
                .docs
                .iter()
                .find(|d| d.outline.file_path.as_deref() == Some(path))
            {
                let id = existing.id;
                self.active_id = Some(id);
                return Ok(id);
            }
        }

        let start = std::time::Instant::now();
        let (mut parsed, mut later_uas, read_as_json) = parse_outline(xml_content, path)?;
        if !path.is_empty() {
            parsed.file_path = Some(path.to_string());
        }
        self.dress(&mut parsed);
        let outline_elapsed = start.elapsed().as_secs_f64();

        // Automatically read existing external @file / @clean / @edit files from disk (like original Leo)
        let mut file_stamps: HashMap<PathBuf, FileStamp> = HashMap::new();
        if !path.is_empty() {
            let leo_p = PathBuf::from(path);
            if let Some(st) = FileStamp::of(&leo_p) {
                file_stamps.insert(leo_p, st);
            }
        }

        let ext_start = std::time::Instant::now();
        let mut ext_read_count = 0usize;
        let mut ext_errors: Vec<String> = Vec::new();
        let mut kept_trees: Vec<(PosPath, PathBuf)> = Vec::new();
        let mut missing_files: Vec<String> = Vec::new();
        if !path.is_empty() {
            let targets = atfile::external_file_targets(&parsed);
            let settings = parsed.parse_settings();
            for (pos, target_path) in targets {
                if target_path.exists() {
                    if keeps_own_tree(&parsed, &pos, &target_path, Some(&settings)) {
                        kept_trees.push((pos, target_path));
                        continue;
                    }
                    match atfile::read_external_node_deferred(&mut parsed, &pos, false, Some(&settings)) {
                        Ok((p, _)) => {
                            if let Some(st) = FileStamp::of(&p) {
                                file_stamps.insert(p, st);
                            }
                            ext_read_count += 1;
                        }
                        Err(e) => ext_errors.push(e),
                    }
                } else {
                    missing_files.push(not_found_note(&parsed, &pos, &target_path));
                }
            }
            leojs::give_uas(&mut parsed, &mut later_uas);
            parsed.garbage_collect();
            parsed.repair_positions();
            parsed.changed = false;
            crate::model::update_nodes(&mut parsed.nodes, |n| n.dirty, |n| n.dirty = false);
        }
        let ext_elapsed = ext_start.elapsed().as_secs_f64();

        let count = parsed.nodes.len();
        let display = if path.is_empty() {
            let n = format!("outline-{}.leo", self.untitled_seq);
            self.untitled_seq += 1;
            n
        } else {
            path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
        };
        let id = self.alloc_doc_id();
        let mut doc = OpenDoc::new(id, display.clone(), parsed);
        doc.is_personal = self.personal.matches(path);
        if doc.is_personal {
            self.personal.read_values(&doc.outline);
        }
        doc.file_stamps = file_stamps;
        doc.later_uas = later_uas;
        doc.read_as_json = read_as_json;
        if !path.is_empty() {
            doc.remember_file_texts(None);
        }
        let kept_notes = doc.keep_own_trees(&kept_trees);
        self.docs.push(doc);
        self.active_id = Some(id);
        if !path.is_empty() {
            self.push_recent(path);
        }
        self.log_out(format!(
            "read outline in {outline_elapsed:.2} seconds ({count} nodes): {display}"
        ));
        if ext_read_count > 0 {
            self.log_out(format!(
                "read {ext_read_count} files in {ext_elapsed:.2} seconds"
            ));
        }
        for err in ext_errors.into_iter().take(5) {
            self.log_err(err);
        }
        self.log_missing_files(missing_files);
        for note in kept_notes {
            self.log_err(note);
        }
        Ok(id)
    }

    fn log_missing_files(&mut self, notes: Vec<String>) {
        let more = notes.len().saturating_sub(5);
        for note in notes.into_iter().take(5) {
            self.log_err(note);
        }
        if more > 0 {
            self.log_err(format!("… and {more} more external file(s) not found"));
        }
    }

    pub fn open_file(&mut self, path: &str) -> Result<u32, String> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err("File path is empty".to_string());
        }
        let content = atfile::read_text(Path::new(trimmed)).map_err(|e| format!("Failed to read {trimmed}: {e}"))?;
        self.open_xml(&content, trimmed)
    }

    pub fn switch_file(&mut self, id: u32) -> bool {
        if self.docs.iter().any(|d| d.id == id) {
            self.active_id = Some(id);
            true
        } else {
            false
        }
    }

    pub fn close_file(&mut self, id: u32) -> bool {
        let Some(idx) = self.docs.iter().position(|d| d.id == id) else {
            return false;
        };
        self.docs.remove(idx);
        if self.active_id == Some(id) {
            self.active_id = if self.docs.is_empty() {
                None
            } else {
                Some(self.docs[idx.min(self.docs.len() - 1)].id)
            };
        }
        true
    }

    pub fn save_active(&mut self, explicit_path: Option<&str>) -> Result<String, String> {
        let Some(id) = self.active_id else {
            return Err("No active outline".to_string());
        };
        self.save_doc(id, explicit_path)
    }

    /// Saves a specific open outline by its document `id`, even if another tab became active
    /// while a non-blocking Save As dialog was open.
    pub fn save_doc(&mut self, doc_id: u32, explicit_path: Option<&str>) -> Result<String, String> {
        if self.save_hook.is_some() {
            return Err("Recursive save from a save hook is disabled".into());
        }
        let Some(doc) = self.docs.iter().find(|d| d.id == doc_id) else {
            return Err("Outline is no longer open".to_string());
        };
        let target = if let Some(p) = explicit_path.filter(|s| !s.trim().is_empty()) {
            p.trim().to_string()
        } else if let Some(existing) = &doc.outline.file_path {
            existing.clone()
        } else {
            return Err("No file path specified".to_string());
        };

        self.save_with_hooks(doc_id, target, None)
    }

    /// A timer or window close must not select another tab, grant script
    /// permissions, recreate a deleted file or overwrite an external edit.
    pub fn auto_save_doc(&mut self, id: u32) -> Result<(), String> {
        let doc = self.docs.iter().find(|d| d.id == id).ok_or("Outline is no longer open")?;
        if !doc.outline.changed {
            return Ok(());
        }
        let target = doc.outline.file_path.as_deref().ok_or("Choose Save As first")?;
        let path = Path::new(target);
        let stamp = doc.file_stamps.get(path).copied().ok_or("Check the file on disk")?;
        if doc.changed_on_disk(path, false)
            || atfile::external_file_targets(&doc.outline)
                .iter()
                .any(|(_, p)| doc.changed_on_disk(p, false))
        {
            return Err("A file changed on disk. Use Save to review the changes.".into());
        }
        if !self.pending_save_hooks(id, target).is_empty() {
            return Err("Use Save to review local save hooks.".into());
        }
        self.save_with_hooks(id, target.to_owned(), Some(stamp))?;
        if self.docs.iter().any(|d| d.id == id && d.outline.changed) {
            return Err("A save hook made further changes. Review them before saving again.".into());
        }
        Ok(())
    }

    fn write_doc(&mut self, doc_id: u32, target: String, expected: Option<FileStamp>) -> Result<String, String> {
        let doc = self.docs.iter_mut().find(|d| d.id == doc_id).ok_or("Outline is no longer open")?;
        // Ensure relative @file/@clean/@edit paths resolve against the target .leo path.
        // Until the outline file itself is written the outline is still where it was: a save
        // that fails (a folder that cannot be written) leaves it there, see below.
        let path_before = doc.outline.file_path.replace(target.clone());

        // Write the external files that changed since they were read or written (any kind of
        // change: text, structure, undo). A file whose tree cannot be written whole is not
        // written, as in Leo; the outline keeps everything and the save goes on.
        let mut written_ext = 0usize;
        let mut write_errors: Vec<String> = Vec::new();
        let settings = doc.outline.parse_settings();
        for pos in atfile::find_all_external_positions(&doc.outline) {
            let ext = match atfile::compose_external(&doc.outline, &pos, Some(&settings)) {
                Ok(ext) => ext,
                Err(e) => {
                    write_errors.push(e);
                    continue;
                }
            };
            let sig = text_hash(&ext.content);
            if doc.file_sigs.get(&ext.path) == Some(&sig) && !atfile::is_subtree_dirty(&doc.outline, &pos) {
                continue; // As read or as last written.
            }
            // Never write over what someone else wrote: a file that changed on disk since it
            // was read (or that was never read) is written only if it already says the same.
            let on_disk = FileStamp::of(&ext.path);
            if on_disk.is_some() && doc.file_stamps.get(&ext.path) != on_disk.as_ref() && ext.errors.is_empty() {
                let same = std::fs::read(&ext.path).map(|b| b == ext.content.as_bytes()).unwrap_or(false);
                if !same {
                    write_errors.push(format!(
                        "not written: {} was changed outside (or was not read from) this outline. \
                         Select its node and run refresh-from-disk to take the file, or write-selected-at-file to replace it.",
                        ext.path.display()
                    ));
                    continue;
                }
            }
            match atfile::write_composed(&ext) {
                Ok(wrote) => {
                    if wrote {
                        written_ext += 1;
                    }
                    if let Some(st) = FileStamp::of(&ext.path) {
                        doc.file_stamps.insert(ext.path.clone(), st);
                    }
                    doc.file_sigs.insert(ext.path, sig);
                }
                Err(e) => write_errors.push(e),
            }
        }

        let thin = doc.thin_roots();
        // Nodes that have come since the outline was read (a file that was missing then) get
        // the attributes that were kept for them.
        leojs::give_uas(&mut doc.outline, &mut doc.later_uas);
        // JSON for a name that says so, and for the file the outline was read from as JSON
        // whatever its name: it does not turn into XML under the same name.
        let as_json = leojs::is_json_name(&target) || (doc.read_as_json && path_before.as_deref() == Some(target.as_str()));
        let wrote = (|| {
            let serialized = if as_json {
                leojs::write_leojs_with(&doc.outline, &thin, &doc.later_uas)?
            } else {
                xml::write_leo_xml_thin(&doc.outline, &thin)?
            };
            if let Some(parent) = std::path::Path::new(&target).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            if let Some(stamp) = expected {
                // Write beside the original, recheck the stamp after running
                // hooks and serializing, then replace the file in one step.
                let path = std::fs::canonicalize(&target).map_err(|e| format!("Failed to access {target}: {e}"))?;
                personal::replace(&path, &serialized, Some(stamp))
            } else {
                std::fs::write(&target, serialized)
            }
            .map_err(|e| format!("Failed to write {target}: {e}"))
        })();
        if let Err(e) = wrote {
            // The outline is not at `target`: the next plain save goes where it went before.
            doc.outline.file_path = path_before;
            for e in write_errors {
                self.log_err(e);
            }
            return Err(e);
        }
        doc.read_as_json = as_json;
        let leo_p = PathBuf::from(&target);
        if let Some(st) = FileStamp::of(&leo_p) {
            doc.file_stamps.insert(leo_p, st);
        }
        doc.display_name = target
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&target)
            .to_string();
        doc.outline.changed = false;
        doc.ignored_stamps.clear();
        crate::model::update_nodes(&mut doc.outline.nodes, |n| n.dirty, |n| n.dirty = false);
        let name = doc.display_name.clone();
        doc.is_personal = self.personal.matches(&target);
        if doc.is_personal {
            self.personal.read_values(&doc.outline);
        }
        self.push_recent(&target);
        if written_ext > 0 {
            self.log_out(format!("wrote {written_ext} external file(s)"));
        }
        for e in write_errors {
            self.log_err(e);
        }
        self.log_out(format!("saved: {name}"));
        Ok(target)
    }

    /// Checks whether the active `.leo` file or any of its tracked external `@<file>` files
    /// have changed on disk since Leo last read or wrote them.
    pub fn check_external_changes(&self) -> ExternalChangesDto {
        self.external_changes(false)
    }

    pub fn external_changes(&self, on_focus: bool) -> ExternalChangesDto {
        let Some(doc) = self.active_doc() else {
            return ExternalChangesDto {
                leo_changed: false,
                leo_path: None,
                external_changed: Vec::new(),
            };
        };

        let leo_path = doc.outline.file_path.clone();
        let leo_changed = leo_path.as_deref().is_some_and(|p| doc.changed_on_disk(Path::new(p), on_focus));

        let mut external_changed = Vec::new();
        for (pos, ext_path) in atfile::external_file_targets(&doc.outline) {
            if doc.changed_on_disk(&ext_path, on_focus) {
                let headline = doc
                    .outline
                    .node_at(&pos)
                    .map(|n| n.headline.clone())
                    .unwrap_or_default();
                external_changed.push(ChangedExternalDto {
                    pos_id: encode_pos(&pos),
                    headline,
                    path: ext_path.display().to_string(),
                });
            }
        }

        ExternalChangesDto {
            leo_changed,
            leo_path,
            external_changed,
        }
    }

    /// Reloads externally modified `.leo` or `@<file>` files into the active outline and updates stamps.
    pub fn reload_external_changes(&mut self) -> Result<usize, String> {
        let changes = self.check_external_changes();
        if changes.leo_changed {
            self.revert_active()?;
            return Ok(1);
        }
        let mut reloaded = 0usize;
        for ch in changes.external_changed {
            if let Some(pos) = decode_pos(&ch.pos_id) {
                let res = {
                    let Some(doc) = self.active_doc_mut() else {
                        break;
                    };
                    doc.undo.record(&doc.outline, "Reload External File", None);
                    atfile::read_external_node_ex(&mut doc.outline, &pos, false)
                };
                match res {
                    Ok((p, _)) => {
                        if let Some(doc) = self.active_doc_mut() {
                            if let Some(st) = FileStamp::of(&p) {
                                doc.file_stamps.insert(p, st);
                            }
                            doc.outline.repair_positions();
                            // Only this file is now what the outline has. The other files keep
                            // what was recorded for them, so that a change the outline holds
                            // for one of them (a node moved into it, say) is still written.
                            doc.remember_file_texts(Some(&pos));
                        }
                        reloaded += 1;
                    }
                    Err(e) => self.log_err(e),
                }
            }
        }
        if reloaded > 0 {
            self.log_out(format!("reloaded {reloaded} externally changed file(s)"));
        }
        Ok(reloaded)
    }

    /// The user chose to write the outline over what changed outside: the files that changed are
    /// written by the next save whether or not the outline changed since it read them. (Without
    /// this, an untouched tree is not written, and the `.leo` file would then leave an `@file`
    /// tree to a file that holds something else.)
    pub fn overwrite_external_changes(&mut self) {
        let changed = self.check_external_changes().external_changed;
        if let Some(doc) = self.active_doc_mut() {
            for c in changed {
                doc.file_sigs.remove(&PathBuf::from(c.path));
            }
            for (path, stamp) in &mut doc.file_stamps {
                if let Some(current) = FileStamp::of(path) {
                    *stamp = current;
                }
            }
            doc.ignored_stamps.clear();
        }
    }

    /// Suppress repeat focus prompts only. Save still checks the original stamps.
    pub fn acknowledge_external_changes(&mut self) {
        if let Some(doc) = self.active_doc_mut() {
            doc.ignored_stamps = doc.file_stamps.keys()
                .filter_map(|p| FileStamp::of(p).map(|s| (p.clone(), s)))
                .collect();
        }
    }

    pub fn revert_active(&mut self) -> Result<(), String> {
        let path = self
            .active_doc()
            .and_then(|d| d.outline.file_path.clone())
            .ok_or("Outline has not been saved to disk yet")?;
        let content = atfile::read_text(Path::new(&path)).map_err(|e| format!("Failed to read {path}: {e}"))?;
        let (mut parsed, mut later_uas, read_as_json) = parse_outline(&content, &path)?;
        parsed.file_path = Some(path.clone());
        self.dress(&mut parsed);

        let mut stamps = HashMap::new();
        let leo_p = PathBuf::from(&path);
        if let Some(st) = FileStamp::of(&leo_p) {
            stamps.insert(leo_p, st);
        }
        let mut ext_count = 0usize;
        let mut kept_trees: Vec<(PosPath, PathBuf)> = Vec::new();
        let mut missing_files: Vec<String> = Vec::new();
        for (pos, target_path) in atfile::external_file_targets(&parsed) {
            if target_path.exists() {
                if keeps_own_tree(&parsed, &pos, &target_path, None) {
                    kept_trees.push((pos, target_path));
                    continue;
                }
                if let Ok((p, _)) = atfile::read_external_node_deferred(&mut parsed, &pos, false, None) {
                    if let Some(st) = FileStamp::of(&p) {
                        stamps.insert(p, st);
                    }
                    ext_count += 1;
                }
            } else {
                missing_files.push(not_found_note(&parsed, &pos, &target_path));
            }
        }
        leojs::give_uas(&mut parsed, &mut later_uas);
        parsed.garbage_collect();
        parsed.repair_positions();
        parsed.changed = false;
        crate::model::update_nodes(&mut parsed.nodes, |n| n.dirty, |n| n.dirty = false);

        let mut revert_notes = Vec::new();
        if let Some(doc) = self.active_doc_mut() {
            doc.outline = parsed;
            doc.ignored_stamps.clear();
            doc.file_stamps = stamps;
            doc.file_sigs.clear();
            doc.later_uas = later_uas;
            doc.read_as_json = read_as_json;
            doc.remember_file_texts(None);
            revert_notes = doc.keep_own_trees(&kept_trees);
            doc.undo.clear();
            doc.history.clear();
            doc.record_visit();
        }
        if self.personal.matches(&path) {
            if let Some(doc) = self.docs.iter().find(|d| Some(d.id) == self.active_id) {
                self.personal.read_values(&doc.outline);
            }
        }
        self.log_out(format!("reverted: {path} ({ext_count} external file(s) synced)"));
        self.log_missing_files(missing_files);
        for note in revert_notes {
            self.log_err(note);
        }
        Ok(())
    }

    pub fn state_dto(&self) -> WorkspaceStateDto {
        let files: Vec<OpenFileDto> = self
            .docs
            .iter()
            .map(|d| OpenFileDto {
                id: d.id,
                path: d.effective_path(),
                has_path: d.outline.file_path.is_some(),
                changed: d.outline.changed,
                active: self.active_id == Some(d.id),
            })
            .collect();

        if let Some(doc) = self.active_doc() {
            let (tree, expanded) = doc.outline.build_tree_view();
            let selected_id = Some(encode_pos(&doc.outline.selected));
            let sel_node = doc.outline.node_at(&doc.outline.selected);
            let counts = doc.outline.ref_counts_ref();
            let clone_count = counts.values().filter(|&&c| c > 1).count();
            let (gnx, headline, body, is_clone, is_marked, is_dirty, is_at_file) = match sel_node {
                Some(n) => (
                    n.gnx.clone(),
                    n.headline.clone(),
                    n.body.clone(),
                    counts.get(n.gnx.as_str()).copied().unwrap_or(0) > 1,
                    n.marked,
                    n.dirty,
                    n.at_file_directive().is_some(),
                ),
                None => (String::new(), String::new(), String::new(), false, false, false, false),
            };
            let selected_path = doc.outline.breadcrumb_path(&doc.outline.selected);
            let selected_language = doc.outline.detect_language(&doc.outline.selected);
            let selected_tab_width = doc.outline.detect_tabwidth(&doc.outline.selected);
            let (selected_wrap, selected_wrap_directive) = doc.outline.detect_wrap(&doc.outline.selected);
            let hoist_label = doc
                .outline
                .hoist_stack
                .last()
                .and_then(|p| doc.outline.node_at(p))
                .map(|n| n.headline.clone());

            WorkspaceStateDto {
                files,
                recent_files: self.recent_files.clone(),
                active_file_id: self.active_id,
                file_path: Some(doc.effective_path()),
                changed: doc.outline.changed,
                tree,
                expanded,
                selected_id,
                selected_gnx: gnx,
                selected_headline: headline,
                selected_body: body,
                selected_path,
                selected_language,
                selected_tab_width,
                selected_wrap,
                selected_wrap_directive,
                selected_is_clone: is_clone,
                selected_is_marked: is_marked,
                selected_is_dirty: is_dirty,
                selected_is_at_file: is_at_file,
                hoist_depth: doc.outline.hoist_stack.len(),
                hoist_label: hoist_label.clone(),
                can_undo: doc.undo.can_undo(),
                can_redo: doc.undo.can_redo(),
                node_count: doc.outline.nodes.len(),
                clone_count,
                script_buttons: doc.build_script_buttons(),
                custom_commands: self.available_commands(&doc.outline),
                chapters: doc.outline.scan_chapters(),
                active_chapter: hoist_label
                    .as_deref()
                    .and_then(|h| h.trim().strip_prefix("@chapter "))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| "main".to_string()),
                logs: self.logs.clone(),
                personal_revision: self.personal.revision,
                outline_settings: if doc.is_personal {
                    BTreeMap::new()
                } else {
                    doc.outline.own_settings().values.into_iter().map(|(k, v)| (k, v.value)).collect()
                },
            }
        } else {
            WorkspaceStateDto {
                files,
                recent_files: self.recent_files.clone(),
                active_file_id: None,
                file_path: None,
                changed: false,
                tree: Vec::new(),
                expanded: Vec::new(),
                selected_id: None,
                selected_gnx: String::new(),
                selected_headline: String::new(),
                selected_body: String::new(),
                selected_path: String::new(),
                selected_language: "plain".to_string(),
                selected_tab_width: -4,
                selected_wrap: false,
                selected_wrap_directive: None,
                selected_is_clone: false,
                selected_is_marked: false,
                selected_is_dirty: false,
                selected_is_at_file: false,
                hoist_depth: 0,
                hoist_label: None,
                can_undo: false,
                can_redo: false,
                node_count: 0,
                clone_count: 0,
                script_buttons: Vec::new(),
                custom_commands: Vec::new(),
                chapters: Vec::new(),
                active_chapter: "main".to_string(),
                logs: self.logs.clone(),
                personal_revision: self.personal.revision,
                outline_settings: BTreeMap::new(),
            }
        }
    }

    pub fn select(&mut self, pos_id: &str) {
        if let Some(doc) = self.active_doc_mut() {
            if let Some(path) = decode_pos(pos_id) {
                if doc.outline.gnx_at(&path).is_some() {
                    doc.outline.selected = path;
                    doc.record_visit();
                }
            }
        }
    }

    pub fn reveal_and_select(&mut self, pos_id: &str) {
        if let Some(doc) = self.active_doc_mut() {
            if let Some(path) = decode_pos(pos_id) {
                if doc.outline.gnx_at(&path).is_some() {
                    doc.outline.reveal_position(&path);
                    doc.outline.selected = path;
                    doc.record_visit();
                }
            }
        }
    }

    /// Selects the node a list of results names: the one at `pos_id` while it is still the node
    /// `gnx`, else that node where it is now (the outline changed since the list was made).
    /// Says which: "here", "moved", or "gone" when the outline has no such node any more.
    pub fn reveal_node(&mut self, pos_id: &str, gnx: &str) -> &'static str {
        let Some(doc) = self.active_doc_mut() else {
            return "gone";
        };
        let here = decode_pos(pos_id).filter(|path| doc.outline.gnx_at(path) == Some(gnx));
        let (path, found) = match here {
            Some(path) => (path, "here"),
            None => match doc.outline.find_position_of_gnx(gnx) {
                Some(path) => (path, "moved"),
                None => return "gone",
            },
        };
        doc.outline.reveal_position(&path);
        doc.outline.selected = path;
        doc.record_visit();
        found
    }

    pub fn goto_gnx(&mut self, gnx: &str) -> bool {
        if let Some(doc) = self.active_doc_mut() {
            if let Some(path) = doc.outline.find_position_of_gnx(gnx) {
                doc.outline.reveal_position(&path);
                doc.outline.selected = path;
                doc.record_visit();
                return true;
            }
        }
        false
    }

    pub fn copy_node(&mut self) -> Result<(), String> {
        let Some(doc) = self.active_doc() else {
            return Err("No active outline".to_string());
        };
        let clip = doc
            .outline
            .copy_subtree(&doc.outline.selected)
            .ok_or("No selected node")?;
        let title = doc
            .outline
            .node_at(&doc.outline.selected)
            .map(|n| n.headline.clone())
            .unwrap_or_default();
        self.clipboard = Some(clip);
        self.log_info(format!("copied node: {title}"));
        Ok(())
    }

    pub fn cut_node(&mut self) -> Result<(), String> {
        self.copy_node()?;
        let Some(doc) = self.active_doc_mut() else {
            return Err("No active outline".to_string());
        };
        let sel = doc.outline.selected.clone();
        doc.undo.record(&doc.outline, "Cut Node", None);
        doc.outline.delete_node(&sel)?;
        doc.record_visit();
        Ok(())
    }

    pub fn paste_node(&mut self, as_clone: bool) -> Result<(), String> {
        let clip = self
            .clipboard
            .clone()
            .ok_or("Node clipboard is empty")?;
        let Some(doc) = self.active_doc_mut() else {
            return Err("No active outline".to_string());
        };
        let sel = doc.outline.selected.clone();
        doc.undo.record(
            &doc.outline,
            if as_clone { "Paste Node as Clone" } else { "Paste Node" },
            None,
        );
        doc.outline.paste_subtree(&sel, &clip, as_clone)?;
        doc.record_visit();
        Ok(())
    }

    pub fn add_pinned_script_button(&mut self) -> Result<String, String> {
        let Some(doc) = self.active_doc_mut() else {
            return Err("No active outline".to_string());
        };
        let node = doc
            .outline
            .node_at(&doc.outline.selected)
            .ok_or("No selected node")?;
        let name = node
            .headline
            .trim()
            .trim_start_matches("@button ")
            .trim()
            .to_string();
        let gnx = node.gnx.clone();
        if !doc.pinned_buttons.iter().any(|(_, g)| g == &gnx) {
            doc.pinned_buttons.push((name.clone(), gnx));
        }
        self.log_info(format!("created script-button: {name}"));
        Ok(name)
    }

    pub fn remove_pinned_script_button(&mut self, gnx: &str) {
        if let Some(doc) = self.active_doc_mut() {
            doc.pinned_buttons.retain(|(_, g)| g != gnx);
        }
    }

    pub fn get_body_at(&self, pos_id: &str) -> String {
        let Some(doc) = self.active_doc() else {
            return String::new();
        };
        let Some(path) = decode_pos(pos_id) else {
            return String::new();
        };
        doc.outline
            .node_at(&path)
            .map(|n| n.body.clone())
            .unwrap_or_default()
    }

    pub fn set_body_at(&mut self, pos_id: &str, body: String) {
        let Some(doc) = self.active_doc_mut() else {
            return;
        };
        let Some(path) = decode_pos(pos_id) else {
            return;
        };
        doc.undo.record(&doc.outline, "Script Edit Body", None);
        let _ = doc.outline.set_body(&path, body);
    }

    pub fn insert_child_at(&mut self, pos_id: &str, headline: &str) -> Result<String, String> {
        self.insert_child_at_ex(pos_id, headline, true)
    }

    fn insert_child_at_ex(&mut self, pos_id: &str, headline: &str, record_undo: bool) -> Result<String, String> {
        let doc = self.active_doc_mut().ok_or("No active outline")?;
        let path = decode_pos(pos_id).ok_or("Invalid position")?;
        if record_undo {
            doc.undo.record(&doc.outline, "Script Insert Child", None);
        }
        let title = if headline.is_empty() { "New Child" } else { headline };
        let new_path = doc.outline.insert_child(&path, title)?;
        Ok(encode_pos(&new_path))
    }

    pub fn insert_after_at(&mut self, pos_id: &str, headline: &str) -> Result<String, String> {
        self.insert_after_at_ex(pos_id, headline, true)
    }

    fn insert_after_at_ex(&mut self, pos_id: &str, headline: &str, record_undo: bool) -> Result<String, String> {
        let doc = self.active_doc_mut().ok_or("No active outline")?;
        let path = decode_pos(pos_id).ok_or("Invalid position")?;
        if path.is_empty() {
            return Err("Invalid position".to_string());
        }
        if record_undo {
            doc.undo.record(&doc.outline, "Script Insert After", None);
        }
        let parent_path = &path[..path.len() - 1];
        let insert_idx = path[path.len() - 1] + 1;
        let title = if headline.is_empty() { "New Node" } else { headline };
        let new_gnx = doc.outline.alloc_node(title, "");
        if let Some(n) = doc.outline.nodes.get_mut(&new_gnx) {
            n.dirty = true;
        }
        let mut next = parent_path.to_vec();
        if parent_path.is_empty() {
            let idx = insert_idx.min(doc.outline.root_children.len());
            doc.outline.root_children.insert(idx, new_gnx);
            next.push(idx);
        } else {
            let p_gnx = doc.outline.gnx_at(parent_path).ok_or("Invalid parent")?.to_string();
            let children = &mut doc.outline.nodes.get_mut(&p_gnx).ok_or("Missing parent")?.children;
            let idx = insert_idx.min(children.len());
            children.insert(idx, new_gnx);
            next.push(idx);
        }
        doc.outline.changed = true;
        Ok(encode_pos(&next))
    }

    pub fn clone_at(&mut self, pos_id: &str) -> Result<String, String> {
        self.clone_at_ex(pos_id, true)
    }

    fn clone_at_ex(&mut self, pos_id: &str, record_undo: bool) -> Result<String, String> {
        let doc = self.active_doc_mut().ok_or("No active outline")?;
        let path = decode_pos(pos_id).ok_or("Invalid position")?;
        if record_undo {
            doc.undo.record(&doc.outline, "Script Clone", None);
        }
        let new_path = doc.outline.clone_node(&path)?;
        Ok(encode_pos(&new_path))
    }

    pub fn delete_at(&mut self, pos_id: &str) -> Result<(), String> {
        self.delete_at_ex(pos_id, true)
    }

    fn delete_at_ex(&mut self, pos_id: &str, record_undo: bool) -> Result<(), String> {
        let doc = self.active_doc_mut().ok_or("No active outline")?;
        let path = decode_pos(pos_id).ok_or("Invalid position")?;
        if record_undo {
            doc.undo.record(&doc.outline, "Script Delete", None);
        }
        doc.outline.delete_node(&path)?;
        Ok(())
    }

    pub fn set_marked_at(&mut self, pos_id: &str, marked: bool) {
        let Some(doc) = self.active_doc_mut() else {
            return;
        };
        let Some(path) = decode_pos(pos_id) else {
            return;
        };
        if let Some(gnx) = doc.outline.gnx_at(&path).map(|s| s.to_string()) {
            let needs_change = doc
                .outline
                .nodes
                .get(&gnx)
                .map(|n| n.marked != marked)
                .unwrap_or(false);
            if needs_change {
                doc.undo.record(&doc.outline, "Script Mark", None);
                if let Some(node) = doc.outline.nodes.get_mut(&gnx) {
                    node.marked = marked;
                }
                doc.outline.changed = true;
            }
        }
    }

    /// What the Preview shows for the node `gnx` (the selected node when empty): the text its
    /// tree composes. A node of an `@auto-md` tree shows the Markdown its file gets for it: its
    /// heading, its text and the sections below it.
    pub fn compose_by_gnx(&self, gnx: &str) -> String {
        let Some(doc) = self.active_doc() else {
            return String::new();
        };
        let pos = if gnx.is_empty() {
            Some(doc.outline.selected.clone())
        } else {
            doc.outline.find_position_of_gnx(gnx)
        };
        if let Some(pos) = pos {
            // The nearest file node at or above the node says whether this is Markdown.
            for depth in (1..=pos.len()).rev() {
                let Some(node) = doc.outline.node_at(&pos[..depth]) else { break };
                let Some((kind, rel_path)) = node.at_file_directive() else { continue };
                let lower = rel_path.to_lowercase();
                let is_md = matches!(kind, "@auto-md" | "@auto-markdown")
                    || (kind == "@auto" && (lower.ends_with(".md") || lower.ends_with(".markdown")));
                if !is_md {
                    break;
                }
                return match doc.outline.gnx_at(&pos) {
                    Some(root) if depth == pos.len() => crate::importer::compose_auto_markdown(&doc.outline, root),
                    Some(section) => crate::importer::compose_markdown_section(&doc.outline, section, pos.len() - depth),
                    None => String::new(),
                };
            }
        }
        self.script_text(gnx)
    }

    /// The text of the node `gnx` (the selected node when empty) as a script: its tree with
    /// `@others` and section references put in.
    pub fn script_text(&self, gnx: &str) -> String {
        let Some(doc) = self.active_doc() else {
            return String::new();
        };
        let target = if gnx.is_empty() {
            match doc.outline.gnx_at(&doc.outline.selected) {
                Some(g) => g,
                None => return String::new(),
            }
        } else {
            gnx
        };
        Self::compose_script(&doc.outline, target)
    }

    fn compose_script(outline: &Outline, target: &str) -> String {
        // A script is JavaScript or TypeScript unless it says it is Python, so that is how
        // its doc parts are written as comments.
        let pos = outline.find_position_of_gnx(target).unwrap_or_default();
        let mut ctx = crate::sentinels::file_context(outline, &pos);
        if !matches!(ctx.language.as_str(), "python" | "javascript" | "typescript") {
            let tab_width = ctx.tab_width;
            ctx = crate::sentinels::FileContext::for_language("javascript");
            ctx.tab_width = tab_width;
        }
        crate::sentinels::compose(outline, target, &ctx, false).public_text()
    }

    /// Runs the script of the node `gnx` (the selected node when empty): JavaScript or
    /// TypeScript, in the engine built into this program. A node that says `@language python`
    /// is handed to a `python3` on this machine instead, if there is one.
    pub fn run_script(&mut self, gnx: &str) -> Result<(), String> {
        let code = self.script_text(gnx);
        if code.trim().is_empty() {
            self.log_info("Execute script: node is empty.");
            return Ok(());
        }
        let lang = self.language_for_gnx(gnx);
        self.run_script_code(&code, &lang)
    }

    fn run_script_code(&mut self, code: &str, lang: &str) -> Result<(), String> {
        if lang == "python" {
            return self.run_python_code(code).map(|_| ());
        }
        const LABEL: &str = "Run Script";
        let before = self.active_doc().map(|d| (d.id, d.undo.checkpoint()));
        if let Some(doc) = self.active_doc_mut() {
            doc.undo.record(&doc.outline, LABEL, None);
        }
        let outcome = crate::script::run(self, code);
        if let (Some((id, cp)), Some(doc)) = (before, self.active_doc_mut()) {
            if doc.id == id {
                doc.outline.repair_positions();
                match &outcome {
                    // It changed nothing: where the selection is and which nodes are open is
                    // not a step to undo, and what could be redone still can.
                    Ok(o) if !o.mutated => doc.undo.rollback(cp),
                    _ => doc.undo.rollback_if_unchanged(cp, &doc.outline),
                }
            }
        }
        match outcome {
            Ok(o) => {
                match o.result {
                    Some(text) => self.log_out(text),
                    None if !o.logged => self.log_info("script finished."),
                    None => {}
                }
                Ok(())
            }
            Err(e) => {
                let explicit = matches!(lang, "javascript" | "typescript");
                if e.starts_with("script syntax error") && !explicit {
                    Err(format!(
                        "{e}\nScripts are JavaScript or TypeScript. For a Python script, put @language python in the node (it needs python3 on this machine)."
                    ))
                } else {
                    Err(e)
                }
            }
        }
    }

    /// Returns the detected language (`"python"`, `"javascript"`, `"rust"`, `"plain"`, ...) for `gnx` (or selected node).
    pub fn language_for_gnx(&self, gnx: &str) -> String {
        let Some(doc) = self.active_doc() else {
            return "plain".to_string();
        };
        if gnx.is_empty() {
            return doc.outline.detect_language(&doc.outline.selected);
        }
        if let Some(path) = doc.outline.find_position_of_gnx(gnx) {
            doc.outline.detect_language(&path)
        } else {
            "plain".to_string()
        }
    }

    /// Executes a composed script using the local `python3` interpreter with a lightweight Leo `(g, c, p)` shim.
    /// Captures `g.es(...)` / `print(...)` into the Log pane and applies any `p.h`/`p.b` edits back to the outline.
    pub fn run_python_script(&mut self, gnx: &str) -> Result<Vec<String>, String> {
        self.run_python_code(&self.script_text(gnx))
    }

    fn run_python_code(&mut self, code: &str) -> Result<Vec<String>, String> {
        if code.trim().is_empty() {
            return Ok(Vec::new());
        }

        // Snapshot minimal outline state for Python's `c` and `p` objects
        let (selected_gnx, selected_pos, file_path, nodes_json) = {
            let doc = self.active_doc().ok_or("No active outline")?;
            let sel_gnx = doc
                .outline
                .gnx_at(&doc.outline.selected)
                .unwrap_or("")
                .to_string();
            // A clone is in several places: `p` is the one that is selected, not the first.
            let sel_pos = encode_pos(&doc.outline.selected);
            let fp = doc.effective_path();
            let all_pos: Vec<serde_json::Value> = doc
                .outline
                .all_positions()
                .into_iter()
                .filter_map(|(path, g)| {
                    let n = doc.outline.nodes.get(&g)?;
                    Some(serde_json::json!({
                        "gnx": g,
                        "pos": encode_pos(&path),
                        "h": n.headline,
                        "b": n.body,
                        "marked": n.marked,
                    }))
                })
                .collect();
            (sel_gnx, sel_pos, fp, serde_json::Value::Array(all_pos))
        };

        let payload = serde_json::json!({
            "code": code,
            "hook": self.save_hook,
            "params": self.script_params,
            "selectedGnx": selected_gnx,
            "selectedPos": selected_pos,
            "filePath": file_path,
            "positions": nodes_json,
        })
        .to_string();

        let shim = r#"
import io, json, sys, traceback

data = json.loads(sys.stdin.read())
logs = []
mutations = {}
ops = []
_tmp_seq = [0]

class _G:
    def es(self, *args, **kwargs):
        sep = kwargs.get("sep", " ")
        logs.append(("log", sep.join(str(a) for a in args)))
    def es_print(self, *args, **kwargs):
        self.es(*args, **kwargs)
    def note(self, *args, **kwargs):
        sep = kwargs.get("sep", " ")
        logs.append(("info", sep.join(str(a) for a in args)))
    def warning(self, *args, **kwargs):
        sep = kwargs.get("sep", " ")
        logs.append(("error", sep.join(str(a) for a in args)))
    def error(self, *args, **kwargs):
        sep = kwargs.get("sep", " ")
        logs.append(("error", sep.join(str(a) for a in args)))

class _Pos:
    def __init__(self, d):
        self._d = d
        self.gnx = d["gnx"]
        self._pos = d["pos"]
    @property
    def h(self):
        return mutations.get(self.gnx, {}).get("h", self._d["h"])
    @h.setter
    def h(self, val):
        mutations.setdefault(self.gnx, {})["h"] = str(val)
    @property
    def b(self):
        return mutations.get(self.gnx, {}).get("b", self._d["b"])
    @b.setter
    def b(self, val):
        mutations.setdefault(self.gnx, {})["b"] = str(val)
    def isMarked(self):
        return bool(mutations.get(self.gnx, {}).get("marked", self._d.get("marked", False)))
    def setMarked(self, val=True):
        mutations.setdefault(self.gnx, {})["marked"] = bool(val)
    def copy(self):
        return _Pos(self._d)
    def parent(self):
        if "/" not in self._pos:
            return None
        pp = self._pos.rsplit("/", 1)[0]
        return next((x for x in _positions if x._pos == pp), None)
    def children(self):
        prefix = self._pos + "/"
        depth = self._pos.count("/") + 1
        return [x for x in _positions if x._pos.startswith(prefix) and x._pos.count("/") == depth]
    def subtree(self):
        prefix = self._pos + "/"
        return [x for x in _positions if x._pos.startswith(prefix)]
    def self_and_subtree(self):
        return [self] + self.subtree()
    def insertAsLastChild(self, headline="New Child"):
        _tmp_seq[0] += 1
        tmp_gnx = f"__tmp_{_tmp_seq[0]}__"
        idx = len(self.children())
        new_pos = f"{self._pos}/{idx}"
        np = _Pos({"gnx": tmp_gnx, "pos": new_pos, "h": str(headline), "b": "", "marked": False})
        _positions.append(np)
        ops.append({"op": "insert_child", "pos": self._pos, "gnx": self.gnx, "parentGnx": self.gnx, "headline": str(headline), "tmpGnx": tmp_gnx})
        return np
    def insertAfter(self, headline="New Node"):
        _tmp_seq[0] += 1
        tmp_gnx = f"__tmp_{_tmp_seq[0]}__"
        ops.append({"op": "insert_after", "pos": self._pos, "gnx": self.gnx, "headline": str(headline), "tmpGnx": tmp_gnx})
        np = _Pos({"gnx": tmp_gnx, "pos": self._pos + "_after", "h": str(headline), "b": "", "marked": False})
        _positions.append(np)
        return np
    def clone(self):
        ops.append({"op": "clone", "pos": self._pos, "gnx": self.gnx})
        return self.copy()
    def doDelete(self):
        ops.append({"op": "delete", "pos": self._pos, "gnx": self.gnx})

_positions = [_Pos(d) for d in data["positions"]]
_sel = next((x for x in _positions if x._pos == data.get("selectedPos") and x.gnx == data["selectedGnx"]), None)
if _sel is None:
    _sel = next((x for x in _positions if x.gnx == data["selectedGnx"]), _positions[0] if _positions else None)

class _Cmdr:
    def __init__(self):
        self.p = _sel
    def all_positions(self):
        return list(_positions)
    def all_unique_nodes(self):
        seen = set()
        out = []
        for x in _positions:
            if x.gnx not in seen:
                seen.add(x.gnx)
                out.append(x)
        return out
    def fileName(self):
        return data["filePath"]
    def selectPosition(self, pos):
        if pos is not None:
            self.p = pos
            ops.append({"op": "select", "gnx": pos.gnx})
    def save(self):
        ops.append({"op": "save"})
    def redraw(self):
        pass

g = _G()
c = _Cmdr()
p = c.p

buf = io.StringIO()
old_stdout = sys.stdout
sys.stdout = buf
err = None
try:
    exec(compile(data["code"], "<leo-script>", "exec"), {"g": g, "c": c, "p": p, "hook": data["hook"],
        "script_args": data["params"]["args"], "args": data["params"]["args"],
        "script_output": data["params"]["output"], "__name__": "__main__"})
except Exception:
    err = traceback.format_exc()
finally:
    sys.stdout = old_stdout

out_text = buf.getvalue()
if out_text:
    for line in out_text.splitlines():
        logs.append(("log", line))

print(json.dumps({"logs": logs, "mutations": mutations, "ops": ops, "error": err}))
"#;

        // A script that never ends would hold the whole program: it is stopped after a while.
        let mut python = std::process::Command::new(self.python_program());
        python.args(["-c", shim]);
        let seconds = self.python_seconds;
        let output = crate::script::run_child(python, Some(payload.into_bytes()), seconds)
            .map_err(|e| format!("Failed to launch python3: {e}"))?;
        if output.timed_out {
            return Err(format!(
                "The Python script was stopped: it was not done after {seconds} seconds. Nothing it did to the outline was taken."
            ));
        }
        if output.code != Some(0) {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                "python3 exited with non-zero status".to_string()
            } else {
                stderr
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let parsed: serde_json::Value = serde_json::from_str(stdout.trim())
            .map_err(|e| format!("Invalid python3 bridge output: {e}"))?;

        // Record one single undo step for all tree ops and mutations produced by the Python script.
        let before_undo = self.active_doc().map(|d| (d.id, d.undo.checkpoint()));
        if let Some(doc) = self.active_doc_mut() {
            doc.undo.record(&doc.outline, "Run Python Script", None);
        }
        let mut mutated = false;

        let mut save_asked = false;
        // Apply tree mutation ops queued by the Python script first (mapping temp GNXs to real GNXs)
        let mut tmp_gnx_map: HashMap<String, String> = HashMap::new();
        let hoist = self.active_doc().map(|d| (d.id, d.outline.hoist_marks()));
        if let Some(ops) = parsed.get("ops").and_then(|v| v.as_array()) {
            // The script saw the outline as it was before it ran, and names nodes by where they
            // were then. Each operation moves the nodes after it, so every place the script
            // names is kept as the nodes on the way to it, and found again when its turn comes.
            let mut trails: HashMap<String, Vec<(String, usize)>> = HashMap::new();
            if let Some(doc) = self.active_doc() {
                for op in ops {
                    if let Some(pos) = op.get("pos").and_then(|v| v.as_str()) {
                        if let Some(trail) = decode_pos(pos).and_then(|path| doc.outline.trail_of(&path)) {
                            trails.insert(pos.to_string(), trail);
                        }
                    }
                }
            }
            for op in ops {
                let kind = op.get("op").and_then(|v| v.as_str()).unwrap_or("");
                // Where the node of this operation is now: a node the script made is known by
                // its gnx, any other by its trail. `None`: it is gone (an earlier operation
                // deleted it or a node above it), and the operation is skipped.
                let now_at: Option<String> = {
                    let raw_gnx = op
                        .get("gnx")
                        .or_else(|| op.get("parentGnx"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let raw_pos = op.get("pos").and_then(|v| v.as_str()).unwrap_or("");
                    self.active_doc()
                        .and_then(|doc| match tmp_gnx_map.get(raw_gnx) {
                            Some(real) => doc.outline.find_position_of_gnx(real),
                            None => trails
                                .get(raw_pos)
                                .and_then(|trail| doc.outline.follow_trail(trail))
                                .or_else(|| {
                                    (kind == "insert_child")
                                        .then(|| doc.outline.find_position_of_gnx(raw_gnx))
                                        .flatten()
                                }),
                        })
                        .map(|path| encode_pos(&path))
                };
                match kind {
                    "insert_child" => {
                        let Some(pos) = now_at.as_deref() else { continue };
                        let headline = op.get("headline").and_then(|v| v.as_str()).unwrap_or("New Child");
                        if let Ok(new_pos_id) = self.insert_child_at_ex(pos, headline, false) {
                            mutated = true;
                            if let Some(tmp_g) = op.get("tmpGnx").and_then(|v| v.as_str()) {
                                if let Some(new_path) = decode_pos(&new_pos_id) {
                                    if let Some(real_g) = self.active_doc().and_then(|d| d.outline.gnx_at(&new_path)).map(|s| s.to_string()) {
                                        tmp_gnx_map.insert(tmp_g.to_string(), real_g);
                                    }
                                }
                            }
                        }
                    }
                    "insert_after" => {
                        let Some(pos) = now_at.as_deref() else { continue };
                        let headline = op.get("headline").and_then(|v| v.as_str()).unwrap_or("New Node");
                        if let Ok(new_pos_id) = self.insert_after_at_ex(pos, headline, false) {
                            mutated = true;
                            if let Some(tmp_g) = op.get("tmpGnx").and_then(|v| v.as_str()) {
                                if let Some(new_path) = decode_pos(&new_pos_id) {
                                    if let Some(real_g) = self.active_doc().and_then(|d| d.outline.gnx_at(&new_path)).map(|s| s.to_string()) {
                                        tmp_gnx_map.insert(tmp_g.to_string(), real_g);
                                    }
                                }
                            }
                        }
                    }
                    "clone" => {
                        let Some(pos) = now_at.as_deref() else { continue };
                        if self.clone_at_ex(pos, false).is_ok() {
                            mutated = true;
                        }
                    }
                    "delete" => {
                        let Some(pos) = now_at.as_deref() else { continue };
                        if self.delete_at_ex(pos, false).is_ok() {
                            mutated = true;
                        }
                    }
                    "select" => {
                        let raw_g = op.get("gnx").and_then(|v| v.as_str()).unwrap_or("");
                        let real_g = tmp_gnx_map.get(raw_g).map(|s| s.as_str()).unwrap_or(raw_g);
                        let _ = self.goto_gnx(real_g);
                    }
                    "save" => {
                        // After everything the script did is in the outline (its changes of
                        // text come below): a save here would write the outline without them.
                        save_asked = true;
                    }
                    _ => {}
                }
            }
        }

        if let (Some((id, marks)), Some(doc)) = (hoist, self.active_doc_mut()) {
            if doc.id == id {
                doc.outline.restore_hoist(marks);
            }
        }

        // Apply any node headline/body/marked mutations (including onto newly created temp nodes!)
        if let Some(muts) = parsed.get("mutations").and_then(|v| v.as_object()) {
            if !muts.is_empty() {
                if let Some(doc) = self.active_doc_mut() {
                    for (raw_gnx, fields) in muts {
                        let target_gnx = tmp_gnx_map
                            .get(raw_gnx)
                            .map(|s| s.as_str())
                            .unwrap_or(raw_gnx.as_str());
                        if let Some(node) = doc.outline.nodes.get_mut(target_gnx) {
                            if let Some(h) = fields.get("h").and_then(|v| v.as_str()) {
                                let clean = crate::model::one_line(h);
                                if node.headline != clean {
                                    node.headline = clean;
                                    node.dirty = true;
                                    doc.outline.changed = true;
                                    mutated = true;
                                }
                            }
                            if let Some(b) = fields.get("b").and_then(|v| v.as_str()) {
                                if node.body != b {
                                    node.body = b.to_string();
                                    node.dirty = true;
                                    doc.outline.changed = true;
                                    mutated = true;
                                }
                            }
                            if let Some(m) = fields.get("marked").and_then(|v| v.as_bool()) {
                                if node.marked != m {
                                    node.marked = m;
                                    doc.outline.changed = true;
                                    mutated = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        if let (Some((id, cp)), Some(doc)) = (before_undo, self.active_doc_mut()) {
            if doc.id == id {
                doc.outline.repair_positions();
                if !mutated {
                    doc.undo.rollback(cp);
                } else {
                    doc.undo.rollback_if_unchanged(cp, &doc.outline);
                }
            }
        }

        if save_asked {
            if let Err(e) = self.save_active(None) {
                self.log_err(format!("c.save(): {e}"));
            }
        }

        let mut collected = Vec::new();
        if let Some(arr) = parsed.get("logs").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(pair) = item.as_array() {
                    let kind = pair.first().and_then(|v| v.as_str()).unwrap_or("log");
                    let text = pair.get(1).and_then(|v| v.as_str()).unwrap_or("");
                    self.log_msg(kind, text);
                    collected.push(text.to_string());
                }
            }
        }

        if let Some(err) = parsed.get("error").and_then(|v| v.as_str()) {
            if !err.is_empty() {
                // The caller puts the error in the log, once.
                return Err(err.trim_end().to_string());
            }
        }

        if collected.is_empty() {
            self.log_info("script finished.");
        }
        Ok(collected)
    }

    pub fn nav_search(&self, query: &str, include_bodies: bool, scope: u8) -> Vec<NavEntryDto> {
        let Some(doc) = self.active_doc() else {
            return Vec::new();
        };
        find::nav_search(&doc.outline, query, include_bodies, scope)
    }

    pub fn nav_quick_list(&self, kind: &str) -> Vec<NavEntryDto> {
        let Some(doc) = self.active_doc() else {
            return Vec::new();
        };
        find::nav_quick_list(&doc.outline, kind, &doc.history)
    }

    pub fn find_step(&mut self, opts: &SearchOptions, forward: bool) -> Option<SearchHit> {
        let doc = self.active_doc_mut()?;
        let last_key = doc.last_find_key.clone();
        let hit = find::find_step(&mut doc.outline, opts, forward, last_key.as_deref())?;
        doc.last_find_key = Some(format!("{}:{}:{}", hit.pos_id, hit.line, hit.column));
        doc.record_visit();
        Some(hit)
    }

    pub fn replace_one(&mut self, opts: &SearchOptions, replacement: &str, then_find: bool) -> (bool, Option<SearchHit>) {
        let Some(doc) = self.active_doc_mut() else {
            return (false, None);
        };
        doc.undo.record(&doc.outline, "Replace", None);
        let found = doc.last_find_key.clone();
        let replaced = find::replace_one_in_selected(&mut doc.outline, opts, replacement, found.as_deref());
        let next = if then_find {
            let last = doc.last_find_key.clone();
            let h = find::find_step(&mut doc.outline, opts, true, last.as_deref());
            if let Some(ref hit) = h {
                doc.last_find_key = Some(format!("{}:{}:{}", hit.pos_id, hit.line, hit.column));
                doc.record_visit();
            }
            h
        } else {
            None
        };
        (replaced, next)
    }

    pub fn replace_all(&mut self, opts: &SearchOptions, replacement: &str) -> usize {
        let Some(doc) = self.active_doc_mut() else {
            return 0;
        };
        doc.undo.record(&doc.outline, "Replace All", None);
        let n = find::replace_all(&mut doc.outline, opts, replacement);
        self.log_out(format!("replaced {n} occurrence(s) of '{}'", opts.query));
        n
    }

    pub fn clone_find_all(&mut self, opts: &SearchOptions) -> Result<usize, String> {
        let Some(doc) = self.active_doc_mut() else {
            return Err("No active outline".to_string());
        };
        doc.undo.record(&doc.outline, "Clone-Find", None);
        let (_, count) = find::clone_find_all(&mut doc.outline, opts)?;
        doc.record_visit();
        self.log_out(format!("clone-find '{}': gathered {count} live clone(s)", opts.query));
        Ok(count)
    }

    /// Complete catalog of Leo commands exposed to the Minibuffer autocomplete.
    pub fn command_catalog() -> &'static [LeoCommandDto] {
        &[
            LeoCommandDto { name: "insert-node", does: "Insert a new sibling node after the selected node" },
            LeoCommandDto { name: "insert-child", does: "Insert a new child node under the selected node" },
            LeoCommandDto { name: "clone-node", does: "Create a live clone of the selected node" },
            LeoCommandDto { name: "delete-node", does: "Delete the selected node occurrence" },
            LeoCommandDto { name: "cut-node", does: "Cut the selected node to the node clipboard" },
            LeoCommandDto { name: "copy-node", does: "Copy the selected node to the node clipboard" },
            LeoCommandDto { name: "paste-node", does: "Paste the clipboard node as a new copy" },
            LeoCommandDto { name: "paste-retaining-clones", does: "Paste the clipboard node as a live clone" },
            LeoCommandDto { name: "move-outline-up", does: "Move the selected node up among siblings" },
            LeoCommandDto { name: "move-outline-down", does: "Move the selected node down among siblings" },
            LeoCommandDto { name: "move-outline-left", does: "Move the selected node out one level" },
            LeoCommandDto { name: "move-outline-right", does: "Move the selected node under its previous sibling" },
            LeoCommandDto { name: "promote", does: "Promote all children of the selected node to siblings" },
            LeoCommandDto { name: "demote", does: "Demote all following siblings into children" },
            LeoCommandDto { name: "sort-siblings", does: "Sort siblings of the selected node alphabetically" },
            LeoCommandDto { name: "sort-children", does: "Sort children of the selected node alphabetically" },
            LeoCommandDto { name: "hoist", does: "Hoist the outline to focus on the selected subtree" },
            LeoCommandDto { name: "dehoist", does: "Exit one hoist level" },
            LeoCommandDto { name: "toggle-mark", does: "Mark or unmark the selected node" },
            LeoCommandDto { name: "mark-subheads", does: "Mark all descendant nodes" },
            LeoCommandDto { name: "mark-changed-items", does: "Mark all modified (dirty) nodes" },
            LeoCommandDto { name: "unmark-all", does: "Clear all marks in the outline" },
            LeoCommandDto { name: "expand-all", does: "Expand all nodes in the outline" },
            LeoCommandDto { name: "expand-all-subheads", does: "Expand all nodes under the selected node" },
            LeoCommandDto { name: "contract-all", does: "Collapse all nodes in the outline" },
            LeoCommandDto { name: "contract-all-other-nodes", does: "Collapse everything except the path to this node" },
            LeoCommandDto { name: "expand-to-level-1", does: "Expand outline to level 1" },
            LeoCommandDto { name: "expand-to-level-2", does: "Expand outline to level 2" },
            LeoCommandDto { name: "expand-to-level-3", does: "Expand outline to level 3" },
            LeoCommandDto { name: "goto-next-visible", does: "Select the next visible node" },
            LeoCommandDto { name: "goto-prev-visible", does: "Select the previous visible node" },
            LeoCommandDto { name: "contract-or-go-left", does: "Collapse the node, or move to its parent" },
            LeoCommandDto { name: "expand-and-go-right", does: "Expand the node, or move to its first child" },
            LeoCommandDto { name: "goto-next-marked", does: "Jump to the next marked node" },
            LeoCommandDto { name: "goto-next-changed", does: "Jump to the next modified node" },
            LeoCommandDto { name: "goto-next-clone", does: "Jump to the next clone of the selected node" },
            LeoCommandDto { name: "goto-first-node", does: "Jump to the first node in the outline" },
            LeoCommandDto { name: "goto-last-node", does: "Jump to the last visible node" },
            LeoCommandDto { name: "undo", does: "Undo the last outline or text change" },
            LeoCommandDto { name: "redo", does: "Redo the last undone change" },
            LeoCommandDto { name: "clone-find-all", does: "Usage: clone-find-all <query> — gather live clones of matches" },
            LeoCommandDto { name: "write-at-file-nodes", does: "Write all @clean / @file / @edit external files to disk" },
            LeoCommandDto { name: "write-selected-at-file", does: "Write the selected @clean / @file / @edit node to disk" },
            LeoCommandDto { name: "refresh-from-disk", does: "Sync the selected @clean / @file / @edit node from disk" },
            LeoCommandDto { name: "revert", does: "Revert the active outline to its last saved state on disk" },
            LeoCommandDto { name: "script-button", does: "Pin the selected node as a button in the script-button bar" },
            LeoCommandDto { name: "new-outline", does: "Open a fresh untitled outline tab" },
            LeoCommandDto { name: "open-md-examples", does: "Open the built-in Markdown and diagram examples" },
            LeoCommandDto { name: "open", does: "Usage: open <path> — open a .leo outline from disk" },
            LeoCommandDto { name: "save", does: "Save the active outline to disk" },
            LeoCommandDto { name: "save-as", does: "Usage: save-as <path> — save the active outline to a new path" },
            LeoCommandDto { name: "import-file", does: "Usage: import-file <path> — import a file as @clean outline nodes (Markdown: @auto-md)" },
            LeoCommandDto { name: "recursive-import", does: "Usage: recursive-import <dir> — recursively import a directory into @clean nodes" },
            LeoCommandDto { name: "chapter-select", does: "Usage: chapter-select <name|main> — switch active @chapter" },
        ]
    }

    /// Executes a Leo command by name (with optional arguments, e.g. `open foo.leo`, `clone-find-all greet`).
    pub fn run_command(&mut self, raw: &str) -> Result<String, String> {
        let before = self.active_doc().map(|d| (d.id, d.undo.checkpoint()));
        let hoist = self.active_doc().map(|d| (d.id, d.outline.hoist_marks()));
        let result = self.run_command_inner(raw);
        // A command may move the node the outline is hoisted to (a change in a clone of the
        // list it is in): the hoist stays on that node.
        if let (Some((id, marks)), Some(doc)) = (hoist, self.active_doc_mut()) {
            if doc.id == id {
                doc.outline.restore_hoist(marks);
            }
        }
        // Commands record their undo step before they work; one that then failed or changed
        // nothing leaves none and preserves the prior redo stack.
        if let (Some((id, cp)), Some(doc)) = (before, self.active_doc_mut()) {
            if doc.id == id {
                doc.undo.rollback_if_unchanged(cp, &doc.outline);
            }
        }
        result
    }

    fn run_command_inner(&mut self, raw: &str) -> Result<String, String> {
        let trimmed = raw.trim().trim_start_matches(['-', '!']);
        if trimmed.is_empty() {
            return Ok(String::new());
        }
        let (cmd, arg) = match trimmed.split_once(' ') {
            Some((c, a)) => (c.trim().to_lowercase(), a.trim()),
            None => (trimmed.to_lowercase(), ""),
        };

        if self.save_hook.is_some() && matches!(cmd.as_str(), "new-outline" | "open" | "open-md-examples" | "revert" | "execute-script" | "run-script") {
            return Err(format!("{cmd} is unavailable inside a save hook"));
        }
        match cmd.as_str() {
            "@command" => self.run_custom_command(arg),
            "new-outline" => {
                self.new_outline();
                Ok("Created new outline".to_string())
            }
            "open-md-examples" => {
                self.open_markdown_examples()?;
                Ok(format!("Opened {MARKDOWN_EXAMPLES}"))
            }
            "open" => {
                if arg.is_empty() {
                    return Err("Usage: open <path-to-file.leo>".to_string());
                }
                self.open_file(arg)?;
                Ok(format!("Opened {arg}"))
            }
            "save" => {
                let p = self.save_active(None)?;
                Ok(format!("Saved {p}"))
            }
            "save-as" => {
                if arg.is_empty() {
                    return Err("Usage: save-as <path-to-file.leo>".to_string());
                }
                let p = self.save_active(Some(arg))?;
                Ok(format!("Saved {p}"))
            }
            "revert" => {
                self.revert_active()?;
                Ok("Reverted outline".to_string())
            }
            "insert-node" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Insert Node", None);
                let title = if arg.is_empty() { "New Node" } else { arg };
                doc.outline.insert_node(&sel, title)?;
                doc.record_visit();
                Ok(format!("Inserted '{title}'"))
            }
            "insert-child" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Insert Child", None);
                let title = if arg.is_empty() { "New Child" } else { arg };
                doc.outline.insert_child(&sel, title)?;
                doc.record_visit();
                Ok(format!("Inserted child '{title}'"))
            }
            "clone-node" | "clone_node" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Clone Node", None);
                doc.outline.clone_node(&sel)?;
                doc.record_visit();
                Ok("Cloned node".to_string())
            }
            "delete-node" | "delete_node" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Delete Node", None);
                doc.outline.delete_node(&sel)?;
                doc.record_visit();
                Ok("Deleted node".to_string())
            }
            "cut-node" => {
                self.cut_node()?;
                Ok("Cut node".to_string())
            }
            "copy-node" => {
                self.copy_node()?;
                Ok("Copied node".to_string())
            }
            "paste-node" => {
                self.paste_node(false)?;
                Ok("Pasted node".to_string())
            }
            "paste-retaining-clones" => {
                self.paste_node(true)?;
                Ok("Pasted node as clone".to_string())
            }
            "move-outline-up" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Move Up", None);
                doc.outline.move_up(&sel)?;
                Ok(String::new())
            }
            "move-outline-down" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Move Down", None);
                doc.outline.move_down(&sel)?;
                Ok(String::new())
            }
            "move-outline-left" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Move Left", None);
                doc.outline.move_left(&sel)?;
                Ok(String::new())
            }
            "move-outline-right" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Move Right", None);
                doc.outline.move_right(&sel)?;
                Ok(String::new())
            }
            "promote" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Promote", None);
                doc.outline.promote(&sel)?;
                Ok("Promoted children".to_string())
            }
            "demote" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Demote", None);
                doc.outline.demote(&sel)?;
                Ok("Demoted siblings".to_string())
            }
            "sort-siblings" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Sort Siblings", None);
                doc.outline.sort_siblings(&sel)?;
                self.log_info("sorted siblings");
                Ok("Sorted siblings".to_string())
            }
            "sort-children" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Sort Children", None);
                doc.outline.sort_children(&sel)?;
                self.log_info("sorted children");
                Ok("Sorted children".to_string())
            }
            "hoist" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.outline.hoist(&sel)?;
                let h = doc.outline.node_at(&sel).map(|n| n.headline.clone()).unwrap_or_default();
                self.log_info(format!("hoisted: {h}"));
                Ok(format!("Hoisted '{h}'"))
            }
            "dehoist" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if doc.outline.dehoist() {
                    self.log_info("de-hoisted outline");
                    Ok("De-hoisted".to_string())
                } else {
                    Err("Outline is not hoisted".to_string())
                }
            }
            "toggle-mark" | "toggle_mark" | "mark" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Toggle Mark", None);
                doc.outline.toggle_mark(&sel)?;
                Ok(String::new())
            }
            "mark-subheads" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Mark Subheads", None);
                let n = doc.outline.mark_subheads(&sel);
                self.log_info(format!("marked {n} subhead(s)"));
                Ok(format!("Marked {n} subhead(s)"))
            }
            "mark-changed-items" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.undo.record(&doc.outline, "Mark Changed", None);
                let n = doc.outline.mark_changed_items();
                self.log_info(format!("marked {n} changed node(s)"));
                Ok(format!("Marked {n} changed node(s)"))
            }
            "unmark-all" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.undo.record(&doc.outline, "Unmark All", None);
                let n = doc.outline.unmark_all();
                self.log_info(format!("unmarked {n} node(s)"));
                Ok(format!("Unmarked {n} node(s)"))
            }
            "expand-all" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.outline.expand_all();
                Ok(String::new())
            }
            "expand-all-subheads" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.outline.expand_all_subheads(&sel);
                Ok(String::new())
            }
            "contract-all" | "collapse-all" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.outline.collapse_all();
                Ok(String::new())
            }
            "contract-all-other-nodes" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.outline.contract_all_other_nodes(&sel);
                Ok(String::new())
            }
            "expand-to-level-1" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.outline.expand_to_level(1);
                Ok(String::new())
            }
            "expand-to-level-2" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.outline.expand_to_level(2);
                Ok(String::new())
            }
            "expand-to-level-3" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.outline.expand_to_level(3);
                Ok(String::new())
            }
            "goto-next-visible" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if doc.outline.goto_next_visible() {
                    doc.record_visit();
                }
                Ok(String::new())
            }
            "goto-prev-visible" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if doc.outline.goto_prev_visible() {
                    doc.record_visit();
                }
                Ok(String::new())
            }
            "contract-or-go-left" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if doc.outline.contract_or_go_left() {
                    doc.record_visit();
                }
                Ok(String::new())
            }
            "expand-and-go-right" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if doc.outline.expand_and_go_right() {
                    doc.record_visit();
                }
                Ok(String::new())
            }
            "goto-next-marked" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if !doc.outline.goto_next_marked() {
                    self.log_info("no marked node found");
                } else {
                    doc.record_visit();
                }
                Ok(String::new())
            }
            "goto-next-changed" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if !doc.outline.goto_next_changed() {
                    self.log_info("no changed node found");
                } else {
                    doc.record_visit();
                }
                Ok(String::new())
            }
            "goto-next-clone" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if !doc.outline.goto_next_clone() {
                    self.log_info("no other clone of this node");
                } else {
                    doc.record_visit();
                }
                Ok(String::new())
            }
            "goto-first-node" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.outline.goto_first_node();
                doc.record_visit();
                Ok(String::new())
            }
            "goto-last-node" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.outline.goto_last_node();
                doc.record_visit();
                Ok(String::new())
            }
            "undo" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if let Some(label) = doc.undo.undo(&mut doc.outline) {
                    self.log_info(format!("undo: {label}"));
                    Ok(format!("Undo: {label}"))
                } else {
                    Ok(String::new())
                }
            }
            "redo" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                if let Some(label) = doc.undo.redo(&mut doc.outline) {
                    self.log_info(format!("redo: {label}"));
                    Ok(format!("Redo: {label}"))
                } else {
                    Ok(String::new())
                }
            }
            "clone-find-all" => {
                if arg.is_empty() {
                    return Err("Usage: clone-find-all <query>".to_string());
                }
                let opts = SearchOptions {
                    query: arg.to_string(),
                    case_sensitive: false,
                    whole_word: false,
                    regexp: false,
                    search_headline: true,
                    search_body: true,
                    scope: 0,
                    mark_finds: false,
                    mark_changes: false,
                };
                let n = self.clone_find_all(&opts)?;
                Ok(format!("Clone-Find gathered {n} node(s)"))
            }
            "write-at-file-nodes" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let positions = atfile::find_all_external_positions(&doc.outline);
                if positions.is_empty() {
                    self.log_info("no @clean / @file / @edit nodes in outline");
                    return Ok(String::new());
                }
                let settings = doc.outline.parse_settings();
                let mut written = 0usize;
                let mut same = 0usize;
                let mut errors: Vec<String> = Vec::new();
                for pos in positions {
                    let ext = match atfile::compose_external(&doc.outline, &pos, Some(&settings)) {
                        Ok(ext) => ext,
                        Err(e) => {
                            errors.push(e);
                            continue;
                        }
                    };
                    match atfile::write_composed(&ext) {
                        Ok(wrote) => {
                            if wrote {
                                written += 1;
                            } else {
                                same += 1;
                            }
                            if let Some(st) = FileStamp::of(&ext.path) {
                                doc.file_stamps.insert(ext.path.clone(), st);
                            }
                            doc.file_sigs.insert(ext.path.clone(), text_hash(&ext.content));
                        }
                        Err(e) => errors.push(e),
                    }
                }
                let failed = errors.len();
                for e in errors {
                    self.log_err(e);
                }
                let mut msg = format!("Wrote {written} external file(s)");
                if same > 0 {
                    msg.push_str(&format!(", {same} unchanged"));
                }
                if failed > 0 {
                    msg.push_str(&format!(", {failed} not written"));
                }
                self.log_out(msg.to_lowercase());
                Ok(msg)
            }
            "write-selected-at-file" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                let path = atfile::write_external_node(&doc.outline, &sel)?;
                if let Some(st) = FileStamp::of(&path) {
                    doc.file_stamps.insert(path.clone(), st);
                }
                doc.remember_file_texts(Some(&sel));
                self.log_out(format!("wrote: {}", path.display()));
                Ok(format!("Wrote {}", path.display()))
            }
            "refresh-from-disk" => {
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Refresh from Disk", None);
                let (path, updated) = atfile::read_external_node(&mut doc.outline, &sel)?;
                if let Some(st) = FileStamp::of(&path) {
                    doc.file_stamps.insert(path.clone(), st);
                }
                doc.remember_file_texts(Some(&sel));
                self.log_out(format!("refreshed {} ({updated} node(s) updated)", path.display()));
                Ok(format!("Refreshed {}", path.display()))
            }
            "execute-script" | "run-script" => {
                self.run_script("")?;
                Ok(String::new())
            }
            "script-button" => {
                let name = self.add_pinned_script_button()?;
                Ok(format!("Pinned button '{name}'"))
            }
            "import-file" => {
                if arg.is_empty() {
                    return Err("Usage: import-file <path>".to_string());
                }
                let p = crate::atfile::expand_tilde(arg);
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                // The node stands for the file that is imported, wherever that is: its headline
                // gives the way to it from the directory the node's files are in (the outline's,
                // or what `@path` nodes above say). Without a saved outline, the whole path.
                let base = atfile::resolve_external_path_for_pos(&doc.outline, &sel, "");
                let whole = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone()).display().to_string();
                let shown = if base.as_os_str().is_empty() || !base.is_absolute() {
                    whole
                } else {
                    crate::importer::relative_path(&base, &p).unwrap_or(whole)
                };
                doc.undo.record(&doc.outline, "Import File", None);
                crate::importer::import_file_as(&mut doc.outline, &sel, &p, &shown)?;
                doc.record_visit();
                self.log_out(format!("imported file: {}", p.display()));
                Ok(format!("Imported {}", p.display()))
            }
            "recursive-import" => {
                if arg.is_empty() {
                    return Err("Usage: recursive-import <directory>".to_string());
                }
                let dir = crate::atfile::expand_tilde(arg);
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                let sel = doc.outline.selected.clone();
                doc.undo.record(&doc.outline, "Recursive Import", None);
                let count = crate::importer::recursive_import(&mut doc.outline, &sel, &dir)?;
                doc.record_visit();
                self.log_out(format!("recursively imported {count} file(s) from {}", dir.display()));
                Ok(format!("Imported {count} file(s)"))
            }
            "chapter-select" => {
                let target = if arg.is_empty() { "main" } else { arg };
                let doc = self.active_doc_mut().ok_or("No active outline")?;
                doc.outline.select_chapter(target)?;
                self.log_info(format!("chapter: {target}"));
                Ok(format!("Chapter: {target}"))
            }
            _ if self.save_hook.is_none() => self.run_custom_command(trimmed),
            other => Err(format!("Unknown command: {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_v4(gnx: &str) {
        let id = uuid::Uuid::parse_str(gnx).unwrap();
        assert_eq!(id.get_version_num(), 4);
        assert_eq!(id.get_variant(), uuid::Variant::RFC4122);
        assert_eq!(id.to_string(), gnx);
    }

    #[test]
    fn independent_edits_of_the_same_file_get_distinct_uuids_even_with_the_same_leo_id() {
        let mut ws = Workspace::new();
        ws.set_user_settings(&BTreeMap::from([("leo_id".into(), "wzy".into())]));
        ws.new_outline();
        assert_v4(&ws.state_dto().selected_gnx);
        let base = r#"<leo_file><vnodes><v t="wzy.20261224223500.1"><vh>root</vh></v></vnodes><tnodes/></leo_file>"#;
        let mut ids = HashSet::new();
        for headline in ["b1", "b2"] {
            ws.open_xml(base, "").unwrap();
            ws.run_command(&format!("insert-child {headline}")).unwrap();
            let id = ws.state_dto().selected_gnx;
            assert_v4(&id);
            assert!(ids.insert(id.clone()));
            ws.run_command("clone-node").unwrap();
            let o = &ws.active_doc().unwrap().outline;
            for reopened in [
                xml::parse_leo_xml(&xml::write_leo_xml(o).unwrap()).unwrap(),
                leojs::parse_leojs(&leojs::write_leojs(o).unwrap()).unwrap(),
            ] {
                assert_eq!(reopened.gnx_at(&[0]), Some("wzy.20261224223500.1"));
                assert_eq!(reopened.gnx_at(&[0, 0]), Some(id.as_str()));
                assert_eq!(reopened.gnx_at(&[0, 1]), Some(id.as_str()));
                assert_eq!(reopened.nodes[&id].headline, headline);
            }
        }
    }

    #[test]
    fn gnx_kind_follows_live_outline_settings_and_copies_keep_internal_clones() {
        let mut ws = Workspace::new();
        ws.set_user_settings(&BTreeMap::from([
            ("gnx-kind".into(), "none".into()),
            ("leo_id".into(), "TestUser".into()),
        ]));
        ws.new_outline();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        let root = o.root_children[0].clone();
        assert!(root.starts_with("TestUser."));
        o.set_headline(&[0], "@settings".into()).unwrap();
        let setting = o.insert_child(&[0], "@string gnx-kind = UUID").unwrap();
        let original = o.gnx_at(&setting).unwrap().to_owned();
        let child = o.insert_child(&[0], "child").unwrap();
        assert_v4(o.gnx_at(&child).unwrap());
        let cloned = o.clone_node(&setting).unwrap();
        assert_eq!(o.gnx_at(&cloned), Some(original.as_str()));
        let clip = o.copy_subtree(&[0]).unwrap();
        let copy = o.paste_subtree(&[0], &clip, false).unwrap();
        assert_v4(o.gnx_at(&copy).unwrap());
        assert_v4(o.gnx_at(&[1, 0]).unwrap());
        assert_eq!(o.gnx_at(&[1, 0]), o.gnx_at(&[1, 1]));
        assert_ne!(o.gnx_at(&[1, 0]), Some(original.as_str()));
        o.delete_node(&copy).unwrap();
        o.set_headline(&setting, "@string gnx_kind = none".into()).unwrap();
        let next = o.insert_child(&[0], "later").unwrap();
        assert!(o.gnx_at(&next).unwrap().starts_with("TestUser."));
        assert_eq!(o.gnx_at(&[0]), Some(root.as_str()));
        assert_eq!(o.gnx_at(&cloned), Some(original.as_str()));
    }

    #[test]
    fn personal_gnx_kind_round_trips_and_takes_effect_on_reopen() {
        let dir = scratch("gnx_setting");
        let path = dir.join("mySettings.leo");
        let mut ws = Workspace::new();
        ws.read_personal_settings(&path);
        let mut previous: Option<String> = None;
        for kind in ["none", "uuid"] {
            ws.update_personal_settings(&serde_json::json!([
                {"name":"gnx-kind", "kind":"string", "value":kind},
                {"name":"leo_id", "kind":"string", "value":"TestUser"}
            ]).to_string()).unwrap();
            let settings = xml::parse_leo_xml(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(settings.node_at(&[0, 0]).unwrap().headline, format!("@string gnx-kind = {kind}"));
            if let Some(old) = previous.as_deref() {
                assert_eq!(settings.gnx_at(&[0, 0]), Some(old));
            }
            previous = Some(settings.gnx_at(&[0, 0]).unwrap().to_owned());
            ws = Workspace::new();
            ws.read_personal_settings(&path);
            ws.new_outline();
            let id = ws.state_dto().selected_gnx;
            if kind == "uuid" {
                assert_v4(&id);
            } else {
                assert!(id.starts_with("TestUser."));
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unchanged_auto_code_keeps_the_saved_child_gnx() {
        let dir = scratch("auto_code_gnx");
        let path = dir.join("book.leo");
        let mut ws = Workspace::new();
        let base = r#"<leo_file><vnodes><v t="root"><vh>@auto example.py</vh>
            <v t="wzy.20261224223500.1"><vh>f</vh></v></v></vnodes>
            <tnodes><t tx="root">@others
</t><t tx="wzy.20261224223500.1">def f():
    pass
</t></tnodes></leo_file>"#;
        ws.open_xml(base, "").unwrap();
        ws.save_active(Some(path.to_str().unwrap())).unwrap();
        assert!(dir.join("example.py").is_file());
        ws.revert_active().unwrap();
        let o = &ws.active_doc().unwrap().outline;
        assert_eq!(o.gnx_at(&[0, 0]), Some("wzy.20261224223500.1"));
        std::fs::write(dir.join("example.py"), "def other():\n    pass\n").unwrap();
        ws.revert_active().unwrap();
        let o = &ws.active_doc().unwrap().outline;
        assert_v4(o.gnx_at(&[0, 0]).unwrap());
        assert!(o.node_at(&[0, 0]).unwrap().body.contains("def other"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_leo_id_applies_to_the_first_node_and_never_rewrites_existing_gnxs() {
        let mut ws = Workspace::new();
        ws.set_user_settings(&BTreeMap::from([
            ("gnx-kind".into(), "none".into()),
            ("leo_id".into(), "firstUser".into()),
        ]));
        ws.new_outline();
        let outline = &mut ws.active_doc_mut().unwrap().outline;
        let root = outline.gnx_at(&[0]).unwrap().to_owned();
        assert!(root.starts_with("firstUser."), "{root}");
        let child = outline.insert_child(&[0], "child").unwrap();
        let original = outline.gnx_at(&child).unwrap().to_owned();
        assert!(original.starts_with("firstUser."));
        let cloned = outline.clone_node(&child).unwrap();
        let before = xml::write_leo_xml(outline).unwrap();

        ws.set_user_settings(&BTreeMap::from([
            ("gnx_kind".into(), "legacy".into()),
            ("leo_id".into(), "secondUser".into()),
        ]));
        assert_eq!(xml::write_leo_xml(&ws.active_doc().unwrap().outline).unwrap(), before);
        ws.open_xml(&before, "").unwrap();
        let reopened = &mut ws.active_doc_mut().unwrap().outline;
        assert_eq!(reopened.gnx_at(&[0]).unwrap(), root);
        assert_eq!(reopened.gnx_at(&child).unwrap(), original);
        assert_eq!(reopened.gnx_at(&cloned).unwrap(), original);
        let next = reopened.insert_child(&[0], "new child").unwrap();
        assert!(reopened.gnx_at(&next).unwrap().starts_with("secondUser."));
    }

    #[test]
    fn workspace_multi_tabs_and_clipboard() {
        let mut ws = Workspace::new();
        assert_eq!(ws.docs.len(), 1);
        let id2 = ws.new_outline();
        assert_eq!(ws.docs.len(), 2);
        assert_eq!(ws.active_id, Some(id2));

        // Copy & paste as clone inside doc2
        ws.run_command("insert-node Alpha").unwrap();
        ws.copy_node().unwrap();
        ws.paste_node(true).unwrap();
        let dto = ws.state_dto();
        assert!(dto.selected_is_clone);

        // Sort siblings
        ws.run_command("sort-siblings").unwrap();

        // Close doc2 -> falls back to demo.leo
        assert!(ws.close_file(id2));
        assert_eq!(ws.docs.len(), 1);
        assert_eq!(ws.active_id, Some(1));
    }

    #[test]
    fn saving_writes_structure_changes_keeps_file_trees_out_of_the_leo_file_and_never_overwrites_outside_edits() {
        let dir = std::env::temp_dir().join(format!("leo_nsh_save_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let leo_path = dir.join("proj.leo");
        let leo = leo_path.to_str().unwrap().to_string();
        let file = dir.join("a.py");

        let mut ws = Workspace::new();
        ws.new_outline();
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            o.set_headline(&[0], "@file a.py".into()).unwrap();
            o.set_body(&[0], "@language python\n@others\n".into()).unwrap();
            let one = o.insert_child(&[0], "one").unwrap();
            o.set_body(&one, "def one():\n    pass\n".into()).unwrap();
            let two = o.insert_node(&one, "two").unwrap();
            o.set_body(&two, "def two():\n    pass\n".into()).unwrap();
        }
        ws.save_active(Some(&leo)).unwrap();
        let v1 = std::fs::read_to_string(&file).unwrap();
        assert!(v1.starts_with("# @+leo-ver=5-thin\n"), "{v1}");
        assert!(v1.find("def one").unwrap() < v1.find("def two").unwrap());
        // As in Leo, the tree of an @file node lives in its file, not in the .leo file.
        let xml1 = std::fs::read_to_string(&leo_path).unwrap();
        assert!(xml1.contains("@file a.py") && !xml1.contains("def one") && !xml1.contains("<vh>one</vh>"), "{xml1}");

        // A change of structure alone (no text typed) is written on the next save.
        ws.run_command("select 0/1").ok();
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            o.move_up(&[0, 1]).unwrap();
        }
        ws.save_active(None).unwrap();
        let v2 = std::fs::read_to_string(&file).unwrap();
        assert!(v2.find("def two").unwrap() < v2.find("def one").unwrap(), "{v2}");

        // Saving again writes nothing.
        let stamp = FileStamp::of(&file);
        ws.save_active(None).unwrap();
        assert_eq!(FileStamp::of(&file), stamp);

        // The file is edited outside, and the outline too: the save must not replace the file.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let outside = v2.replace("def one():\n    pass", "def one():\n    return 'outside'");
        std::fs::write(&file, &outside).unwrap();
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            let two = o.gnx_at(&[0, 0]).unwrap().to_string();
            o.nodes.get_mut(&two).unwrap().body = "def two():\n    return 'inside'\n".into();
        }
        ws.save_active(None).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), outside);
        assert!(ws.logs.iter().any(|l| l.kind == "error" && l.text.contains("changed outside")), "{:?}", ws.logs.last());
        // Since the file and the outline differ, the .leo file keeps the outline's tree: nothing is lost.
        let xml2 = std::fs::read_to_string(&leo_path).unwrap();
        assert!(xml2.contains("return 'inside'"), "{xml2}");
        // Saying which one wins settles it.
        ws.run_command("write-at-file-nodes").unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("return 'inside'"));

        // Opening the .leo again rebuilds the tree from the file.
        let mut ws2 = Workspace::new();
        ws2.open_file(&leo).unwrap();
        let o = &ws2.active_doc().unwrap().outline;
        let kids: Vec<&str> = o.node_at(&[0]).unwrap().children.iter().map(|g| o.nodes[g].headline.as_str()).collect();
        assert_eq!(kids, ["two", "one"]);
        assert_eq!(o.node_at(&[0, 0]).unwrap().body, "def two():\n    return 'inside'\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn p0_auto_write_on_save_auto_read_on_open_and_external_change_reload() {
        let dir = std::env::temp_dir().join(format!(
            "leo_nsh_p0_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let leo_path = dir.join("proj.leo");

        let mut ws = Workspace::new();
        ws.new_outline();
        let fn_gnx = {
            let doc = ws.active_doc_mut().unwrap();
            doc.outline.set_headline(&[0], "@path src".into()).unwrap();
            let app_pos = doc.outline.insert_child(&[0], "@clean app.py").unwrap();
            doc.outline
                .set_body(
                    &app_pos,
                    "@first #!/usr/bin/env python3\n@language python\n@\nApp doc\n@c\n@others\n"
                        .into(),
                )
                .unwrap();
            let fn_pos = doc.outline.insert_child(&app_pos, "def greet").unwrap();
            doc.outline
                .set_body(&fn_pos, "def greet():\n    return 'v1'\n".into())
                .unwrap();
            let g = doc.outline.gnx_at(&fn_pos).unwrap().to_string();

            // Ignored subtree should NOT be written
            let ign_pos = doc.outline.insert_node(&[0], "@ignore").unwrap();
            let ign_file = doc.outline.insert_child(&ign_pos, "@clean skip.py").unwrap();
            doc.outline.set_body(&ign_file, "SKIP = True\n".into()).unwrap();
            g
        };

        // 1. Save .leo -> automatically writes src/app.py and skips @ignore
        ws.save_active(Some(leo_path.to_str().unwrap())).unwrap();
        let ext_file = dir.join("src/app.py");
        assert!(ext_file.exists(), "expected @path + @clean file to be written on save");
        assert!(!dir.join("src/skip.py").exists(), "@ignore file must not be written");
        let disk_v1 = std::fs::read_to_string(&ext_file).unwrap();
        assert!(disk_v1.starts_with("#!/usr/bin/env python3\n"));
        assert!(disk_v1.contains("# App doc\n"));
        assert!(disk_v1.contains("return 'v1'"));

        // Initially no external changes
        let ch0 = ws.check_external_changes();
        assert!(!ch0.leo_changed);
        assert!(ch0.external_changed.is_empty());

        // 2. Simulate external editor modifying src/app.py on disk (different length guarantees stamp change)
        let disk_v2 = disk_v1.replace("return 'v1'", "return 'v2-from-disk'");
        std::fs::write(&ext_file, &disk_v2).unwrap();

        let ch1 = ws.check_external_changes();
        assert_eq!(ch1.external_changed.len(), 1);
        assert!(Path::new(&ch1.external_changed[0].path).ends_with("src/app.py"));

        // 3. Reload external changes -> child node `def greet` updated in memory
        let reloaded = ws.reload_external_changes().unwrap();
        assert_eq!(reloaded, 1);
        let fn_body = ws
            .active_doc()
            .unwrap()
            .outline
            .nodes
            .get(&fn_gnx)
            .unwrap()
            .body
            .clone();
        assert!(fn_body.contains("return 'v2-from-disk'"));
        assert!(ws.check_external_changes().external_changed.is_empty());

        // 4. Open .leo fresh in a brand-new Workspace -> auto-reads src/app.py on open!
        let mut ws2 = Workspace::new();
        ws2.open_file(leo_path.to_str().unwrap()).unwrap();
        let fn_body_fresh = ws2
            .active_doc()
            .unwrap()
            .outline
            .nodes
            .get(&fn_gnx)
            .unwrap()
            .body
            .clone();
        assert!(fn_body_fresh.contains("return 'v2-from-disk'"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overwrite_writes_the_outline_over_files_changed_outside() {
        for kind in ["@file", "@clean"] {
            let dir = std::env::temp_dir().join(format!("leo_nsh_overwrite_{}_{}", &kind[1..], std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut ws = Workspace::new();
            ws.new_outline();
            let doc = ws.active_doc_mut().unwrap();
            doc.outline.set_headline(&[0], format!("{kind} foo.py")).unwrap();
            doc.outline.set_body(&[0], "@language python\n@others\n".into()).unwrap();
            let child = doc.outline.insert_child(&[0], "def a").unwrap();
            doc.outline.set_body(&child, "def a():\n    return 1\n".into()).unwrap();
            let leo = dir.join("t.leo");
            ws.save_active(Some(leo.to_str().unwrap())).unwrap();

            // Someone else writes the file; the outline is not touched.
            let foo = dir.join("foo.py");
            let ours = std::fs::read_to_string(&foo).unwrap();
            std::fs::write(&foo, ours.replace("return 1", "return 999  # written outside, and longer")).unwrap();
            assert_eq!(ws.check_external_changes().external_changed.len(), 1, "{kind}");

            // "Overwrite", then the save: the file is the outline's again.
            ws.overwrite_external_changes();
            ws.save_active(None).unwrap();
            assert_eq!(std::fs::read_to_string(&foo).unwrap(), ours, "{kind}");
            assert!(ws.check_external_changes().external_changed.is_empty(), "{kind}");

            // And the outline that is opened next is the one that was saved.
            let mut again = Workspace::new();
            again.open_file(leo.to_str().unwrap()).unwrap();
            let o = &again.active_doc().unwrap().outline;
            assert_eq!(o.node_at(&[0, 0]).unwrap().body, "def a():\n    return 1\n", "{kind}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_command_that_fails_or_changes_nothing_leaves_no_undo_step() {
        let mut ws = Workspace::new();
        ws.new_outline();
        assert!(!ws.active_doc().unwrap().undo.can_undo());
        ws.select("0");
        assert!(ws.run_command("move-outline-left").is_err());
        assert!(ws.run_command("move-outline-up").is_err());
        assert!(ws.run_command("demote").is_err());
        assert!(!ws.active_doc().unwrap().undo.can_undo());

        // One that works still leaves its step.
        ws.run_command("insert-node Second").unwrap();
        assert!(ws.active_doc().unwrap().undo.can_undo());
        ws.run_command("undo").unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.root_children.len(), 1);
    }

    #[test]
    fn reloading_one_file_leaves_the_others_to_be_written() {
        let dir = std::env::temp_dir().join(format!("leo_nsh_reload_others_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut ws = Workspace::new();
        ws.new_outline();
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            o.set_headline(&[0], "@file a.py".into()).unwrap();
            o.insert_node(&[0], "@file b.py").unwrap();
            let n = o.insert_node(&[1], "N").unwrap();
            o.set_body(&n, "n = 1\n".into()).unwrap();
            for (at, child, code) in [(0, "a1", "x = 1\n"), (1, "b1", "y = 1\n")] {
                o.set_body(&[at], "@language python\n@others\n".into()).unwrap();
                let c = o.insert_child(&[at], child).unwrap();
                o.set_body(&c, code.into()).unwrap();
            }
        }
        let leo = dir.join("t.leo");
        ws.save_active(Some(leo.to_str().unwrap())).unwrap();

        // N moves into b.py; nothing is saved yet. Then a.py changes outside and is read again.
        ws.select("2");
        ws.run_command("move-outline-right").unwrap();
        let a = std::fs::read_to_string(dir.join("a.py")).unwrap();
        std::fs::write(dir.join("a.py"), a.replace("x = 1", "x = 2222  # outside")).unwrap();
        assert_eq!(ws.check_external_changes().external_changed.len(), 1);
        assert_eq!(ws.reload_external_changes().unwrap(), 1);
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&[0, 0]).unwrap().body, "x = 2222  # outside\n");

        // The save writes b.py with N in it, and the outline that is opened next has N.
        ws.save_active(None).unwrap();
        assert!(std::fs::read_to_string(dir.join("b.py")).unwrap().contains("n = 1"));
        let mut again = Workspace::new();
        again.open_file(leo.to_str().unwrap()).unwrap();
        let o = &again.active_doc().unwrap().outline;
        assert_eq!(o.node_at(&[1, 1]).map(|n| n.headline.as_str()), Some("N"));
        assert_eq!(o.node_at(&[0, 0]).unwrap().body, "x = 2222  # outside\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_python_script_names_nodes_that_its_earlier_steps_moved() {
        if std::process::Command::new("python3").arg("--version").output().map(|o| !o.status.success()).unwrap_or(true) {
            return; // No Python here: nothing to run the script with.
        }
        let heads = |ws: &Workspace| -> Vec<String> {
            let o = &ws.active_doc().unwrap().outline;
            o.node_at(&[0]).unwrap().children.iter().map(|g| o.nodes[g].headline.clone()).collect()
        };
        let fresh = |script: &str| -> Workspace {
            let mut ws = Workspace::new();
            ws.new_outline();
            let o = &mut ws.active_doc_mut().unwrap().outline;
            for h in ["A", "B", "C", "D"] {
                o.insert_child(&[0], h).unwrap();
            }
            o.set_body(&[0], format!("@language python\n{script}")).unwrap();
            ws.select("0");
            ws
        };

        // The first two children go: B is still B after A went.
        let mut ws = fresh("for ch in list(p.children())[:2]:\n    ch.doDelete()\n");
        ws.run_script("").unwrap();
        assert_eq!(heads(&ws), ["C", "D"]);

        // A node goes in after A, then one after C: C is still C.
        let mut ws = fresh("kids = list(p.children())\nkids[0].insertAfter('A2')\nkids[2].insertAfter('C2')\n");
        ws.run_script("").unwrap();
        assert_eq!(heads(&ws), ["A", "A2", "B", "C", "C2", "D"]);

        // A node the script made is one it can go on from; a node that went is left alone.
        let mut ws = fresh(
            "kids = list(p.children())\nn = kids[3].insertAfter('E')\nn.insertAfter('F')\nkids[1].doDelete()\nkids[1].doDelete()\nkids[1].insertAfter('never')\n",
        );
        ws.run_script("").unwrap();
        assert_eq!(heads(&ws), ["A", "C", "D", "E", "F"]);
    }

    #[test]
    fn a_script_that_changes_nothing_leaves_undo_and_redo_as_they_were() {
        let mut ws = Workspace::new();
        ws.new_outline();
        ws.select("0");
        ws.run_command("insert-node B").unwrap();
        ws.run_command("insert-node C").unwrap();
        ws.run_command("undo").unwrap();
        let count = |ws: &Workspace| ws.active_doc().unwrap().outline.root_children.len();
        assert_eq!(count(&ws), 2);

        // A script that only moves the selection and opens a node: not a step to undo.
        ws.select("0");
        ws.active_doc_mut().unwrap().outline.set_body(&[0], "c.selectPosition(c.p.next()); c.p.expand(); g.es('moved');".into()).unwrap();
        ws.run_script("").unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.selected, vec![1]);
        assert!(ws.active_doc().unwrap().undo.can_redo(), "what could be redone still can");
        ws.run_command("redo").unwrap();
        assert_eq!(count(&ws), 3);
        // And the step below is still the insert of C, then of B.
        ws.run_command("undo").unwrap();
        ws.run_command("undo").unwrap();
        assert_eq!(count(&ws), 1);

        // A script that does change the outline is one step.
        ws.select("0");
        ws.active_doc_mut().unwrap().outline.set_body(&[0], "c.p.insertAfter('made'); c.p.insertAfter('too');".into()).unwrap();
        ws.run_script("").unwrap();
        assert_eq!(count(&ws), 3);
        ws.run_command("undo").unwrap();
        assert_eq!(count(&ws), 1);
    }

    #[test]
    fn a_python_script_that_does_not_end_is_stopped() {
        if std::process::Command::new("python3").arg("--version").output().map(|o| !o.status.success()).unwrap_or(true) {
            return; // No Python here: nothing to run the script with.
        }
        let mut ws = Workspace::new();
        ws.new_outline();
        ws.python_seconds = 0.5;
        ws.active_doc_mut().unwrap().outline.set_body(&[0], "@language python\np.h = 'never'\nwhile True:\n    pass\n".into()).unwrap();
        ws.select("0");
        let started = std::time::Instant::now();
        let err = ws.run_script("").unwrap_err();
        assert!(err.contains("stopped"), "{err}");
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
        assert_ne!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().headline, "never");
    }

    /// A new outline in a directory of its own, with an `@file` node of one child at `[0]`.
    fn outline_with_file(tag: &str, file: &str, root_body: &str, child: (&str, &str)) -> (Workspace, PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("leo_nsh_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut ws = Workspace::new();
        ws.new_outline();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], format!("@file {file}")).unwrap();
        o.set_body(&[0], root_body.into()).unwrap();
        let c = o.insert_child(&[0], child.0).unwrap();
        o.set_body(&c, child.1.into()).unwrap();
        let leo = dir.join("t.leo").to_str().unwrap().to_string();
        ws.save_active(Some(&leo)).unwrap();
        (ws, dir, leo)
    }

    #[test]
    fn a_tree_kept_in_the_leo_file_is_not_replaced_by_its_older_file() {
        let (mut ws, dir, leo) = outline_with_file("kept_tree", "c.py", "@language python\n@others\n", ("c1", "y = 1\n"));
        let on_disk = std::fs::read_to_string(dir.join("c.py")).unwrap();

        // The tree changes so that its file cannot be written (no @others reaches the child):
        // the save keeps the whole tree in the .leo file.
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            o.set_body(&[0], "@language python\n".into()).unwrap();
            o.set_body(&[0, 0], "y = 2  # newer\n".into()).unwrap();
        }
        ws.save_active(None).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("c.py")).unwrap(), on_disk);

        // Opened again, the outline has what was saved, not what the older file says, and says so.
        let mut again = Workspace::new();
        again.open_file(&leo).unwrap();
        let body = |ws: &Workspace, pos: &[usize]| ws.active_doc().unwrap().outline.node_at(pos).unwrap().body.clone();
        assert_eq!(body(&again, &[0, 0]), "y = 2  # newer\n");
        assert_eq!(body(&again, &[0]), "@language python\n");
        assert!(again.logs.iter().any(|l| l.text.contains("kept the outline's own tree of @file c.py")), "{:?}", again.logs.iter().map(|l| &l.text).collect::<Vec<_>>());
        assert!(!again.active_doc().unwrap().outline.changed);

        // Saved once more, it is still all there, and the file is still not written over.
        again.save_active(None).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("c.py")).unwrap(), on_disk);
        let mut third = Workspace::new();
        third.open_file(&leo).unwrap();
        assert_eq!(body(&third, &[0, 0]), "y = 2  # newer\n");

        // The user can still take the file: refresh-from-disk.
        third.select("0");
        third.run_command("refresh-from-disk").unwrap();
        assert_eq!(body(&third, &[0, 0]), "y = 1\n");
        assert_eq!(body(&third, &[0]), "@language python\n@others\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tree_that_its_file_holds_is_read_from_the_file_as_ever() {
        // The usual case: the .leo file holds no tree for the @file node, and the file is read.
        let (_, dir, leo) = outline_with_file("thin_tree", "d.py", "@language python\n@others\n", ("d1", "y = 1\n"));
        // A UUID can contain "d1" even when the child is absent from the XML.
        let saved = xml::parse_leo_xml(&std::fs::read_to_string(&leo).unwrap()).unwrap();
        assert!(saved.node_at(&[0]).unwrap().children.is_empty());
        let text = std::fs::read_to_string(dir.join("d.py")).unwrap();
        std::fs::write(dir.join("d.py"), text.replace("y = 1", "y = 3  # outside")).unwrap();
        let mut again = Workspace::new();
        again.open_file(&leo).unwrap();
        assert_eq!(again.active_doc().unwrap().outline.node_at(&[0, 0]).unwrap().body, "y = 3  # outside\n");
        assert!(!again.logs.iter().any(|l| l.text.contains("kept the outline's own tree")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_external_file_that_starts_with_a_byte_order_mark_is_read() {
        let (_, dir, leo) = outline_with_file("bom", "m.py", "@language python\n@others\n", ("m1", "y = 1\n"));
        let text = std::fs::read_to_string(dir.join("m.py")).unwrap();
        std::fs::write(dir.join("m.py"), format!("\u{feff}{}", text.replace("y = 1", "y = 5"))).unwrap();
        let mut again = Workspace::new();
        again.open_file(&leo).unwrap();
        let o = &again.active_doc().unwrap().outline;
        assert_eq!(o.node_at(&[0]).unwrap().body, "@language python\n@others\n");
        assert_eq!(o.node_at(&[0, 0]).unwrap().body, "y = 5\n");
        assert!(!again.logs.iter().any(|l| l.kind == "error"), "{:?}", again.logs.iter().map(|l| &l.text).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cweb_file_reads_back_as_it_was_written() {
        // The comment delimiter of cweb ends in '@', so every other '@' of a sentinel is written
        // twice: reading takes the second one away again.
        let (ws, dir, leo) = outline_with_file("cweb", "x.w", "@language cweb\n@others\n", ("@ a section @ two", "int x;\n@ text\n"));
        let file = std::fs::read_to_string(dir.join("x.w")).unwrap();
        assert!(file.contains("@q@@@@language cweb@>\n"), "{file}");
        assert!(file.contains("** @@ a section @@ two@>\n"), "{file}");
        let mut again = Workspace::new();
        again.open_file(&leo).unwrap();
        let (was, now) = (&ws.active_doc().unwrap().outline, &again.active_doc().unwrap().outline);
        for pos in [&[0usize][..], &[0, 0]] {
            assert_eq!(now.node_at(pos).unwrap().headline, was.node_at(pos).unwrap().headline);
            assert_eq!(now.node_at(pos).unwrap().body, was.node_at(pos).unwrap().body);
        }
        // And writing it again gives the same file: nothing grows with each round.
        again.run_command("write-at-file-nodes").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("x.w")).unwrap(), file);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_imported_file_is_the_file_its_node_stands_for() {
        let dir = std::env::temp_dir().join(format!("leo_nsh_import_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let code = "import os\n\ndef a():\n    return 1\n\ndef b():\n    return 2\n";
        let guide = "## Setup\n\ntext\n\n    # install\n\n#### Deep\n\nmore\n";
        std::fs::write(dir.join("src/c.py"), code).unwrap();
        std::fs::write(dir.join("src/README.md"), guide).unwrap();

        let mut ws = Workspace::new();
        ws.new_outline();
        let leo = dir.join("t.leo");
        ws.save_active(Some(leo.to_str().unwrap())).unwrap();
        for name in ["c.py", "README.md"] {
            ws.select("0");
            ws.run_command(&format!("import-file {}", dir.join("src").join(name).display())).unwrap();
        }
        let heads: Vec<String> = {
            let o = &ws.active_doc().unwrap().outline;
            o.node_at(&[0]).unwrap().children.iter().map(|g| o.nodes[g].headline.clone()).collect()
        };
        assert_eq!(heads, ["@clean src/c.py", "@auto-md src/README.md"]);

        // The save has nothing to complain about, leaves both files as they were, and makes no
        // second file beside the outline.
        let before = ws.logs.len();
        ws.save_active(None).unwrap();
        let errors: Vec<&str> = ws.logs[before..].iter().filter(|l| l.kind == "error").map(|l| l.text.as_str()).collect();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(std::fs::read_to_string(dir.join("src/c.py")).unwrap(), code);
        assert_eq!(std::fs::read_to_string(dir.join("src/README.md")).unwrap(), guide);
        assert!(!dir.join("c.py").exists() && !dir.join("README.md").exists());

        // A change in the outline goes to the file that was imported.
        let (first, _) = {
            let o = &ws.active_doc().unwrap().outline;
            let pos = vec![0, 0, 0];
            (pos.clone(), o.node_at(&pos).unwrap().body.clone())
        };
        let body = ws.active_doc().unwrap().outline.node_at(&first).unwrap().body.replace("return 1", "return 100");
        ws.active_doc_mut().unwrap().outline.set_body(&first, body).unwrap();
        ws.save_active(None).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("src/c.py")).unwrap(), code.replace("return 1", "return 100"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn leojs_writes_thin_at_file_and_reads_external_changes_on_reopen() {
        let dir = std::env::temp_dir().join(format!("leo_nsh_leojs_thin_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut ws = Workspace::new();
        ws.new_outline();
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            o.set_headline(&[0], "@file m.py".into()).unwrap();
            o.set_body(&[0], "@language python\n@others\n".into()).unwrap();
            let c = o.insert_child(&[0], "m1").unwrap();
            o.set_body(&c, "v = 1\n".into()).unwrap();
        }
        let leojs_path = dir.join("proj.leojs");
        ws.save_active(Some(leojs_path.to_str().unwrap())).unwrap();

        // Synced @file tree is omitted from .leojs (thin format, matching .leo).
        let raw_leojs = std::fs::read_to_string(&leojs_path).unwrap();
        assert!(!raw_leojs.contains("\"m1\""), "{raw_leojs}");

        // External edits to m.py are loaded cleanly when reopening .leojs.
        let disk = std::fs::read_to_string(dir.join("m.py")).unwrap();
        std::fs::write(dir.join("m.py"), disk.replace("v = 1", "v = 99  # edited outside")).unwrap();
        let mut again = Workspace::new();
        again.open_file(leojs_path.to_str().unwrap()).unwrap();
        assert_eq!(again.active_doc().unwrap().outline.node_at(&[0, 0]).unwrap().body, "v = 99  # edited outside\n");
        assert!(!again.logs.iter().any(|l| l.kind == "error"), "{:?}", again.logs.iter().map(|l| &l.text).collect::<Vec<_>>());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn python_script_changes_are_a_single_undo_step_and_noop_preserves_redo() {
        if std::process::Command::new("python3").arg("--version").output().map(|o| !o.status.success()).unwrap_or(true) {
            return;
        }
        let mut ws = Workspace::new();
        ws.new_outline();
        ws.select("0");
        ws.run_command("insert-node B").unwrap();
        ws.run_command("undo").unwrap();
        assert!(ws.active_doc().unwrap().undo.can_redo());

        // Read-only Python script keeps redo stack intact.
        ws.active_doc_mut().unwrap().outline.set_body(&[0], "@language python\ng.es(p.h)\n".into()).unwrap();
        ws.run_script("").unwrap();
        assert!(ws.active_doc().unwrap().undo.can_redo());

        // Multi-op Python script (inserts + body edits) undoes in ONE single Undo step.
        ws.active_doc_mut().unwrap().outline.set_body(
            &[0],
            "@language python\nc1 = p.insertAsLastChild('c1')\nc1.b = 'one'\nc2 = c1.insertAfter('c2')\nc2.b = 'two'\n".into(),
        ).unwrap();
        ws.run_script("").unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().children.len(), 2);
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&[0, 1]).unwrap().body, "two");

        ws.run_command("undo").unwrap();
        assert!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().children.is_empty());
    }

    #[test]
    fn compose_preview_renders_auto_markdown_hierarchy() {
        let mut ws = Workspace::new();
        ws.new_outline();
        let root_gnx = {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            o.set_headline(&[0], "@auto-md guide.md".into()).unwrap();
            let g = o.gnx_at(&[0]).unwrap().to_string();
            crate::importer::import_markdown_into(o, &g, "Intro\n\n## Setup\n\nStep 1\n\n#### Deep\n\nDetails\n");
            g
        };
        let composed = ws.compose_by_gnx(&root_gnx);
        assert!(composed.contains("## Setup"), "{composed}");
        assert!(composed.contains("#### Deep"), "{composed}");
        assert!(composed.contains("Details"), "{composed}");
    }

    #[test]
    fn saving_markdown_examples_under_the_same_name_keeps_the_copy_separate() {
        let mut token = [0; 8];
        getrandom::fill(&mut token).unwrap();
        let dir = std::env::temp_dir().join(format!("leonsh-examples-{}", u64::from_ne_bytes(token)));
        std::fs::create_dir(&dir).unwrap();
        let target = dir.join("md-ex.leo");
        let path = target.to_str().unwrap();
        let mut ws = Workspace::new();
        ws.run_command("open-md-examples").unwrap();
        let copy = ws.active_id.unwrap();
        ws.active_doc_mut().unwrap().outline.set_headline(&[0], "My notes".into()).unwrap();
        assert!(ws.save_active(None).is_err());
        ws.save_active(Some(path)).unwrap();

        ws.run_command("open-md-examples").unwrap();
        assert_ne!(ws.active_id, Some(copy));
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().headline, "Markdown 与图表示例");
        assert!(ws.close_file(copy));
        ws.open_file(path).unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().headline, "My notes");
        std::fs::remove_file(target).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn save_doc_saves_target_tab_even_after_switching_tabs_or_rejects_closed() {
        let dir = std::env::temp_dir().join(format!("leo_nsh_savedoc_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut ws = Workspace::new();
        let id_a = ws.new_outline();
        ws.active_doc_mut().unwrap().outline.set_headline(&[0], "Outline A".into()).unwrap();
        let id_b = ws.new_outline();
        ws.active_doc_mut().unwrap().outline.set_headline(&[0], "Outline B".into()).unwrap();
        assert_eq!(ws.active_id, Some(id_b));

        // While tab B is active, saving doc A by id writes Outline A (not Outline B).
        let target_a = dir.join("a.leo");
        ws.save_doc(id_a, Some(target_a.to_str().unwrap())).unwrap();
        let saved = std::fs::read_to_string(&target_a).unwrap();
        assert!(saved.contains("Outline A"), "{saved}");
        assert!(!saved.contains("Outline B"), "{saved}");
        assert_eq!(ws.active_id, Some(id_b));

        // Closing doc A makes subsequent save_doc fail cleanly instead of saving doc B.
        ws.close_file(id_a);
        assert!(ws.save_doc(id_a, Some(target_a.to_str().unwrap())).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    const PERSONAL_EDITS: &str = r#"[
        {"kind":"string","name":"theme","value":"nord"},
        {"kind":"int","name":"editor_font_size","value":"16"},
        {"kind":"bool","name":"body_pane_wraps","value":"True"},
        {"kind":"data","name":"shortcuts","value":"{\"run\":[\"mod+r\"]}"},
        {"kind":"data","name":"themeOverrides","value":"{\"light\":{\"background\":\"blue\"}}"},
        {"kind":"data","name":"customThemes","value":"[{\"id\":\"custom-one\"}]"}
    ]"#;

    #[test]
    fn personal_settings_create_and_round_trip_both_formats() {
        for ext in ["leo", "leojs"] {
            let path = scratch("personal_create").join(format!("leo-nsh/mySettings.{ext}"));
            let mut ws = Workspace::new();
            ws.read_personal_settings(&path);
            let initial = std::fs::read_to_string(&path).unwrap();
            let (empty, _, as_json) = parse_outline(&initial, &path.to_string_lossy()).unwrap();
            assert_eq!(as_json, ext == "leojs");
            assert_eq!(empty.nodes.len(), 1);
            assert_eq!(empty.node_at(&[0]).unwrap().headline, "@settings");
            ws.update_personal_settings(PERSONAL_EDITS).unwrap();
            ws.update_personal_settings(PERSONAL_EDITS).unwrap();
            let mut reopened = Workspace::new();
            reopened.read_personal_settings(&path);
            let data: serde_json::Value = serde_json::from_str(&reopened.personal_settings_json()).unwrap();
            assert_eq!(data["values"]["theme"], "nord");
            assert_eq!(data["values"]["editorfontsize"], "16");
            assert_eq!(data["values"]["bodypanewraps"], "True");
            assert_eq!(data["shortcuts"]["run"][0], "mod+r");
            assert_eq!(data["themeOverrides"]["light"]["background"], "blue");
            assert_eq!(data["customThemes"][0]["id"], "custom-one");
            let (o, _, _) = parse_outline(&std::fs::read_to_string(&path).unwrap(), &path.to_string_lossy()).unwrap();
            assert_eq!(o.nodes.len(), 7);
            assert_eq!(o.node_at(&[0]).unwrap().headline, "@settings");
        }
    }

    #[test]
    fn personal_settings_merge_open_tab_without_saving_unrelated_edits() {
        let path = scratch("personal_merge").join("mySettings.leo");
        let name = path.to_string_lossy();
        std::fs::write(&path, r#"<leo_file><vnodes><v t="root"><vh>@settings</vh>
            <v t="first"><vh>@string theme = first</vh></v>
            <v t="group"><vh>Appearance</vh><v t="active"><vh>@string Theme = old</vh></v></v>
            <v t="ignore"><vh>@ignore</vh><v t="last"><vh>@string theme = ignored</vh></v></v>
            <v t="script"><vh>@command report</vh></v></v></vnodes>
            <tnodes><t tx="script">original</t><t tx="active">notes</t></tnodes></leo_file>"#).unwrap();
        let mut ws = Workspace::new();
        ws.read_personal_settings(&path);
        ws.open_file(&name).unwrap();
        ws.active_doc_mut().unwrap().outline.set_body(&[0, 3], "unsaved".into()).unwrap();
        ws.update_personal_settings(PERSONAL_EDITS).unwrap();
        let disk = xml::parse_leo_xml(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(disk.nodes["first"].headline, "@string theme = first");
        assert_eq!(disk.nodes["active"].headline, "@string Theme = nord");
        assert_eq!(disk.nodes["active"].body, "notes");
        assert_eq!(disk.nodes["last"].headline, "@string theme = ignored");
        assert_eq!(disk.nodes["script"].body, "original");
        let tab = &ws.active_doc().unwrap().outline;
        assert!(tab.changed);
        assert_eq!(tab.nodes["script"].body, "unsaved");
        assert_eq!(tab.nodes["root"].children, disk.nodes["root"].children);
        assert_eq!(tab.nodes["active"].headline, disk.nodes["active"].headline);
        ws.active_doc_mut().unwrap().outline.set_headline(&[0, 1, 0], "@string theme = manual".into()).unwrap();
        assert!(ws.update_personal_settings(PERSONAL_EDITS).is_err());
        assert_eq!(ws.personal.values["theme"], "nord");
        ws.save_active(None).unwrap();
        assert_eq!(ws.personal.values["theme"], "manual");
        ws.update_personal_settings(PERSONAL_EDITS).unwrap();
        assert!(!ws.active_doc().unwrap().outline.changed);
        std::fs::write(&path, "external change").unwrap();
        assert!(ws.update_personal_settings(PERSONAL_EDITS).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "external change");
    }

    #[test]
    fn personal_settings_preserve_original_xml_and_add_a_missing_settings_tree() {
        let path = scratch("personal_xml").join("mySettings.leo");
        let original = "\u{feff}<leo_file>\r\n<!-- metadata -->\r\n<globals custom='value'/><vnodes>\
            <v t='notes'><vh>Notes</vh></v></vnodes><tnodes/></leo_file>";
        std::fs::write(&path, original).unwrap();
        let mut ws = Workspace::new();
        ws.read_personal_settings(&path);
        ws.open_file(&path.to_string_lossy()).unwrap();
        ws.update_personal_settings(PERSONAL_EDITS).unwrap();
        assert!(ws.state_dto().outline_settings.is_empty());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(original.split("</vnodes>").next().unwrap()));
        assert_eq!(text.matches("<tnodes").count(), 1);
        let tab = &ws.active_doc().unwrap().outline;
        assert_eq!(tab.node_at(&[1]).unwrap().headline, "@settings");
        ws.update_personal_settings(r#"[{"kind":"string","name":"theme","value":"a & b < c"}]"#).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text.replace("theme = nord", "theme = a &amp; b &lt; c"));
    }

    #[test]
    fn personal_settings_never_overwrite_a_broken_file() {
        let path = scratch("personal_broken").join("mySettings.leo");
        for text in ["not a leo file", "<leo_file><vnodes>", "{", r#"<leo_file><vnodes>
            <v t="r"><vh>@settings</vh><v t="d"><vh>@data leonsh-shortcuts</vh></v></v>
            </vnodes><tnodes><t tx="d">{oops</t></tnodes></leo_file>"#] {
            std::fs::write(&path, text).unwrap();
            let mut ws = Workspace::new();
            ws.read_personal_settings(&path);
            assert!(ws.update_personal_settings(PERSONAL_EDITS).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }

    #[test]
    fn settings_an_earlier_build_left_in_leo_editors_file_are_read_without_touching_it() {
        let home = scratch("personal_legacy");
        assert_eq!(legacy_personal_settings(&home, "host", None), None);
        let dir = home.join(".leo");
        std::fs::create_dir_all(&dir).unwrap();
        let mut old = Outline::new_empty();
        with_save_hooks(&mut old, "throw Error('not taken')", "g.es('not taken')");
        old.insert_child(&[0], "@string theme = dracula").unwrap();
        old.insert_child(&[0], "@color accent_color = #d97706").unwrap();
        old.insert_child(&[0], "@int tab-width = -2").unwrap();
        let command = old.insert_child(&[0], "@command old_only").unwrap();
        old.set_body(&command, "g.es('old')".into()).unwrap();
        let data = old.insert_child(&[0], "@data leonsh-shortcuts").unwrap();
        old.set_body(&data, r#"{"save":["mod+s","mod+e"]}"#.into()).unwrap();
        let file = dir.join("myLeoSettings.leo");
        let xml = xml::write_leo_xml(&old).unwrap();
        std::fs::write(&file, &xml).unwrap();

        let found: serde_json::Value =
            serde_json::from_str(&legacy_personal_settings(&home, "host", Some(&home.join("leo-nsh/mySettings.leo"))).unwrap()).unwrap();
        assert_eq!(found["path"], file.to_string_lossy().as_ref());
        assert_eq!(found["values"], serde_json::json!({"theme": "dracula", "accentcolor": "#d97706", "tabwidth": "-2"}));
        assert_eq!(found["shortcuts"], serde_json::json!({"save": ["mod+s", "mod+e"]}));
        assert_eq!(found["scripts"], 3);
        // Only values: the file's scripts are not part of the answer, and the file is as it was.
        assert!(!found.to_string().contains("old_only") && !found.to_string().contains("not taken"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), xml);
        assert!(!home.join("leo-nsh").exists());

        // The file that is the personal file now is not an earlier one, and one that does not
        // read as an outline gives nothing. A file in the home folder came first for those builds.
        assert_eq!(legacy_personal_settings(&home, "host", Some(&file)), None);
        std::fs::write(home.join("myLeoSettings.leo"), "<leo_file><vnodes><v t=\"a\"><vh>@settings</vh><v t=\"b\"><vh>@string theme = nord</vh></v></v></vnodes><tnodes/></leo_file>").unwrap();
        let first: serde_json::Value = serde_json::from_str(&legacy_personal_settings(&home, "host", None).unwrap()).unwrap();
        assert_eq!(first["values"], serde_json::json!({"theme": "nord"}));
        std::fs::write(home.join("myLeoSettings.leo"), "{ not an outline").unwrap();
        assert_eq!(legacy_personal_settings(&home, "host", None), None);
    }

    #[test]
    fn earlier_settings_are_offered_only_while_the_personal_file_is_empty() {
        let home = scratch("personal_legacy_once");
        std::fs::create_dir_all(home.join(".leo")).unwrap();
        let mut old = Outline::new_empty();
        old.set_headline(&[0], "@settings".into()).unwrap();
        old.insert_child(&[0], "@string theme = dracula").unwrap();
        let file = home.join(".leo/myLeoSettings.leo");
        let xml = xml::write_leo_xml(&old).unwrap();
        std::fs::write(&file, &xml).unwrap();
        let path = personal_settings_path(Some(home.clone()), None).unwrap();

        // Not before the personal file is read, and not when it does not read.
        let mut ws = Workspace::new();
        assert_eq!(ws.legacy_personal_settings_in(&home, ""), None);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "not an outline").unwrap();
        ws.read_personal_settings(&path);
        assert_eq!(ws.legacy_personal_settings_in(&home, ""), None);
        std::fs::remove_file(&path).unwrap();

        // The first start makes the file, empty: the earlier settings are offered, and the app
        // writes them as it writes any change.
        ws.read_personal_settings(&path);
        let found: serde_json::Value = serde_json::from_str(&ws.legacy_personal_settings_in(&home, "").unwrap()).unwrap();
        assert_eq!(found["values"], serde_json::json!({"theme": "dracula"}));
        ws.update_personal_settings(r#"[{"name":"theme","kind":"string","value":"dracula"}]"#).unwrap();
        assert_eq!(ws.legacy_personal_settings_in(&home, ""), None);

        // The next start reads them from the personal file and looks no further.
        let mut next = Workspace::new();
        next.read_personal_settings(&path);
        assert_eq!(next.personal.values.get("theme").map(String::as_str), Some("dracula"));
        assert_eq!(next.legacy_personal_settings_in(&home, ""), None);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), xml);
    }

    #[test]
    fn personal_settings_use_a_separate_home_even_with_leo_editor_installed() {
        let home = scratch("personal_isolation");
        let dir = home.join(".leo");
        std::fs::create_dir_all(&dir).unwrap();
        let mut old = Outline::new_empty();
        with_save_hooks(&mut old, "throw Error('wrong settings')", "");
        old.insert_child(&[0], "@int tab_width = 7").unwrap();
        old.insert_child(&[0], "@command old_only").unwrap();
        let xml = xml::write_leo_xml(&old).unwrap();
        let files = [
            home.join("myLeoSettings.leo"),
            dir.join("myLeoSettings.leo"),
            dir.join("hostmyLeoSettings.leo"),
        ];
        for file in &files {
            std::fs::write(file, &xml).unwrap();
        }
        let path = personal_settings_path(Some(home.clone()), None).unwrap();
        assert_eq!(path, home.join("leo-nsh/mySettings.leo"));
        let mut ws = Workspace::new();
        ws.read_personal_settings(&path);
        assert!(ws.personal.values.is_empty());
        assert!(ws.personal.hooks.is_empty());
        assert!(!ws.personal.commands.contains_key("old_only"));
        assert_eq!(ws.state_dto().custom_commands.iter().find(|c| c.name == "to_md").unwrap().source, "builtin");
        let initial = std::fs::read_to_string(&path).unwrap();
        assert!(!initial.contains("old_only"));
        ws.update_personal_settings(PERSONAL_EDITS).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        let mut restarted = Workspace::new();
        restarted.read_personal_settings(&path);
        assert_eq!(restarted.personal.values["theme"], "nord");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
        for file in files {
            assert_eq!(std::fs::read_to_string(file).unwrap(), xml);
        }
        assert!(personal_settings_path(Some(home.clone()), Some("".into())).is_none());
        assert!(personal_settings_path(None, None).is_none());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn personal_settings_explicit_path_and_overrides() {
        let home = scratch("personal_settings");
        let mut outline = Outline::new_empty();
        outline.set_headline(&[0], "@settings".into()).unwrap();
        outline.insert_child(&[0], "@int tab-width = 6").unwrap();
        outline.insert_child(&[0], "@string leo_id = TestUser").unwrap();
        outline.insert_child(&[0], "@string gnx-kind = none").unwrap();
        outline.insert_child(&[0], "@string my-key = personal").unwrap();
        let js = home.join("alternative.leojs");
        std::fs::write(&js, leojs::write_leojs(&outline).unwrap()).unwrap();
        let path = personal_settings_path(Some(home.clone()), Some(js.clone().into_os_string())).unwrap();
        assert_eq!(path, js);
        let mut ws = Workspace::new();
        ws.read_personal_settings(&path);
        assert_eq!(ws.setting("tab_width").as_deref(), Some("6"));
        assert_eq!(ws.docs.len(), 1);
        assert!(ws.recent_files.is_empty());
        ws.set_user_settings(&BTreeMap::from([("tab_width".into(), "2".into())]));
        ws.new_outline();
        assert_eq!(ws.setting("my_key").as_deref(), Some("personal"));
        assert_eq!(ws.setting("TabWidth").as_deref(), Some("2"));
        let o = &mut ws.active_doc_mut().unwrap().outline;
        assert!(o.root_children[0].starts_with("TestUser."));
        o.set_headline(&[0], "@settings".into()).unwrap();
        o.insert_child(&[0], "@int tab_width = 8").unwrap();
        assert_eq!(ws.setting("tab-width").as_deref(), Some("8"));
        std::fs::remove_dir_all(home).unwrap();
    }

    fn with_save_hooks(o: &mut Outline, before: &str, after: &str) {
        o.set_headline(&[0], "@settings".into()).unwrap();
        let group = o.insert_child(&[0], "Hooks").unwrap();
        for (h, b) in [("@on-save1 prepare", before), ("@on-save2", after)] {
            let pos = o.insert_child(&group, h).unwrap();
            o.set_body(&pos, b.into()).unwrap();
        }
        let ignored = o.insert_child(&[0], "@ignore disabled").unwrap();
        let skip = o.insert_child(&ignored, "@save1").unwrap();
        o.set_body(&skip, "throw Error('ignored')".into()).unwrap();
        o.selected = vec![0];
    }

    #[test]
    fn save_hook_notes_name_the_declaring_node_and_the_owner_of_a_command_without_changing_the_snapshot() {
        let dir = scratch("save_hook_notes");
        let path = dir.join("book.leo").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        assert!(ws.pending_save_hook_notes(id, &path).is_empty());
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "abook".into()).unwrap();
        o.set_body(&[0], "@on-save1 g.es(p.h)\n@on-save2 @command to_md(\"./abook.md\")\n@on-save2 @command mine(1)\n".into()).unwrap();
        let settings = o.insert_node(&[0], "@settings").unwrap();
        let mine = o.insert_child(&settings, "@command mine").unwrap();
        o.set_body(&mine, "g.es('mine')".into()).unwrap();
        let tidy = o.insert_child(&settings, "@on-save1 tidy").unwrap();
        o.set_body(&tidy, "@language python\ng.es('tidy')".into()).unwrap();

        let token = ws.pending_save_hooks(id, &path);
        // What the prompt adds is not part of what is trusted.
        assert!(!token.contains("\"place\":") && !token.contains("\"source\":"));
        let notes: serde_json::Value = serde_json::from_str(&ws.pending_save_hook_notes(id, &path)).unwrap();
        let hooks: serde_json::Value = serde_json::from_str(&token).unwrap();
        assert_eq!(notes.as_array().unwrap().len(), hooks[1].as_array().unwrap().len());
        assert_eq!(notes, serde_json::json!([
            {"place": "@on-save1 tidy", "settings": true, "source": ""},
            {"place": "abook", "settings": false, "source": ""},
            {"place": "abook", "settings": false, "source": "builtin"},
            {"place": "abook", "settings": false, "source": "document"},
        ]));
        // Once the answer is given there is nothing left to ask about.
        assert!(ws.decide_save_hooks(id, &path, token, true));
        assert!(ws.pending_save_hook_notes(id, &path).is_empty());
    }

    #[test]
    fn save_hooks_follow_the_target_tab_and_wrap_the_actual_write() {
        let dir = scratch("save_hook_order");
        let settings = dir.join("mySettings.leo");
        let mut personal = Outline::new_empty();
        with_save_hooks(&mut personal,
            "p.b = 'global'; g.es('event:global-' + hook.tag);",
            "g.es('event:global-' + hook.tag + '-' + hook.ok);");
        std::fs::write(&settings, xml::write_leo_xml(&personal).unwrap()).unwrap();
        let mut ws = Workspace::new();
        ws.read_personal_settings(&settings);
        let id = ws.new_outline();
        with_save_hooks(&mut ws.active_doc_mut().unwrap().outline,
            "@language typescript\nconst value: string = '-local'; p.b += value; g.es('event:local-' + hook.tag);",
            "p.b += '-after'; g.es('event:local-' + hook.tag + '-' + (hook.fileName === c.fileName()));");
        let path = dir.join("test.leo").to_string_lossy().into_owned();
        let token = ws.pending_save_hooks(id, &path);
        assert!(ws.decide_save_hooks(id, &path, token, true));
        let other = ws.new_outline();
        ws.save_doc(id, Some(&path)).unwrap();
        assert_eq!(ws.active_id, Some(other));
        let events: Vec<_> = ws.logs.iter().map(|l| l.text.as_str()).filter(|s| s.starts_with("event:")).collect();
        assert_eq!(events, ["event:global-save1", "event:local-save1", "event:local-save2-true", "event:global-save2-true"]);
        let written = xml::parse_leo_xml(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written.node_at(&[0]).unwrap().body, "global-local");
        let doc = ws.docs.iter().find(|doc| doc.id == id).unwrap();
        assert_eq!(doc.outline.node_at(&[0]).unwrap().body, "global-local-after");
        assert!(doc.outline.changed);
        assert!(ws.pending_save_hooks(id, &path).is_empty());
        assert!(ws.pending_save_hooks(id, settings.to_str().unwrap()).is_empty());
        ws.save_doc(id, Some(settings.to_str().unwrap())).unwrap();
        assert_eq!(ws.logs.iter().filter(|l| l.text.starts_with("event:")).count(), 4);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn auto_save_ignores_clean_tabs_and_keeps_conflicts_for_review() {
        let dir = scratch("autosave_conflicts");
        let file = dir.join("notes.leo");
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        ws.set_body_at("0", "one".into());
        assert!(ws.auto_save_doc(id).is_err());
        ws.save_active(Some(file.to_str().unwrap())).unwrap();
        let logs = ws.logs.len();
        ws.auto_save_doc(id).unwrap();
        assert_eq!(ws.logs.len(), logs);
        ws.set_body_at("0", "unsaved".into());
        std::fs::write(&file, "changed elsewhere").unwrap();
        assert!(ws.external_changes(true).leo_changed);
        ws.acknowledge_external_changes();
        assert!(!ws.external_changes(true).leo_changed);
        assert!(ws.check_external_changes().leo_changed);
        assert!(ws.auto_save_doc(id).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "changed elsewhere");
        std::fs::remove_file(&file).unwrap();
        assert!(ws.auto_save_doc(id).is_err());
        assert!(!file.exists());
        assert!(ws.active_doc().unwrap().outline.changed);
        assert_eq!(ws.get_body_at("0"), "unsaved");
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn auto_save_respects_hook_consent_and_preserves_the_active_tab() {
        let dir = scratch("autosave_hooks");
        let path = dir.join("test.leo").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        ws.save_active(Some(&path)).unwrap();
        with_save_hooks(&mut ws.active_doc_mut().unwrap().outline, "p.b = 'before'", "p.b = 'after'");
        let other = ws.new_outline();
        let original = std::fs::read(&path).unwrap();
        assert!(ws.auto_save_doc(id).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(ws.decide_save_hooks(id, &path, ws.pending_save_hooks(id, &path), true));
        // The write succeeded, but save2 left an edit that must not be discarded on close.
        assert!(ws.auto_save_doc(id).unwrap_err().contains("further changes"));
        assert_eq!(ws.active_id, Some(other));
        let saved = xml::parse_leo_xml(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.node_at(&[0]).unwrap().body, "before");
        ws.switch_file(id);
        assert_eq!(ws.get_body_at("0"), "after");
        assert!(ws.active_doc().unwrap().outline.changed);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn auto_save_checks_external_files_even_on_a_background_tab() {
        let (mut ws, dir, leo) = outline_with_file("autosave_atfile", "a.py", "@others\n", ("code", "a = 1\n"));
        let id = ws.active_id.unwrap();
        ws.set_body_at("0/0", "a = 2\n".into());
        ws.auto_save_doc(id).unwrap();
        let external = dir.join("a.py");
        assert!(std::fs::read_to_string(&external).unwrap().contains("a = 2"));
        let saved = std::fs::read(&leo).unwrap();
        ws.set_body_at("0/0", "a = 3\n".into());
        let other = ws.new_outline();
        std::fs::write(&external, "outside change").unwrap();
        assert!(ws.auto_save_doc(id).is_err());
        assert_eq!(ws.active_id, Some(other));
        assert_eq!(std::fs::read(&leo).unwrap(), saved);
        assert_eq!(std::fs::read_to_string(external).unwrap(), "outside change");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_hooks_naming_unknown_commands_are_skipped_and_reported_once() {
        let dir = scratch("missing_command");
        let path = dir.join("book.leo").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "book".into()).unwrap();
        o.set_body(&[0], "@on-save1 @command elsewhere(1)\n@on-save2 @command elsewhere(2)\nText".into()).unwrap();
        // Nothing would run: there is no consent to ask for, and the write is not stopped.
        assert!(ws.pending_save_hooks(id, &path).is_empty());
        ws.save_active(Some(&path)).unwrap();
        let skipped = |ws: &Workspace| ws.logs.iter().filter(|l| l.text.starts_with("Skipped save hook, unknown command")).count();
        assert_eq!(skipped(&ws), 2);
        assert!(ws.logs.iter().any(|l| l.text == "Skipped save hook, unknown command: elsewhere(1) (save1, in \"book\")"));
        ws.set_body_at("0", "@on-save1 @command elsewhere(1)\n@on-save2 @command elsewhere(2)\nMore".into());
        ws.auto_save_doc(id).unwrap();
        assert_eq!(skipped(&ws), 2);
        assert!(std::fs::read_to_string(&path).unwrap().contains("More"));
        // A hook that does run still needs consent, with the unknown one beside it.
        ws.set_body_at("0", "@on-save1 @command elsewhere(1)\n@on-save1 g.es('ran')\n".into());
        assert!(ws.auto_save_doc(id).is_err());
        let token = ws.pending_save_hooks(id, &path);
        assert!(ws.decide_save_hooks(id, &path, token, true));
        ws.auto_save_doc(id).unwrap();
        assert!(ws.logs.iter().any(|l| l.text == "ran"));
        // Once the command exists it is a script like any other, and is asked about.
        let o = &mut ws.active_doc_mut().unwrap().outline;
        let command = o.insert_child(&[0], "@command elsewhere").unwrap();
        o.set_body(&command, "g.es('found')".into()).unwrap();
        assert!(!ws.pending_save_hooks(id, &path).is_empty());
        assert!(ws.auto_save_doc(id).is_err());
        assert!(!ws.logs.iter().any(|l| l.text == "found"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_hook_trust_requires_the_same_scripts_destination_and_open_tab() {
        let dir = scratch("save_hook_trust");
        let path = dir.join("test.leojs").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        with_save_hooks(&mut ws.active_doc_mut().unwrap().outline, "p.b = 'old'", "");
        let old = ws.pending_save_hooks(id, &path);
        ws.save_active(Some(&path)).unwrap();
        assert!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().body.is_empty());
        ws.active_doc_mut().unwrap().outline.set_body(&[0,0,0], "p.b = 'new'".into()).unwrap();
        assert!(!ws.decide_save_hooks(id, &path, old, true));
        let current = ws.pending_save_hooks(id, &path);
        assert!(ws.decide_save_hooks(id, &path, current, true));
        assert!(!ws.pending_save_hooks(id, "other.leo").is_empty());
        ws.run_command("save").unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().body, "new");
        ws.active_doc_mut().unwrap().outline.set_body(&[0,0,0], "p.b = 'modified'".into()).unwrap();
        assert!(!ws.pending_save_hooks(id, &path).is_empty());
        ws.save_active(None).unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().body, "new");
        ws.close_file(id);
        let reopened = ws.open_file(&path).unwrap();
        assert!(!ws.pending_save_hooks(reopened, &path).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_hook_errors_recursion_and_failed_writes_still_report_save2() {
        let dir = scratch("save_hook_errors");
        let path = dir.join("out.leo").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        with_save_hooks(&mut ws.active_doc_mut().unwrap().outline, "c.save()",
            "if (!hook.ok && hook.error) g.es('failed as expected');");
        assert!(ws.decide_save_hooks(id, &path, ws.pending_save_hooks(id, &path), true));
        let err = ws.save_active(Some(&path)).unwrap_err();
        assert!(err.contains("Recursive save"), "{err}");
        assert!(!Path::new(&path).exists());
        let bad = dir.to_str().unwrap();
        ws.active_doc_mut().unwrap().outline.set_body(&[0,0,0], "".into()).unwrap();
        assert!(ws.decide_save_hooks(id, bad, ws.pending_save_hooks(id, bad), true));
        assert!(ws.save_active(Some(bad)).is_err());
        assert_eq!(ws.logs.iter().filter(|l| l.text == "failed as expected").count(), 2);
        ws.active_doc_mut().unwrap().outline.set_body(&[0,0,1], "throw Error('post')".into()).unwrap();
        assert!(ws.decide_save_hooks(id, &path, ws.pending_save_hooks(id, &path), true));
        ws.save_active(Some(&path)).unwrap();
        assert!(ws.logs.iter().any(|l| l.kind == "error" && l.text.contains("post")));
        assert!(Path::new(&path).is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn python_save_hook_receives_the_save_as_destination() {
        if !has_python() { return; }
        let dir = scratch("python_save_hook");
        let path = dir.join("python.leo").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        with_save_hooks(&mut ws.active_doc_mut().unwrap().outline,
            "@language python\np.b = hook['tag'] + ' ' + hook['fileName']", "");
        assert!(ws.decide_save_hooks(id, &path, ws.pending_save_hooks(id, &path), true));
        ws.save_active(Some(&path)).unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().body, format!("save1 {path}"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn body_save_hooks_bind_p_once_per_gnx_and_restore_the_selected_clone() {
        let dir = scratch("body_hook");
        let path = dir.join("abook.leo").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "abook".into()).unwrap();
        o.set_body(&[0], concat!(
            "@language md\n@on-save1 dosth\n",
            "@on-save2 if (hook.ok) g.es('after:' + c.p.h + ':' + p.numberOfChildren())\n",
            "Ordinary Markdown\n",
        ).into()).unwrap();
        o.insert_child(&[0], "c1").unwrap();
        o.insert_child(&[0], "c2").unwrap();
        o.clone_node(&[0]).unwrap();
        let cmd = o.insert_node(&[1], "@command dosth @key=Ctrl-D").unwrap();
        o.set_body(&cmd, "@language javascript\n@others\n".into()).unwrap();
        let part = o.insert_child(&cmd, "implementation").unwrap();
        o.set_body(&part, "g.es('before:' + p.h); p.firstChild().b = 'written';".into()).unwrap();
        o.selected = vec![1, 1];
        let token = ws.pending_save_hooks(id, &path);
        assert!(ws.decide_save_hooks(id, &path, token, true));
        ws.save_active(Some(&path)).unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.selected, [1, 1]);
        let events: Vec<_> = ws.logs.iter().map(|line| line.text.as_str())
            .filter(|line| line.starts_with("before:") || line.starts_with("after:")).collect();
        assert_eq!(events, ["before:abook", "after:abook:2"]);
        let written = xml::parse_leo_xml(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written.node_at(&[0, 0]).unwrap().body, "written");
        assert!(ws.pending_save_hooks(id, &path).is_empty());
        ws.active_doc_mut().unwrap().outline.set_body(&part, "g.es('changed')".into()).unwrap();
        assert!(!ws.pending_save_hooks(id, &path).is_empty());
        ws.save_active(None).unwrap();
        assert!(!ws.logs.iter().any(|line| line.text == "changed"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn body_save_hooks_skip_examples_and_ignored_trees_and_restore_focus_on_error() {
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        let examples = concat!(
            "@language md\n````js\n```\n@on-save1 example\n````\n",
            "~~~\n@on-save2 example\n~~~\n@verbatim\n@on-save1 example\n",
            "@on-save12 nope\n@on-save2\n@@on-save1 example\n  @on-save1 example\n",
        );
        o.set_body(&[0], examples.into()).unwrap();
        let ignored = o.insert_child(&[0], "@ignore disabled").unwrap();
        let child = o.insert_child(&ignored, "ignored").unwrap();
        o.set_body(&child, "@on-save2 ignoreMe".into()).unwrap();
        let dir = scratch("body_hook_error");
        let dest = dir.join("ignored.leo");
        let path = dest.to_str().unwrap();
        assert!(ws.pending_save_hooks(id, path).is_empty());
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_body(&[0], "@on-save1 throw Error('cancel')".into()).unwrap();
        assert!(ws.decide_save_hooks(id, path, ws.pending_save_hooks(id, path), true));
        assert!(ws.save_active(Some(path)).unwrap_err().contains("cancel"));
        assert_eq!(ws.active_doc().unwrap().outline.selected, child);
        assert!(!dest.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn body_save_hooks_stay_in_the_outline_on_markdown_round_trip() {
        let dir = scratch("markdown_save_hook");
        let path = dir.join("book.leo").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "@auto-md book.md".into()).unwrap();
        o.set_body(&[0], "@language md\n@on-save1 g.es('root')\nIntro\n".into()).unwrap();
        let child = o.insert_child(&[0], "chapter").unwrap();
        let body = "@on-save2 g.es('chapter')\nText\n```\n@on-save1 example\n```\n";
        o.set_body(&child, body.into()).unwrap();
        ws.save_active(Some(&path)).unwrap();
        assert!(!ws.logs.iter().any(|l| l.text == "chapter" || l.text == "root"));
        assert_eq!(std::fs::read_to_string(dir.join("book.md")).unwrap(),
            "Intro\n# chapter\nText\n```\n@on-save1 example\n```\n");
        ws.close_file(id);
        let reopened = ws.open_file(&path).unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&child).unwrap().body, body);
        assert!(ws.decide_save_hooks(reopened, &path, ws.pending_save_hooks(reopened, &path), true));
        ws.save_active(None).unwrap();
        assert!(ws.logs.iter().any(|l| l.text == "root"));
        assert!(ws.logs.iter().any(|l| l.text == "chapter"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn to_md_exports_just_the_declaring_tree_and_never_reads_it_back() {
        let dir = scratch("to_md");
        let path = dir.join("book.leo").to_string_lossy().into_owned();
        let md = dir.join("abook.md");
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "abook".into()).unwrap();
        let body = "@language md\n@on-save1  @command to_md(\"./abook.md\")\nIntro\n\n";
        o.set_body(&[0], body.into()).unwrap();
        let c1 = o.insert_child(&[0], "c1").unwrap();
        o.set_body(&c1, "@language md\nFirst\n".into()).unwrap();
        let section = o.insert_child(&c1, "Detail").unwrap();
        o.set_body(&section, "@tabwidth 4\nNested\n".into()).unwrap();
        let c2 = o.insert_child(&[0], "c2").unwrap();
        o.set_body(&c2, "Second\n".into()).unwrap();
        o.set_expanded(&[0], false);
        let other = o.insert_node(&[0], "not exported").unwrap();
        let token = ws.pending_save_hooks(id, &path);
        assert!(token.contains("abook.md"));
        ws.save_active(Some(&path)).unwrap();
        assert!(!md.exists());
        assert!(ws.decide_save_hooks(id, &path, token, true));
        ws.save_active(None).unwrap();
        assert_eq!(std::fs::read_to_string(&md).unwrap(),
            "---\ntitle: \"abook\"\n---\n\nIntro\n\n# c1\nFirst\n## Detail\nNested\n# c2\nSecond\n");
        assert_eq!(ws.active_doc().unwrap().outline.selected, other);
        ws.active_doc_mut().unwrap().outline.set_body(&c2, "Revised".into()).unwrap();
        assert!(ws.pending_save_hooks(id, &path).is_empty());
        ws.save_active(None).unwrap();
        assert!(std::fs::read_to_string(&md).unwrap().ends_with("# c2\nRevised\n"));
        ws.close_file(id);
        std::fs::write(&md, "outside").unwrap();
        ws.open_file(&path).unwrap();
        let o = &ws.active_doc().unwrap().outline;
        assert_eq!(o.node_at(&[0]).unwrap().body, body);
        assert_eq!(o.node_at(&c2).unwrap().body, "Revised");
        assert!(atfile::external_file_targets(o).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn to_md_uses_save_as_and_requires_approval_for_a_changed_path() {
        let dir = scratch("to_md_path");
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        let old = dir.join("old.leo");
        ws.save_active(old.to_str()).unwrap();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "@path docs".into()).unwrap();
        let book = o.insert_child(&[0], "abook").unwrap();
        o.set_body(&book, "@on-save1 @command to_md('sub/my book.md')\nText".into()).unwrap();
        let new = dir.join("new/book.leojs").to_string_lossy().into_owned();
        let token = ws.pending_save_hooks(id, &new);
        assert!(ws.decide_save_hooks(id, &new, token, true));
        ws.save_active(Some(&new)).unwrap();
        assert!(!dir.join("docs").exists());
        assert_eq!(std::fs::read_to_string(dir.join("new/docs/sub/my book.md")).unwrap(),
            "---\ntitle: \"abook\"\n---\n\nText\n");
        ws.active_doc_mut().unwrap().outline.set_headline(&[0], "@path redirected".into()).unwrap();
        assert!(!ws.pending_save_hooks(id, &new).is_empty());
        ws.save_active(None).unwrap();
        assert!(!dir.join("new/redirected").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn to_md_rejects_invalid_paths_and_does_not_export_after_a_failed_save() {
        let dir = scratch("to_md_error");
        let path = dir.join("book.leo").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        std::fs::create_dir(dir.join("blocked.md")).unwrap();
        for arg in ["", "name", "\"book.leo\"", "\"x.md\", \"y.md\"", "\"blocked.md\""] {
            let body = format!("@on-save1 @command to_md({arg})\nHello");
            ws.active_doc_mut().unwrap().outline.set_body(&[0], body).unwrap();
            assert!(ws.decide_save_hooks(id, &path, ws.pending_save_hooks(id, &path), true));
            assert!(ws.save_active(Some(&path)).unwrap_err().contains("to_md"));
            assert!(!Path::new(&path).exists());
        }
        let body = "@on-save2 @command to_md(\"after.md\")\nHello";
        ws.active_doc_mut().unwrap().outline.set_body(&[0], body.into()).unwrap();
        let bad = dir.join("blocked.md");
        let bad = bad.to_str().unwrap();
        assert!(ws.decide_save_hooks(id, bad, ws.pending_save_hooks(id, bad), true));
        assert!(ws.save_active(Some(bad)).is_err());
        assert!(!dir.join("after.md").exists());
        assert!(ws.decide_save_hooks(id, &path, ws.pending_save_hooks(id, &path), true));
        ws.save_active(Some(&path)).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("after.md")).unwrap(),
            "---\ntitle: \"New Outline\"\n---\n\nHello\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn personal_commands_accept_literal_arguments_in_hooks_and_the_minibuffer() {
        let dir = scratch("personal_commands");
        let file = dir.join("mySettings.leo");
        let mut settings = Outline::new_empty();
        settings.set_headline(&[0], "@settings".into()).unwrap();
        let group = settings.insert_child(&[0], "Commands").unwrap();
        let cmd = settings.insert_child(&group, "@command greet").unwrap();
        settings.set_body(&cmd, "@language typescript\nconst n: number = args[1]; g.es(p.h, script_args[0], n, args[2].flag);".into()).unwrap();
        let override_cmd = settings.insert_child(&group, "@command to_md").unwrap();
        settings.set_body(&override_cmd, "g.es('personal', script_args[0])".into()).unwrap();
        let hidden = settings.insert_child(&[0], "@ignore disabled").unwrap();
        settings.insert_child(&hidden, "@command hidden").unwrap();
        std::fs::write(&file, xml::write_leo_xml(&settings).unwrap()).unwrap();
        let mut ws = Workspace::new();
        ws.read_personal_settings(&file);
        let id = ws.new_outline();
        let path = dir.join("book.leo").to_string_lossy().into_owned();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "book".into()).unwrap();
        o.set_body(&[0], r#"@on-save1 @command greet("some, text", 7, {"flag":true})"#.into()).unwrap();
        o.insert_child(&[0], "chapter").unwrap();
        let names: Vec<_> = ws.state_dto().custom_commands.into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["greet", "to_md"]);
        ws.run_command(r#"greet('a,b', 3, {"flag":false})"#).unwrap();
        assert!(ws.logs.iter().any(|l| l.text == "chapter a,b 3 false"));
        ws.run_command("@command to_md('override')").unwrap();
        assert!(ws.logs.iter().any(|l| l.text == "personal override"));
        assert!(ws.run_command("greet(g.es('should not run'))").is_err());
        assert!(!ws.logs.iter().any(|l| l.text == "should not run"));
        let token = ws.pending_save_hooks(id, &path);
        assert!(ws.decide_save_hooks(id, &path, token, true));
        ws.save_active(Some(&path)).unwrap();
        assert!(ws.logs.iter().any(|l| l.text == "book some, text 7 true"));
        assert!(ws.script_params.args.is_empty());
        assert!(ws.pending_save_hooks(id, &path).is_empty());
        settings.set_body(&cmd, "g.es('new')".into()).unwrap();
        std::fs::write(&file, xml::write_leo_xml(&settings).unwrap()).unwrap();
        ws.read_personal_settings(&file);
        assert!(!ws.pending_save_hooks(id, &path).is_empty());
        let o = &mut ws.active_doc_mut().unwrap().outline;
        let local = o.insert_child(&[0], "@command greet").unwrap();
        o.set_body(&local, "g.es('local', script_args[0])".into()).unwrap();
        // The old location still supplies unique commands, but cannot shadow personal ones.
        ws.run_command(r#"greet("outside")"#).unwrap();
        assert_eq!(ws.logs.last().unwrap().text, "new");
        let o = &mut ws.active_doc_mut().unwrap().outline;
        let root = o.insert_child(&[0], "@settings").unwrap();
        let group = o.insert_child(&root, "Commands").unwrap();
        // The same GNX occurs outside @settings first.
        let gnx = o.gnx_at(&local).unwrap().to_owned();
        let parent = o.gnx_at(&group).unwrap().to_owned();
        o.nodes.get_mut(&parent).unwrap().children.push(gnx);
        ws.run_command(r#"greet("first")"#).unwrap();
        assert!(ws.logs.iter().any(|l| l.text == "local first"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn command_priority_is_shared_by_completion_manual_calls_and_save_hooks() {
        let dir = scratch("command_priority");
        let path = dir.join("book.leo").to_string_lossy().into_owned();
        let mut ws = Workspace::new();
        let id = ws.new_outline();
        let mut settings = Outline::new_empty();
        settings.set_headline(&[0], "@settings".into()).unwrap();
        let personal = settings.insert_child(&[0], "@command to_md").unwrap();
        settings.set_body(&personal, "g.es('personal', args[0])".into()).unwrap();
        ws.personal.commands = commands::personal(&settings);

        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "book".into()).unwrap();
        o.set_body(&[0], r#"@on-save1 @command to_md("hook.md")"#.into()).unwrap();
        let old = o.insert_node(&[0], "@command to_md").unwrap();
        o.set_body(&old, "throw Error('outside')".into()).unwrap();
        let root = o.insert_node(&old, "@settings").unwrap();
        let ignored = o.insert_child(&root, "@ignore").unwrap();
        let disabled = o.insert_child(&ignored, "@command to_md").unwrap();
        o.set_body(&disabled, "throw Error('ignored')".into()).unwrap();
        let folder = o.insert_child(&root, "@commands").unwrap();
        let local = o.insert_child(&folder, "@command To_MD").unwrap();
        o.set_body(&local, "g.es('document', args[0])".into()).unwrap();
        o.selected = vec![0];

        for source in ["document", "personal", "builtin"] {
            let commands = ws.state_dto().custom_commands;
            assert_eq!(commands.len(), 1);
            assert_eq!(commands[0].name, "to_md");
            assert_eq!(commands[0].source, source);
            let token = ws.pending_save_hooks(id, &path);
            assert!(!token.is_empty(), "changing the chosen script requires fresh approval");
            assert!(ws.decide_save_hooks(id, &path, token, true));
            ws.save_active(Some(&path)).unwrap();
            ws.run_command(r#"to_md("manual.md")"#).unwrap();
            for file in ["hook.md", "manual.md"] {
                if source == "builtin" {
                    assert!(std::fs::read_to_string(dir.join(file)).unwrap().contains("title: \"book\""));
                } else {
                    assert!(ws.logs.iter().any(|l| l.text == format!("{source} {file}")));
                    assert!(!dir.join(file).exists());
                }
            }
            match source {
                "document" => {
                    ws.active_doc_mut().unwrap().outline.set_headline(&folder, "@ignore".into()).unwrap();
                }
                "personal" => ws.personal.commands.clear(),
                _ => {}
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn python_personal_command_receives_script_args() {
        if !has_python() { return; }
        let mut settings = Outline::new_empty();
        settings.set_headline(&[0], "@settings".into()).unwrap();
        let cmd = settings.insert_child(&[0], "@command note").unwrap();
        settings.set_body(&cmd, "@language python\np.b = script_args[0] * args[1]".into()).unwrap();
        let mut ws = Workspace::new();
        ws.personal.commands = commands::personal(&settings);
        ws.new_outline();
        ws.run_command("note('ha', 2)").unwrap();
        assert_eq!(ws.active_doc().unwrap().outline.node_at(&[0]).unwrap().body, "haha");
    }

    #[test]
    fn personal_to_md_expands_sections_in_place_and_preserves_previous_output_on_error() {
        let dir = scratch("sections_to_md");
        let mut settings = Outline::new_empty();
        settings.set_headline(&[0], "@settings".into()).unwrap();
        let cmd = settings.insert_child(&[0], "@command to_md").unwrap();
        let code = include_str!("../scripts/to_md.js");
        settings.set_body(&cmd, format!("@language javascript\n{code}\ng.es('customized')")).unwrap();
        let mut ws = Workspace::new();
        ws.personal.commands = commands::personal(&settings);
        let id = ws.new_outline();
        let path = dir.join("source.leo").to_string_lossy().into_owned();
        let md = dir.join("book.md");
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "Book: \"One\" #notes".into()).unwrap();
        o.set_body(&[0], "@language md\n@on-save1 @command to_md(\"./book.md\")".into()).unwrap();
        let chapter = o.insert_child(&[0], "c1").unwrap();
        let section = o.insert_child(&chapter, "First").unwrap();
        o.set_body(&section, concat!("head\n\n<< Topic >>\n\ntail\n  <<topic>>\n",
            "inline << Topic >>\n```\n<<literal>>\n```").into()).unwrap();
        let topic = o.insert_child(&section, "<< topic >>").unwrap();
        o.set_body(&topic, "@language md\none\n  <<inside>>\ntwo".into()).unwrap();
        let sub = o.insert_child(&topic, "<< inside >>").unwrap();
        o.set_body(&sub, "middle".into()).unwrap();
        o.insert_child(&section, "<< unused >>").unwrap();
        o.insert_child(&[0], "c2").unwrap();
        assert!(ws.decide_save_hooks(id, &path, ws.pending_save_hooks(id, &path), true));
        ws.save_active(Some(&path)).unwrap();
        assert!(ws.logs.iter().any(|l| l.text == "customized"));
        let output = std::fs::read_to_string(&md).unwrap();
        assert_eq!(output, concat!("---\ntitle: \"Book: \\\"One\\\" #notes\"\n---\n\n# c1\n## First\n",
            "head\n\none\n  middle\ntwo\n\ntail\n  one\n    middle\n  two\n",
            "inline << Topic >>\n```\n<<literal>>\n```\n# c2\n"));
        ws.active_doc_mut().unwrap().outline.set_body(&section, "<<missing>>".into()).unwrap();
        assert!(ws.save_active(None).unwrap_err().contains("undefined section"));
        assert_eq!(std::fs::read_to_string(&md).unwrap(), output);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("leo_nsh_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `@file m.py` with one child `m1`, as the one outline of a new workspace.
    fn file_tree() -> Workspace {
        let mut ws = Workspace::new();
        ws.new_outline();
        let o = &mut ws.active_doc_mut().unwrap().outline;
        o.set_headline(&[0], "@file m.py".into()).unwrap();
        o.set_body(&[0], "@language python\n@others\n".into()).unwrap();
        let c = o.insert_child(&[0], "m1").unwrap();
        o.set_body(&c, "v = 1\n".into()).unwrap();
        ws
    }

    fn has_python() -> bool {
        std::process::Command::new("python3").arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
    }

    #[test]
    fn the_attributes_of_the_nodes_of_a_file_tree_are_kept_in_leojs_and_in_leo() {
        let dir = scratch("tree_uas");
        let mut ws = file_tree();
        let child = {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            let child = o.gnx_at(&[0, 0]).unwrap().to_string();
            o.nodes.get_mut(&child).unwrap().tua.insert("str_note".into(), "on the child".into());
            child
        };
        let child_note = |ws: &Workspace| ws.active_doc().unwrap().outline.node_at(&[0, 0]).unwrap().tua.get("str_note").cloned();

        // .leojs: the tree is not in the file, the attribute is; read again, the node has it,
        // and a second save (the tree and its file agree) still writes it.
        let leojs_path = dir.join("p.leojs");
        ws.save_active(Some(leojs_path.to_str().unwrap())).unwrap();
        ws.save_active(None).unwrap();
        let text = std::fs::read_to_string(&leojs_path).unwrap();
        assert!(!text.contains("\"m1\"") && text.contains("on the child"), "{text}");
        let mut again = Workspace::new();
        again.open_file(leojs_path.to_str().unwrap()).unwrap();
        assert_eq!(child_note(&again).as_deref(), Some("on the child"));
        again.save_active(None).unwrap();
        assert!(std::fs::read_to_string(&leojs_path).unwrap().contains("on the child"));

        // The same file as Leo writes it (the attributes of every node, by gnx) is read the same.
        let file: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(file["uas"][&child]["str_note"], "on the child");

        // .leo: Leo keeps them on the <v> element of the tree's root, by the node's place.
        let leo_path = dir.join("p.leo");
        again.save_active(Some(leo_path.to_str().unwrap())).unwrap();
        let xml_text = std::fs::read_to_string(&leo_path).unwrap();
        let hex = xml_text.split("descendentVnodeUnknownAttributes=\"").nth(1).and_then(|t| t.split('"').next()).expect(&xml_text);
        assert_eq!(crate::ua::unpickle_hex(hex).unwrap(), serde_json::json!({"0.0": {"str_note": "on the child"}}));
        assert!(!xml_text.contains("<vh>m1</vh>"), "{xml_text}");
        // From there to .leojs again, the node still has it.
        let mut from_leo = Workspace::new();
        from_leo.open_file(leo_path.to_str().unwrap()).unwrap();
        let back = dir.join("back.leojs");
        from_leo.save_active(Some(back.to_str().unwrap())).unwrap();
        let file: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&back).unwrap()).unwrap();
        assert_eq!(file["uas"][&child]["str_note"], "on the child");

        // The external file is gone: the node is not there, its attributes stay in the file.
        std::fs::remove_file(dir.join("m.py")).unwrap();
        let mut gone = Workspace::new();
        gone.open_file(leojs_path.to_str().unwrap()).unwrap();
        assert!(gone.logs.iter().any(|l| l.kind == "error" && l.text.starts_with("not found:") && l.text.contains("m.py")), "{:?}", gone.logs.iter().map(|l| &l.text).collect::<Vec<_>>());
        gone.active_doc_mut().unwrap().outline.insert_node(&[0], "other").unwrap();
        gone.save_active(None).unwrap();
        assert!(std::fs::read_to_string(&leojs_path).unwrap().contains("on the child"));
        assert!(!dir.join("m.py").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_that_fails_leaves_the_outline_where_it_was() {
        let dir = scratch("failed_save");
        let mut ws = file_tree();
        ws.active_doc_mut().unwrap().outline.set_headline(&[0], "@clean m.py".into()).unwrap();
        let good = dir.join("good.leo");
        ws.save_active(Some(good.to_str().unwrap())).unwrap();

        // A place that cannot be written: below a file.
        std::fs::write(dir.join("a-file"), "x").unwrap();
        ws.active_doc_mut().unwrap().outline.set_body(&[0, 0], "v = 2\n".into()).unwrap();
        assert!(ws.save_active(Some(dir.join("a-file/x.leo").to_str().unwrap())).is_err());
        let doc = ws.active_doc().unwrap();
        assert_eq!(doc.outline.file_path.as_deref(), good.to_str());
        assert_eq!(doc.display_name, "good.leo");
        assert!(doc.outline.changed);

        // The plain save that follows goes to the file the outline is in.
        ws.save_active(None).unwrap();
        assert!(std::fs::read_to_string(dir.join("m.py")).unwrap().contains("v = 2"));
        assert!(!ws.active_doc().unwrap().outline.changed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_outline_read_as_json_is_saved_as_json_whatever_the_file_is_called() {
        let dir = scratch("json_name");
        let mut ws = file_tree();
        ws.active_doc_mut().unwrap().outline.set_headline(&[0], "plain".into()).unwrap();
        let leojs_path = dir.join("p.leojs");
        ws.save_active(Some(leojs_path.to_str().unwrap())).unwrap();
        for name in ["p.json", "p.outline"] {
            let other = dir.join(name);
            std::fs::copy(&leojs_path, &other).unwrap();
            let mut again = Workspace::new();
            again.open_file(other.to_str().unwrap()).unwrap();
            again.active_doc_mut().unwrap().outline.set_body(&[0, 0], "v = 2\n".into()).unwrap();
            again.save_active(None).unwrap();
            let text = std::fs::read_to_string(&other).unwrap();
            assert!(text.trim_start().starts_with('{') && text.contains("v = 2"), "{name}: {text}");
            // Saved under a name that says XML, it is XML; and from then on it stays XML.
            let leo = dir.join(format!("{name}.leo"));
            again.save_active(Some(leo.to_str().unwrap())).unwrap();
            again.save_active(None).unwrap();
            assert!(std::fs::read_to_string(&leo).unwrap().starts_with("<?xml"), "{name}");
        }
        // A new outline saved as .json is JSON too.
        let mut fresh = file_tree();
        fresh.active_doc_mut().unwrap().outline.set_headline(&[0], "plain".into()).unwrap();
        let named = dir.join("new.json");
        fresh.save_active(Some(named.to_str().unwrap())).unwrap();
        assert!(std::fs::read_to_string(&named).unwrap().trim_start().starts_with('{'));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_python_script_saves_what_it_changed_and_runs_in_the_selected_place_of_a_clone() {
        if !has_python() {
            return;
        }
        // c.save() writes the text the script set, not only the nodes it made.
        let dir = scratch("py_save");
        let mut ws = Workspace::new();
        ws.new_outline();
        ws.select("0");
        let file = dir.join("s.leo");
        ws.save_active(Some(file.to_str().unwrap())).unwrap();
        ws.active_doc_mut().unwrap().outline.set_body(&[0], "@language python\nn = p.insertAsLastChild('made')\nn.b = 'its ' + 'body'\nc.save()\n".into()).unwrap();
        ws.run_script("").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("<vh>made</vh>") && text.contains(">its body</t>"), "{text}");
        assert!(!ws.active_doc().unwrap().outline.changed);
        let _ = std::fs::remove_dir_all(&dir);

        // `p` is the place that is selected: the second of two clones.
        let mut ws = Workspace::new();
        ws.new_outline();
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            o.set_headline(&[0], "top".into()).unwrap();
            let x = o.insert_child(&[0], "x").unwrap();
            o.clone_node(&x).unwrap();
            o.insert_child(&[0], "y").unwrap();
        }
        ws.select("0/1");
        ws.active_doc_mut().unwrap().outline.set_body(&[0, 1], "@language python\np.insertAfter('after the second')\n".into()).unwrap();
        ws.run_script("").unwrap();
        let o = &ws.active_doc().unwrap().outline;
        let heads: Vec<&str> = o.node_at(&[0]).unwrap().children.iter().map(|g| o.nodes[g].headline.as_str()).collect();
        assert_eq!(heads, ["x", "x", "after the second", "y"]);
    }

    #[test]
    fn the_preview_of_a_section_of_an_auto_markdown_tree_has_its_heading_and_what_is_below() {
        let mut ws = Workspace::new();
        ws.new_outline();
        {
            let o = &mut ws.active_doc_mut().unwrap().outline;
            o.set_headline(&[0], "@auto-md guide.md".into()).unwrap();
            let g = o.gnx_at(&[0]).unwrap().to_string();
            crate::importer::import_markdown_into(o, &g, "Intro\n\n# One\n\ntext one\n\n## Sub\n\nsub text\n\n# Two\n\ntext two\n");
        }
        ws.select("0/0");
        assert_eq!(ws.compose_by_gnx(""), "# One\n\ntext one\n\n## Sub\n\nsub text\n\n");
        ws.select("0/0/0");
        assert_eq!(ws.compose_by_gnx(""), "## Sub\n\nsub text\n\n");
        // As a script, a node is its own text: Markdown is not put in.
        ws.select("0/0");
        assert!(!ws.script_text("").contains("## Sub"));
    }
}
