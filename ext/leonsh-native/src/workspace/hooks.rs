//! Declarative Leo save events. Only the personal outline is trusted at startup.

use super::commands;
use super::{OpenDoc, Outline, Workspace};
use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Action {
    Script { language: String, code: String },
    Command(commands::Invocation),
    Invalid { reason: String },
    // `@command name(...)` with no such command here: another computer's personal settings
    // may define it. Nothing runs, so there is nothing to trust and the save goes on.
    Missing { call: String },
}

#[derive(Clone, Serialize)]
pub(super) struct SaveHook {
    tag: &'static str,
    action: Action,
    // A body directive runs at its declaring node, even when another node is selected.
    owner: Option<String>,
    // For the permission prompt only, and so not part of the trusted snapshot: the headline of
    // the node that declares the hook, and where a named command's script comes from.
    #[serde(skip)]
    place: String,
    #[serde(skip)]
    source: &'static str,
}

/// What the permission prompt says about a hook beyond its snapshot entry.
#[derive(Serialize)]
struct HookNote<'a> {
    place: &'a str,
    /// Declared by a node under `@settings`; otherwise by a line of a node's body.
    settings: bool,
    /// Of a named command: "document", "legacy" (the outline's own), "personal" or "builtin".
    source: &'a str,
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
                action: Action::Script {
                    language,
                    code: code.to_owned(),
                },
                owner: None,
                place: node.headline.clone(),
                source: "",
            });
        }
    });
    hooks
}

/// Personal settings only supply explicitly declared global hook nodes.
/// Body actions are local and always pass through the document trust check.
pub(super) fn collect_local(
    outline: &Outline,
    destination: &str,
    personal: &commands::Registry,
) -> Vec<SaveHook> {
    use crate::sentinels::{body_lines, save_directive};
    use std::collections::HashSet;

    let mut hooks = collect(outline);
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

    if actions.is_empty() {
        return hooks;
    }
    let commands = commands::catalog(outline, personal);
    for (owner, tag, action) in actions {
        // Freeze the expanded command too. Editing a command or its @others
        // must invalidate consent, even when the referencing line didn't change.
        let explicit = action
            .strip_prefix("@command")
            .filter(|s| s.starts_with(char::is_whitespace))
            .map(str::trim_start);
        let text = explicit.unwrap_or(action);
        let name = commands::call_name(text).to_lowercase();
        let command = commands.get(&name);
        let source = command.map_or("", |command| command.source());
        let script = command.map(|command| command.script(outline));
        let action = if let Some(script) = script {
            let pos = outline.find_position_of_gnx(owner).unwrap_or_default();
            match commands::prepare(text, script, outline, &pos, Some(destination)) {
                Ok(call) => Action::Command(call),
                Err(e) => Action::Invalid {
                    reason: format!("{text}: {e}"),
                },
            }
        } else if explicit.is_some() {
            Action::Missing {
                call: text.to_owned(),
            }
        } else {
            Action::Script {
                language: "javascript".into(),
                code: action.to_owned(),
            }
        };
        hooks.push(SaveHook {
            tag,
            action,
            owner: Some(owner.clone()),
            place: outline.nodes.get(owner).map(|node| node.headline.clone()).unwrap_or_default(),
            source,
        });
    }
    hooks
}

fn snapshot(target: &str, hooks: &[SaveHook]) -> String {
    serde_json::to_string(&(target, hooks)).expect("only strings in a save hook")
}

fn runs(hook: &SaveHook) -> bool {
    !matches!(hook.action, Action::Missing { .. })
}

impl Workspace {
    fn editing_personal_settings(&self, doc: &OpenDoc, target: &str) -> bool {
        self.personal.matches(target)
            || doc
                .outline
                .file_path
                .as_deref()
                .is_some_and(|p| self.personal.matches(p))
    }

    pub fn pending_save_hooks(&self, id: u32, target: &str) -> String {
        let Some(doc) = self.docs.iter().find(|doc| doc.id == id) else {
            return String::new();
        };
        let hooks = collect_local(&doc.outline, target, &self.personal.commands);
        // Hooks that only name unknown commands run nothing: no question to ask.
        if !hooks.iter().any(runs) || self.editing_personal_settings(doc, target) {
            return String::new();
        }
        let token = snapshot(target, &hooks);
        if doc.trusted_hooks.as_ref() == Some(&token) {
            String::new()
        } else {
            token
        }
    }

    /// For the permission prompt: where each hook of `pending_save_hooks` is declared and whose
    /// script a named command runs, in the snapshot's order. Empty when there is nothing to ask.
    pub fn pending_save_hook_notes(&self, id: u32, target: &str) -> String {
        if self.pending_save_hooks(id, target).is_empty() {
            return String::new();
        }
        let Some(doc) = self.docs.iter().find(|doc| doc.id == id) else {
            return String::new();
        };
        let hooks = collect_local(&doc.outline, target, &self.personal.commands);
        let notes: Vec<_> = hooks
            .iter()
            .map(|hook| HookNote {
                place: &hook.place,
                settings: hook.owner.is_none(),
                source: hook.source,
            })
            .collect();
        serde_json::to_string(&notes).expect("only strings in a hook note")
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

    pub(super) fn save_with_hooks(
        &mut self,
        id: u32,
        target: String,
        expected: Option<super::FileStamp>,
    ) -> Result<String, String> {
        let doc = self
            .docs
            .iter()
            .find(|doc| doc.id == id)
            .ok_or("Outline is no longer open")?;
        // Freeze both phases before running any script. A script may edit the settings tree.
        let mut local = collect_local(&doc.outline, &target, &self.personal.commands);
        if (local.is_empty() && self.personal.hooks.is_empty())
            || self.editing_personal_settings(doc, &target)
        {
            return self.write_doc(id, target, expected);
        }
        let untrusted = local.iter().any(runs) && doc.trusted_hooks.as_ref() != Some(&snapshot(&target, &local));
        // Said once for each change, not at every automatic save.
        let missing: Vec<String> = local
            .iter()
            .filter_map(|hook| match &hook.action {
                Action::Missing { call } => Some(format!("{} ({}, in \"{}\")", call, hook.tag, hook.place)),
                _ => None,
            })
            .collect();
        let news = (doc.missing_hooks != missing).then(|| missing.clone());
        if let Some(doc) = self.docs.iter_mut().find(|doc| doc.id == id) {
            doc.missing_hooks = missing;
        }
        for call in news.iter().flatten() {
            self.log_info(format!("Skipped save hook, unknown command: {call}"));
        }
        if untrusted {
            local.clear();
            self.log_info("Skipped untrusted local save hooks.");
        }
        local.retain(runs);
        let global = self.personal.hooks.clone();
        let previous = self.active_id.replace(id);
        let before = serde_json::json!({"tag":"save1", "fileName":target, "ok":null, "error":null});
        let prepared = global
            .iter()
            .chain(&local)
            .filter(|h| h.tag == "save1")
            .try_for_each(|hook| self.invoke_hook(hook, &before));
        let result = prepared.and_then(|_| self.write_doc(id, target.clone(), expected));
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
        let outer = std::mem::take(&mut self.script_params);
        let result = match &hook.action {
            Action::Command(call) => self.invoke_command(call),
            Action::Invalid { reason } => Err(reason.clone()),
            Action::Missing { .. } => Ok(()),
            Action::Script { language, code } => match language.as_str() {
                "javascript" | "typescript" | "js" | "ts" | "python" => {
                    self.run_script_code(code, language)
                }
                lang => Err(format!("Unsupported hook language '{lang}'")),
            },
        };
        self.script_params = outer;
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
