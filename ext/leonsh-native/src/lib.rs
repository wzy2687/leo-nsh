//! `leonsh-native`: Pure Rust Leo Editor workspace engine & cross-platform dialogs exposed to NSH TSX.

mod ai_bridge;
pub mod atfile;
mod browser_preview;
pub mod dialogs;
pub mod find;
pub mod importer;
pub mod langs;
pub mod leojs;
pub mod merge;
pub mod model;
pub mod script;
pub mod sentinels;
#[cfg(feature = "sync")]
pub mod sync;
pub mod ua;
pub mod undo;
pub mod workspace;
pub mod xml;

use crate::browser_preview::PreviewKind;
use crate::find::SearchOptions;
use crate::model::decode_pos;
use crate::workspace::Workspace;
use nsh_core::prelude::*;
use std::collections::HashSet;

#[native_module("leonsh-native")]
fn native(registry: &mut Registry) {
    registry.class::<LeoEngine>().module::<NativeDialogs>();
}

/// Cross-platform native Open/Save `.leo` file dialogs.
#[module]
pub struct NativeDialogs;

#[module]
impl NativeDialogs {
    /// Choose the local workspace. Cancellation never enables sync.
    pub async fn choose_sync_folder() -> String {
        dialogs::choose_sync_folder().await.unwrap_or_default()
    }

    /// Opens a native OS file picker for `.leo` outlines; returns path or empty string if cancelled.
    pub async fn choose_open_file() -> String {
        dialogs::choose_open_leo_file().await.unwrap_or_default()
    }

    /// Opens a native OS save dialog for `.leo` outlines; returns path or empty string if cancelled.
    pub async fn choose_save_file(suggested_name: String) -> String {
        dialogs::choose_save_leo_file(&suggested_name).await.unwrap_or_default()
    }
}

/// Multi-document Leo workspace controller backed by pure Rust DAG, `.leo` XML, Undo/Redo, Nav, Find/Clone-Find, and `@file`/`@clean`/`@edit`.
#[class]
pub struct LeoEngine {
    ws: Workspace,
    #[cfg(feature = "sync")]
    sync_batch: Option<sync::desktop::Batch>,
    #[cfg(feature = "sync")]
    sync_cancel: sync::desktop::Cancellation,
    ai: Option<ai_bridge::Bridge>,
    preview: Option<browser_preview::BrowserPreview>,
}

impl LeoEngine {
    fn start_preview(&mut self, kind: PreviewKind) -> String {
        let Some(doc) = self.ws.active_doc() else { return String::new() };
        if let Some(active) = self.preview.as_ref().filter(|p| p.matches(doc, kind)) {
            return active.url.clone();
        }
        match browser_preview::BrowserPreview::start(doc, kind) {
            Ok(preview) => {
                let url = preview.url.clone();
                self.preview = Some(preview);
                url
            }
            Err(error) => {
                self.ws.log_err(format!("Could not start browser preview: {error}"));
                String::new()
            }
        }
    }
}

#[class]
impl LeoEngine {
    /// Creates a new workspace preloaded with `demo.leo`.
    pub fn new() -> Self {
        Self {
            ws: Workspace::new(),
            ai: None,
            preview: None,
            #[cfg(feature = "sync")]
            sync_batch: None,
            #[cfg(feature = "sync")]
            sync_cancel: Default::default(),
        }
    }

    /// Network and snapshot preparation run off the editor thread.
    #[cfg(feature = "sync")]
    pub async fn workspace_sync(this: Instance<Self>, request: String, busy: bool) -> String {
        let (blocked, cancel) = this.with(|engine| (engine.ws.sync_blocked(busy), engine.sync_cancel.clone()));
        match sync::desktop::run(request, blocked, cancel).await {
            Ok((reply, batch)) => {
                if batch.is_some() {
                    this.with_mut(|engine| engine.sync_batch = batch);
                }
                reply.to_string()
            }
            Err(e) => serde_json::json!({"error":e.to_string()}).to_string(),
        }
    }

    /// Stop subsequent transfers from this configuration, even mid-pass.
    #[cfg(feature = "sync")]
    pub fn cancel_workspace_sync(&mut self) {
        self.sync_cancel.stop();
        self.sync_batch = None;
    }

    /// Final guard and in-memory refresh happen in one UI turn.
    #[cfg(feature = "sync")]
    pub fn finish_workspace_sync(&mut self, accept: bool, busy: bool) -> String {
        let Some(batch) = self.sync_batch.take().filter(|_| accept) else { return "{}".into() };
        match batch.finish(&mut self.ws, busy) {
            Ok(reply) => reply.to_string(),
            Err(e) => serde_json::json!({"error":e.to_string()}).to_string(),
        }
    }

    /// Absolute path for the setup prompt, independent of the active document.
    pub fn ai_setup_guide(&self) -> String {
        ai_bridge::setup_guide()
            .and_then(|path| path.into_os_string().into_string().ok())
            .unwrap_or_default()
    }

    /// A fresh session binds requests and revisions to just the active outline.
    pub fn start_ai_bridge(&mut self) -> bool {
        let Some(id) = self.ws.active_id else { return false };
        match ai_bridge::Bridge::start(id) {
            Ok(bridge) => {
                self.ai = Some(bridge);
                true
            }
            Err(error) => {
                self.ws.log_err(format!("Could not connect AI: {error}"));
                false
            }
        }
    }

    /// Revoke the connection and stop accepting local requests.
    pub fn stop_ai_bridge(&mut self) {
        self.ai = None;
    }

    /// Await a single request without borrowing the engine across the wait.
    pub async fn wait_for_ai_request(this: Instance<Self>) -> bool {
        let inbox = this.with(|engine| engine.ai.as_ref().map(|b| b.inbox.clone()));
        let Some(inbox) = inbox else { return false };
        let Some(job) = inbox.lock().await.recv().await else { return false };
        this.with_mut(|engine| {
            let Some(bridge) = engine.ai.as_mut() else { return false };
            if !std::sync::Arc::ptr_eq(&bridge.inbox, &inbox) { return false; }
            bridge.pending = Some(job);
            true
        })
    }

    /// Process the pending request, returning whether the window needs a refresh.
    pub fn process_ai_request(&mut self, busy: bool) -> bool {
        self.ai.as_mut().is_some_and(|b| b.process(&mut self.ws, busy))
    }

    /// Pin the selected subtree. A new root or view gets its own private URL.
    pub fn start_browser_preview(&mut self) -> String {
        self.start_preview(PreviewKind::Markdown)
    }

    /// Show the pinned subtree as a mind map with individually rendered Markdown notes.
    pub fn start_mind_map_preview(&mut self) -> String {
        self.start_preview(PreviewKind::MindMap)
    }

    /// Wait for a user selection without polling or borrowing the workspace across await.
    pub async fn wait_for_preview_click(this: Instance<Self>) -> bool {
        let listener = this.with(|engine| engine.preview.as_ref().map(|p| p.click_listener()));
        let Some(mut clicks) = listener else { return false };
        clicks.changed().await.is_ok()
    }

    /// Reveal the most recent selection after the UI has committed its headline draft.
    pub fn follow_preview_click(&mut self) -> bool {
        self.preview.as_mut().is_some_and(|p| p.follow_click(&mut self.ws))
    }

    /// Publish the latest in-memory outline. False means the pinned root is gone.
    pub fn sync_browser_preview(&mut self) -> bool {
        if self.preview.as_mut().is_some_and(|p| p.sync(&self.ws)) {
            return true;
        }
        self.stop_browser_preview();
        false
    }

    /// Close the local listener and disconnect its browser clients.
    pub fn stop_browser_preview(&mut self) {
        self.preview = None;
    }

    /// Load trusted personal settings and scripts at application startup.
    pub fn load_personal_settings(&mut self) {
        self.ws.load_personal_settings();
    }

    /// Return the personal settings and LeoNSH data nodes as JSON.
    pub fn personal_settings_json(&self) -> String {
        self.ws.personal_settings_json()
    }

    /// The settings an earlier build left in Leo Editor's own settings file, in the shape of
    /// `personal_settings_json`; empty when there are none. That file is only read.
    pub fn legacy_personal_settings_json(&self) -> String {
        self.ws.legacy_personal_settings_json()
    }

    /// Adds a line to the log pane.
    pub fn log_info(&mut self, text: String) {
        self.ws.log_info(text);
    }

    /// Apply settings edits to the personal file and any open tab. Returns an error or an empty string.
    pub fn update_personal_settings_json(&mut self, json: String) -> String {
        match self.ws.update_personal_settings(&json) {
            Ok(()) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Return the current workspace state as JSON.
    pub fn state_json(&self) -> String {
        serde_json::to_string(&self.ws.state_dto()).unwrap_or_else(|_| "{}".to_string())
    }

    /// Stable local identity for editor layouts. A display name alone (demo or untitled)
    /// never gives an outline a persistent layout.
    pub fn editor_layout_path(&self) -> String {
        let Some(path) = self.ws.active_doc().and_then(|doc| doc.outline.file_path.as_deref()) else {
            return String::new();
        };
        let Ok(full) = std::fs::canonicalize(path).or_else(|_| std::path::absolute(path)) else {
            return String::new();
        };
        let path = full.to_string_lossy();
        if cfg!(windows) { path.to_lowercase() } else { path.into_owned() }
    }

    /// Resolve only open tabs, including nodes hidden under collapsed ancestors.
    /// Paths can change after a move, so never trust a path without its GNX.
    pub fn body_tabs_json(&self, positions: String) -> String {
        let Some(doc) = self.ws.active_doc() else { return "[]".into() };
        let outline = &doc.outline;
        let positions: Vec<(String, String)> = serde_json::from_str(&positions).unwrap_or_default();
        let tabs: Vec<_> = positions.into_iter().filter_map(|(id, gnx)| {
            let path = decode_pos(&id)
                .filter(|p| outline.gnx_at(p) == Some(&gnx))
                .or_else(|| outline.find_position_of_gnx(&gnx))?;
            let node = outline.node_at(&path)?;
            Some(serde_json::json!({
                "id": model::encode_pos(&path), "gnx": gnx, "label": node.headline, "dirty": node.dirty,
            }))
        }).collect();
        serde_json::to_string(&tabs).unwrap_or_else(|_| "[]".into())
    }

    /// Read the second visible body without selecting it or affecting navigation history.
    pub fn body_view_json(&self, id: String, gnx: String) -> String {
        let Some(doc) = self.ws.active_doc() else { return "null".into() };
        let outline = &doc.outline;
        let Some(path) = decode_pos(&id).filter(|p| outline.gnx_at(p) == Some(&gnx)) else {
            return "null".into();
        };
        serde_json::json!({
            "text": outline.nodes[&gnx].body,
            "language": outline.detect_language(&path),
            "tabWidth": outline.detect_tabwidth(&path),
            "wrap": outline.detect_wrap(&path).0,
        }).to_string()
    }

    /// A tab outside the current hoist must also become visible in the outline.
    pub fn select_body_tab(&mut self, id: String, gnx: String) -> bool {
        if self.ws.reveal_node(&id, &gnx) == "gone" {
            return false;
        }
        if let Some(doc) = self.ws.active_doc_mut() {
            let o = &mut doc.outline;
            while o.hoist_stack.last().is_some_and(|root| !o.selected.starts_with(root)) {
                o.hoist_stack.pop();
            }
        }
        true
    }

    /// Returns the complete Minibuffer command catalog as JSON.
    pub fn commands_json(&self) -> String {
        serde_json::to_string(Workspace::command_catalog()).unwrap_or_else(|_| "[]".to_string())
    }

    /// Creates a new untitled outline tab and makes it active.
    pub fn new_outline(&mut self) -> u32 {
        self.ws.new_outline()
    }

    /// Takes the user's settings, a JSON object of names to values (text, numbers or booleans),
    /// in place of those it had: the core uses `tab_width`, `body_pane_wraps`, `target_language`,
    /// `gnx-kind`, `leo_id` and `python_path`, and scripts read any of them (`c.config`).
    pub fn set_user_settings_json(&mut self, json: String) {
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&json) else {
            return;
        };
        let mut settings = std::collections::BTreeMap::new();
        for (name, value) in map {
            let text = match value {
                serde_json::Value::String(s) => s,
                serde_json::Value::Bool(b) => b.to_string(),
                serde_json::Value::Number(n) => n.to_string(),
                _ => continue,
            };
            settings.insert(name, text);
        }
        self.ws.set_user_settings(&settings);
    }

    /// Opens a `.leo` XML string into a new tab; returns empty string on success or error message.
    pub fn open_xml(&mut self, xml_content: String, file_path: String) -> String {
        match self.ws.open_xml(&xml_content, &file_path) {
            Ok(_) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Reads and opens a `.leo` file from disk into a tab; returns empty string on success or error message.
    pub fn open_file(&mut self, path: String) -> String {
        match self.ws.open_file(&path) {
            Ok(_) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Switches the active outline tab by ID.
    pub fn switch_file(&mut self, id: u32) -> bool {
        self.ws.switch_file(id)
    }

    /// Closes an open outline tab by ID.
    pub fn close_file(&mut self, id: u32) -> bool {
        self.ws.close_file(id)
    }

    /// Saves the active outline to `path` (or its current path if empty); returns empty string on success or error.
    pub fn save_file(&mut self, path: String) -> String {
        let arg = if path.trim().is_empty() {
            None
        } else {
            Some(path.as_str())
        };
        match self.ws.save_active(arg) {
            Ok(_) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Pending permission snapshot as [outline path, hooks], or empty when already approved.
    pub fn pending_save_hooks(&self, id: u32, path: String) -> String {
        self.ws.pending_save_hooks(id, &path)
    }

    /// For the permission prompt: `[{place, settings, source}]` for the hooks of
    /// `pending_save_hooks`, in its order; empty when there is nothing to ask.
    pub fn pending_save_hook_notes(&self, id: u32, path: String) -> String {
        self.ws.pending_save_hook_notes(id, &path)
    }

    /// Apply the user's decision only if the scripts, tab and destination still match.
    pub fn decide_save_hooks(&mut self, id: u32, path: String, snapshot: String, trust: bool) -> bool {
        self.ws.decide_save_hooks(id, &path, snapshot, trust)
    }

    /// Saves a specific outline tab by `id` to `path` (prevents Save As from overwriting a
    /// different tab if the user switched tabs while the native dialog was open).
    pub fn save_file_by_id(&mut self, id: u32, path: String) -> String {
        let arg = if path.trim().is_empty() {
            None
        } else {
            Some(path.as_str())
        };
        match self.ws.save_doc(id, arg) {
            Ok(_) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Selects a node by its encoded position ID.
    pub fn select(&mut self, pos_id: String) {
        self.ws.select(&pos_id);
    }

    /// Expands all ancestors of `pos_id` and selects it.
    pub fn reveal_and_select(&mut self, pos_id: String) {
        self.ws.reveal_and_select(&pos_id);
    }

    /// Selects the node `gnx` that a list of results had at `pos_id`: there, or where it is now.
    /// Returns "here", "moved" or "gone".
    pub fn reveal_node(&mut self, pos_id: String, gnx: String) -> String {
        self.ws.reveal_node(&pos_id, &gnx).to_string()
    }

    /// Jumps to the first occurrence of `gnx` in the active outline.
    pub fn goto_gnx(&mut self, gnx: String) -> bool {
        self.ws.goto_gnx(&gnx)
    }

    /// Updates expanded nodes from the Tree component's `onExpandedChange` JSON array.
    pub fn set_expanded_ids(&mut self, ids_json: String) {
        let Some(doc) = self.ws.active_doc_mut() else {
            return;
        };
        if let Ok(ids) = serde_json::from_str::<Vec<String>>(&ids_json) {
            let open: HashSet<String> = ids.into_iter().collect();
            doc.outline.set_expanded_rows(&open);
        }
    }

    /// Updates the headline of the node at `pos_id` (or currently selected node if empty).
    pub fn set_headline(&mut self, pos_id: String, headline: String) {
        let Some(doc) = self.ws.active_doc_mut() else {
            return;
        };
        let path = if pos_id.is_empty() {
            doc.outline.selected.clone()
        } else if let Some(p) = decode_pos(&pos_id) {
            p
        } else {
            return;
        };
        let key = doc.outline.gnx_at(&path).map(|g| format!("headline:{g}"));
        let changed = doc
            .outline
            .node_at(&path)
            .map(|n| n.headline != headline)
            .unwrap_or(false);
        if changed {
            doc.undo.record(&doc.outline, "Edit Headline", key);
            let _ = doc.outline.set_headline(&path, headline);
        }
    }

    /// Updates the selected node's body text (live-synced across all clones).
    pub fn set_body(&mut self, body: String) {
        let Some(doc) = self.ws.active_doc_mut() else {
            return;
        };
        let sel = doc.outline.selected.clone();
        let key = doc.outline.gnx_at(&sel).map(|g| format!("body:{g}"));
        let changed = doc
            .outline
            .node_at(&sel)
            .map(|n| n.body != body)
            .unwrap_or(false);
        if changed {
            doc.undo.record(&doc.outline, "Edit Body", key);
            let _ = doc.outline.set_body(&sel, body);
        }
    }

    /// Executes any Leo command by name (e.g. `"sort-siblings"`, `"clone-node"`, `"open foo.leo"`).
    /// Returns empty string on success or error message on failure.
    pub fn run_command(&mut self, command: String) -> String {
        match self.ws.run_command(&command) {
            Ok(_) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Searches the active outline for the Nav tab and returns JSON array of `NavEntryDto`.
    pub fn nav_search_json(&self, query: String, include_bodies: bool, scope: u32) -> String {
        let entries = self.ws.nav_search(&query, include_bodies, scope as u8);
        serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string())
    }

    /// Returns Nav quick-list JSON (`"marked"`, `"changed"`, or `"history"`).
    pub fn nav_list_json(&self, kind: String) -> String {
        let entries = self.ws.nav_quick_list(&kind);
        serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string())
    }

    /// Steps to the next or previous match in the outline; returns JSON `SearchHit` or `"null"`.
    pub fn find_step_json(&mut self, opts_json: String, forward: bool) -> String {
        let Ok(opts) = serde_json::from_str::<SearchOptions>(&opts_json) else {
            return "null".to_string();
        };
        match self.ws.find_step(&opts, forward) {
            Some(hit) => serde_json::to_string(&hit).unwrap_or_else(|_| "null".to_string()),
            None => "null".to_string(),
        }
    }

    /// Replaces one match in the selected node (optionally advancing to the next match); returns JSON `{ replaced, next }`.
    pub fn replace_one_json(&mut self, opts_json: String, replacement: String, then_find: bool) -> String {
        let Ok(opts) = serde_json::from_str::<SearchOptions>(&opts_json) else {
            return r#"{"replaced":false,"next":null}"#.to_string();
        };
        let (replaced, next) = self.ws.replace_one(&opts, &replacement, then_find);
        serde_json::json!({ "replaced": replaced, "next": next }).to_string()
    }

    /// Replaces all matches in scope and returns total replacement count.
    pub fn replace_all_json(&mut self, opts_json: String, replacement: String) -> u32 {
        let Ok(opts) = serde_json::from_str::<SearchOptions>(&opts_json) else {
            return 0;
        };
        self.ws.replace_all(&opts, &replacement) as u32
    }

    /// Runs Clone-Find using `opts_json`; returns empty string on success or error message.
    pub fn clone_find_json(&mut self, opts_json: String) -> String {
        let Ok(opts) = serde_json::from_str::<SearchOptions>(&opts_json) else {
            return "Invalid search options".to_string();
        };
        match self.ws.clone_find_all(&opts) {
            Ok(_) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Composes a node's subtree cleanly (expanding `@others` and `<< section >>`). Empty `gnx` uses selected node.
    pub fn compose_script(&self, gnx: String) -> String {
        self.ws.compose_by_gnx(&gnx)
    }

    /// Returns the detected language for `gnx` (or selected node if empty).
    pub fn script_language(&self, gnx: String) -> String {
        self.ws.language_for_gnx(&gnx)
    }

    /// Runs a node's script (JavaScript or TypeScript) in the built-in engine; what it prints
    /// and any error go to the log. Empty `gnx` runs the selected node. Returns the error, or
    /// an empty string.
    pub fn run_script(&mut self, gnx: String) -> String {
        match self.ws.run_script(&gnx) {
            Ok(()) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Runs a node's composed script via local `python3` with Leo's `(g, c, p)` shim. Returns empty string on success or error.
    pub fn run_python_script(&mut self, gnx: String) -> String {
        match self.ws.run_python_script(&gnx) {
            Ok(_) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Removes a user-pinned script button by `gnx`.
    pub fn remove_script_button(&mut self, gnx: String) {
        self.ws.remove_pinned_script_button(&gnx);
    }

    /// Appends a log line (`kind`: `"log"`, `"info"`, or `"error"`).
    pub fn append_log(&mut self, kind: String, text: String) {
        self.ws.log_msg(&kind, text);
    }

    /// Checks whether the active `.leo` file or any synced `@<file>` changed externally on disk; returns JSON `ExternalChangesDto`.
    pub fn check_external_changes_json(&self, on_focus: bool) -> String {
        serde_json::to_string(&self.ws.external_changes(on_focus))
            .unwrap_or_else(|_| r#"{"leoChanged":false,"leoPath":null,"externalChanged":[]}"#.to_string())
    }

    /// Reloads externally modified `.leo` or `@<file>` files into the active outline. Returns empty string on success or error.
    pub fn reload_external_changes(&mut self) -> String {
        match self.ws.reload_external_changes() {
            Ok(_) => String::new(),
            Err(e) => {
                self.ws.log_err(&e);
                e
            }
        }
    }

    /// Acknowledges current disk timestamps so ignored external changes do not re-prompt.
    pub fn acknowledge_external_changes(&mut self) {
        self.ws.acknowledge_external_changes();
    }

    /// The user chose Overwrite: the next save writes the outline over the files that changed outside.
    pub fn overwrite_external_changes(&mut self) {
        self.ws.overwrite_external_changes();
    }

    /// Saves a changed file in place without switching tabs. Returns an error if the user must intervene.
    pub fn auto_save_file(&mut self, id: u32) -> String {
        self.ws.auto_save_doc(id).err().unwrap_or_default()
    }

    /// Restores recent file paths from persisted client storage (JSON array of path strings).
    pub fn set_recent_files_json(&mut self, json: String) {
        if let Ok(paths) = serde_json::from_str::<Vec<String>>(&json) {
            self.ws.recent_files = paths.into_iter().take(15).collect();
        }
    }

    /// Reads body text of any node by position ID (for scripting API).
    pub fn get_body_at(&self, pos_id: String) -> String {
        self.ws.get_body_at(&pos_id)
    }

    /// Sets body text of any node by position ID (for scripting API).
    pub fn set_body_at(&mut self, pos_id: String, body: String) {
        self.ws.set_body_at(&pos_id, body);
    }

    /// Inserts a child node under `pos_id` and returns the new position ID (empty on failure).
    pub fn insert_child_at(&mut self, pos_id: String, headline: String) -> String {
        self.ws.insert_child_at(&pos_id, &headline).unwrap_or_default()
    }

    /// Inserts a sibling node after `pos_id` and returns the new position ID (empty on failure).
    pub fn insert_after_at(&mut self, pos_id: String, headline: String) -> String {
        self.ws.insert_after_at(&pos_id, &headline).unwrap_or_default()
    }

    /// Clones the node at `pos_id` and returns the new clone position ID (empty on failure).
    pub fn clone_at(&mut self, pos_id: String) -> String {
        self.ws.clone_at(&pos_id).unwrap_or_default()
    }

    /// Deletes the node at `pos_id` and returns whether it succeeded.
    pub fn delete_at(&mut self, pos_id: String) -> bool {
        self.ws.delete_at(&pos_id).is_ok()
    }

    /// Sets or clears the marked flag at `pos_id`.
    pub fn set_marked_at(&mut self, pos_id: String, marked: bool) {
        self.ws.set_marked_at(&pos_id, marked);
    }
}
