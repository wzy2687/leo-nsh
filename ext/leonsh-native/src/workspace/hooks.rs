//! Declarative Leo save events. Only the personal outline is trusted at startup.

use super::{OpenDoc, Outline, Path, Workspace};
use crate::atfile;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Action {
    Script { language: String, code: String },
    Markdown { path: PathBuf },
    Invalid { reason: String },
}

#[derive(Clone, Serialize)]
pub(super) struct SaveHook {
    tag: &'static str,
    action: Action,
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
                action: Action::Script {
                    language,
                    code: code.to_owned(),
                },
                owner: None,
            });
        }
    });
    hooks
}

/// Parse the built-in call as data. No argument is evaluated as script code.
fn markdown_action(outline: &Outline, owner: &str, target: &str, args: &str) -> Action {
    let invalid = || Action::Invalid {
        reason: format!(
            r#"Expected @command to_md("./abook.md") with one quoted file path, got to_md{args}"#
        ),
    };
    let Some(arg) = args
        .trim()
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .map(str::trim)
    else {
        return invalid();
    };
    let path = if let Some(s) = arg.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        if s.contains('\'') {
            return invalid();
        }
        s.to_string()
    } else if let Ok(s) = serde_json::from_str::<String>(arg) {
        s
    } else {
        return invalid();
    };
    if path.trim().is_empty() || path.chars().any(char::is_control) {
        return invalid();
    }
    let Some(pos) = outline.find_position_of_gnx(owner) else {
        return invalid();
    };
    // Include the resolved output in the approval snapshot. An edited @path
    // must not redirect a previously approved hook.
    let path = atfile::resolve_external_path_at(outline, &pos, &path, Some(target));
    let dest = Path::new(target);
    let is_outline = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("leo") || s.eq_ignore_ascii_case("leojs"));
    if is_outline
        || path == dest
        || path
            .canonicalize()
            .is_ok_and(|p| dest.canonicalize().is_ok_and(|d| p == d))
    {
        return Action::Invalid {
            reason: format!("to_md cannot overwrite an outline: {}", path.display()),
        };
    }
    Action::Markdown { path }
}

/// Personal settings only supply explicitly declared global hook nodes.
/// Body actions are local and always pass through the document trust check.
fn collect_local(outline: &Outline, destination: &str) -> Vec<SaveHook> {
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
        let builtin = action
            .strip_prefix("@command")
            .filter(|s| s.starts_with(char::is_whitespace))
            .and_then(|s| s.trim_start().strip_prefix("to_md"));
        let action = if let Some(args) = builtin {
            markdown_action(outline, owner, destination, args)
        } else if let Some(target) = commands.get(&action.to_lowercase()) {
            let pos = outline.find_position_of_gnx(target).unwrap_or_default();
            let language = match outline.detect_language(&pos).as_str() {
                "python" => "python",
                "typescript" => "typescript",
                _ => "javascript",
            };
            Action::Script {
                language: language.into(),
                code: Workspace::compose_script(outline, target),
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
        let hooks = collect_local(&doc.outline, target);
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
        let mut local = collect_local(&doc.outline, &target);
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
        let (language, code) = match &hook.action {
            Action::Script { language, code } => (language, code),
            Action::Invalid { reason } => return Err(format!("{} hook: {reason}", hook.tag)),
            Action::Markdown { path } => {
                if event["ok"] == false {
                    return Ok(());
                }
                let doc = self.active_doc().ok_or("No active outline")?;
                let owner = hook.owner.as_deref().ok_or("to_md requires a node body")?;
                if doc.outline.find_position_of_gnx(owner).is_none() {
                    return Ok(());
                }
                let output = atfile::ExternalText {
                    kind: "to_md",
                    path: path.clone(),
                    content: crate::importer::compose_markdown_document(&doc.outline, owner),
                    errors: Vec::new(),
                };
                let wrote = atfile::write_composed(&output)
                    .map_err(|e| format!("{} hook: to_md {}: {e}", hook.tag, path.display()))?;
                let status = if wrote { "exported" } else { "unchanged" };
                self.log_out(format!("Markdown {status}: {}", path.display()));
                return Ok(());
            }
        };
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
        let result = match language.as_str() {
            "javascript" | "typescript" | "js" | "ts" | "python" => {
                self.run_script_code(code, language)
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
