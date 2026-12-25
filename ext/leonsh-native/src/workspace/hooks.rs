//! Declarative Leo save events. Only the personal outline is trusted at startup.

use super::{OpenDoc, Outline, Path, Workspace};
use serde::Serialize;

#[derive(Clone, Serialize)]
pub(super) struct SaveHook {
    tag: &'static str,
    language: String,
    code: String,
    // A body directive runs at its declaring node, even when another node is selected.
    owner: Option<String>,
}

pub(super) fn collect(outline: &Outline) -> Vec<SaveHook> {
    let mut hooks = Vec::new();
    outline.visit_settings(|node| {
        let tag = match node.headline.split_whitespace().next() {
            Some("@on-save1" | "@save1") => "save1",
            Some("@on-save2" | "@save2") => "save2",
            _ => return,
        };
        // Keep each script self-contained. No inherited language, @others or section
        // references that could change the meaning of a previously approved script.
        let body = node.body.trim_start_matches(['\r', '\n']);
        let (first, rest) = body.split_once('\n').unwrap_or((body, ""));
        let mut words = first.split_whitespace();
        let (language, code) = if words.next() == Some("@language") {
            (words.next().unwrap_or("").to_lowercase(), rest)
        } else {
            ("javascript".into(), body)
        };
        if !code.trim().is_empty() {
            hooks.push(SaveHook {
                tag,
                language,
                code: code.to_owned(),
                owner: None,
            });
        }
    });
    hooks
}

/// Personal settings only supply explicitly declared global hook nodes.
/// Body actions are local and always pass through the document trust check.
fn collect_local(outline: &Outline) -> Vec<SaveHook> {
    use crate::sentinels::{body_lines, save_directive};
    use std::collections::{HashMap, HashSet};

    let mut hooks = collect(outline);
    let mut commands = HashMap::new();
    let mut actions = Vec::new();
    let mut seen = HashSet::new();
    let mut stack: Vec<_> = outline.root_children.iter().rev().collect();
    while let Some(gnx) = stack.pop() {
        if !seen.insert(gnx) {
            continue;
        }
        let Some(node) = outline.nodes.get(gnx) else {
            continue;
        };
        if node.is_ignored() {
            continue;
        }
        stack.extend(node.children.iter().rev());
        if let Some(name) = node.command_name() {
            commands.entry(name.to_lowercase()).or_insert(gnx);
        }
        if !node.body.contains("@on-save") {
            continue;
        }
        for (line, literal) in body_lines(node.body.lines()) {
            if !literal {
                if let Some((tag, action)) = save_directive(line) {
                    actions.push((gnx, tag, action));
                }
            }
        }
    }

    for (owner, tag, action) in actions {
        // Freeze the expanded command too. Editing a command or its @others
        // must invalidate consent, even when the referencing line didn't change.
        let (language, code) = if let Some(target) = commands.get(&action.to_lowercase()) {
            let pos = outline.find_position_of_gnx(target).unwrap_or_default();
            let language = match outline.detect_language(&pos).as_str() {
                "python" => "python",
                "typescript" => "typescript",
                _ => "javascript",
            };
            (language, Workspace::compose_script(outline, target))
        } else {
            ("javascript", action.to_owned())
        };
        hooks.push(SaveHook {
            tag,
            language: language.into(),
            code,
            owner: Some(owner.clone()),
        });
    }
    hooks
}

fn snapshot(target: &str, hooks: &[SaveHook]) -> String {
    serde_json::to_string(&(target, hooks)).expect("only strings in a save hook")
}

impl Workspace {
    fn editing_personal_settings(&self, doc: &OpenDoc, target: &str) -> bool {
        let Some(path) = &self.personal.path else {
            return false;
        };
        let same = |p: &str| {
            Path::new(p) == path
                || path
                    .canonicalize()
                    .is_ok_and(|a| Path::new(p).canonicalize().is_ok_and(|b| a == b))
        };
        same(target) || doc.outline.file_path.as_deref().is_some_and(same)
    }

    pub fn pending_save_hooks(&self, id: u32, target: &str) -> String {
        let Some(doc) = self.docs.iter().find(|doc| doc.id == id) else {
            return String::new();
        };
        let hooks = collect_local(&doc.outline);
        if hooks.is_empty() || self.editing_personal_settings(doc, target) {
            return String::new();
        }
        let token = snapshot(target, &hooks);
        if doc.trusted_hooks.as_ref() == Some(&token) {
            String::new()
        } else {
            token
        }
    }

    pub fn decide_save_hooks(&mut self, id: u32, target: &str, token: String, trust: bool) -> bool {
        // The tab could have closed, or its scripts changed, while the dialog was up.
        if token.is_empty() || self.pending_save_hooks(id, target) != token {
            return false;
        }
        let Some(doc) = self.docs.iter_mut().find(|doc| doc.id == id) else {
            return false;
        };
        doc.trusted_hooks = trust.then_some(token);
        true
    }

    pub(super) fn save_with_hooks(&mut self, id: u32, target: String) -> Result<String, String> {
        let doc = self
            .docs
            .iter()
            .find(|doc| doc.id == id)
            .ok_or("Outline is no longer open")?;
        // Freeze both phases before running any script. A script may edit the settings tree.
        let mut local = collect_local(&doc.outline);
        if (local.is_empty() && self.personal.hooks.is_empty())
            || self.editing_personal_settings(doc, &target)
        {
            return self.write_doc(id, target);
        }
        if !local.is_empty() && doc.trusted_hooks.as_ref() != Some(&snapshot(&target, &local)) {
            local.clear();
            self.log_info("Skipped untrusted local save hooks.");
        }
        let global = self.personal.hooks.clone();
        let previous = self.active_id.replace(id);
        let before = serde_json::json!({"tag":"save1", "fileName":target, "ok":null, "error":null});
        let prepared = global
            .iter()
            .chain(&local)
            .filter(|h| h.tag == "save1")
            .try_for_each(|hook| self.invoke_hook(hook, &before));
        let result = prepared.and_then(|_| self.write_doc(id, target.clone()));
        let after = serde_json::json!({
            "tag":"save2", "fileName":target, "ok":result.is_ok(), "error":result.as_ref().err()
        });
        for hook in local.iter().chain(&global).filter(|h| h.tag == "save2") {
            if let Err(e) = self.invoke_hook(hook, &after) {
                self.log_err(e);
            }
        }
        self.active_id = previous;
        result
    }

    fn invoke_hook(&mut self, hook: &SaveHook, event: &serde_json::Value) -> Result<(), String> {
        let previous = if let Some(owner) = &hook.owner {
            let outline = &mut self.active_doc_mut().ok_or("No active outline")?.outline;
            let Some(pos) = outline.find_position_of_gnx(owner) else {
                // A preceding hook removed this node.
                return Ok(());
            };
            let trail = outline.trail_of(&outline.selected);
            outline.selected = pos;
            trail
        } else {
            None
        };
        self.save_hook = Some(event.clone());
        let result = match hook.language.as_str() {
            "javascript" | "typescript" | "js" | "ts" | "python" => {
                self.run_script_code(&hook.code, &hook.language)
            }
            lang => Err(format!("Unsupported hook language '{lang}'")),
        };
        self.save_hook = None;
        if let (Some(trail), Some(doc)) = (previous, self.active_doc_mut()) {
            let outline = &mut doc.outline;
            if let Some(pos) = outline.follow_trail(&trail).or_else(|| {
                trail
                    .last()
                    .and_then(|(id, _)| outline.find_position_of_gnx(id))
            }) {
                outline.selected = pos;
            }
        }
        result.map_err(|e| format!("{} hook: {e}", hook.tag))
    }
}
