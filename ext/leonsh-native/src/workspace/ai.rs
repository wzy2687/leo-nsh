//! A connection owns one outline. Only the editor thread touches the workspace.
use super::{FileStamp, OpenDoc, Outline, Workspace, atfile, decode_pos, encode_pos, hooks};
use crate::model::{OutlineSnapshot, PosPath};
use leonsh_ai::{Action, Direction, Edit, Request};
use serde_json::{Value, json};
use std::path::Path;

pub(crate) struct Session {
    id: u32,
    name: String,
    revision: u64,
    seen: Option<Seen>,
}

// The persistent node map shares unchanged structure. Compare its identity, not
// the undo depth: typing coalesces, and undo can be followed by a different edit.
struct Seen {
    snapshot: OutlineSnapshot,
    path: Option<String>,
    changed: bool,
}

impl Session {
    pub fn new(id: u32, name: String) -> Self {
        Self {
            id,
            name,
            revision: 0,
            seen: None,
        }
    }

    fn version(&mut self, o: &Outline) -> String {
        if !self.seen.as_ref().is_some_and(|s| {
            o.shares_snapshot(&s.snapshot) && s.path == o.file_path && s.changed == o.changed
        }) {
            self.seen = Some(Seen {
                snapshot: o.snapshot(),
                path: o.file_path.clone(),
                changed: o.changed,
            });
            self.revision += 1;
        }
        format!("{}.{}", self.name, self.revision)
    }

    pub fn execute(&mut self, ws: &mut Workspace, req: Request) -> Result<Value, String> {
        let doc = ws
            .active_doc()
            .filter(|d| d.id == self.id)
            .ok_or("wrong_outline")?;
        let o = &doc.outline;
        let mut result = json!({});
        match req {
            Request::Context => {}
            Request::Read { pos } => {
                let path = position(o, &pos)?;
                let n = o.node_at(&path).ok_or("wrong_node")?;
                result["node"] = json!({"pos":pos,"gnx":n.gnx,"headline":n.headline,"body":n.body,
                    "children":n.children.len(),"clone":o.is_clone(&n.gnx),"language":o.detect_language(&path)});
            }
            Request::Tree { pos, offset, limit } => {
                let root = pos.map(|s| position(o, &s)).transpose()?.unwrap_or_default();
                result = page(o, &root, None, offset, limit)?;
            }
            Request::Search { query, offset, limit } => {
                if query.trim().is_empty() {
                    return Err("empty_query".into());
                }
                result = page(o, &[], Some(&query.to_lowercase()), offset, limit)?;
            }
            Request::Select { pos, revision } => {
                if self.version(o) != revision {
                    return Err("stale_revision".into());
                }
                let path = position(o, &pos)?;
                if o.hoist_stack.last().is_some_and(|h| !path.starts_with(h)) {
                    return Err("outside_hoist".into());
                }
                ws.reveal_and_select(&pos);
            }
            Request::Apply { revision, edits } => {
                if self.version(o) != revision {
                    return Err("stale_revision".into());
                }
                let count = edits.len();
                let doc = ws.active_doc_mut().ok_or("wrong_outline")?;
                let changed = apply(doc, edits)?;
                result["applied"] = json!(changed);
                if changed {
                    let message = format!(
                        "AI edited {} ({count} operations). Undo with Outline > Undo.",
                        doc.display_name
                    );
                    ws.log_info(message);
                }
            }
            Request::Save { revision } => {
                if self.version(o) != revision {
                    return Err("stale_revision".into());
                }
                save(ws)?;
                result["saved"] = json!(true);
            }
        }
        let doc = ws.active_doc().ok_or("wrong_outline")?;
        let o = &doc.outline;
        let node = o.node_at(&o.selected);
        result["ok"] = json!(true);
        result["pid"] = json!(std::process::id());
        result["file"] = json!(doc.display_name);
        result["path"] = json!(o.file_path);
        result["changed"] = json!(o.changed);
        result["revision"] = json!(self.version(o));
        result["selected"] = node
            .map(|n| json!({"pos":encode_pos(&o.selected),"gnx":n.gnx,"headline":n.headline}))
            .unwrap_or_default();
        Ok(result)
    }
}

fn position(o: &Outline, pos: &str) -> Result<PosPath, String> {
    decode_pos(pos)
        .filter(|p| o.node_at(p).is_some() && encode_pos(p) == pos)
        .ok_or_else(|| "wrong_node".into())
}

fn page(
    o: &Outline,
    root: &[usize],
    query: Option<&str>,
    offset: usize,
    limit: usize,
) -> Result<Value, String> {
    if !(1..=500).contains(&limit) {
        return Err("invalid_limit".into());
    }
    let counts = o.ref_counts();
    let mut rows = Vec::new();
    let mut skip = offset;
    let mut next = None;
    for (path, gnx) in o.all_positions() {
        if !path.starts_with(root) {
            continue;
        }
        let Some(n) = o.nodes.get(&gnx) else { continue };
        if query.is_some_and(|q| !n.headline.to_lowercase().contains(q) && !n.body.to_lowercase().contains(q))
        {
            continue;
        }
        if skip > 0 {
            skip -= 1;
            continue;
        }
        if rows.len() == limit {
            next = Some(offset + limit);
            break;
        }
        rows.push(json!({"pos":encode_pos(&path),"gnx":gnx,"headline":n.headline,
            "children":n.children.len(),"clone":counts.get(&gnx).copied().unwrap_or(0)>1}));
    }
    Ok(json!({"nodes":rows,"nextOffset":next}))
}

fn text(s: String, headline: bool) -> Result<String, String> {
    if s.chars().any(
        |c| matches!(c, '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}'),
    ) || (headline && s.contains(['\n', '\r']))
    {
        return Err("invalid_text".into());
    }
    Ok(s)
}

fn apply(doc: &mut OpenDoc, edits: Vec<Edit>) -> Result<bool, String> {
    let count = edits.len();
    if !(1..=100).contains(&count) {
        return Err("invalid_batch_size".into());
    }
    // An append cannot renumber an existing position. A deletion, clone or
    // move can, so never interpret another path after one of those operations.
    let mut staged = doc.outline.clone();
    for (index, Edit { pos, gnx, action }) in edits.into_iter().enumerate() {
        let path = position(&doc.outline, &pos)?;
        if staged.gnx_at(&path) != Some(&gnx) {
            return Err("wrong_node".into());
        }
        if staged.hoist_stack.last().is_some_and(|h| !path.starts_with(h)) {
            return Err("outside_hoist".into());
        }
        match action {
            Action::Rename { headline } => staged.set_headline(&path, text(headline, true)?)?,
            Action::SetBody { body } => staged.set_body(&path, text(body, false)?)?,
            Action::Insert { headline, body } => {
                let child = staged.insert_child(&path, &text(headline, true)?)?;
                staged.set_body(&child, text(body, false)?)?;
            }
            _ if index + 1 != count => return Err("structural_edit_must_be_last".into()),
            Action::Clone {} => {
                staged.clone_node(&path)?;
            }
            Action::Delete {} => {
                staged.delete_node(&path)?;
            }
            Action::Move { direction } => {
                match direction {
                    Direction::Up => staged.move_up(&path)?,
                    Direction::Down => staged.move_down(&path)?,
                    Direction::Left => staged.move_left(&path)?,
                    Direction::Right => staged.move_right(&path)?,
                };
            }
        }
    }
    if staged.root_children == doc.outline.root_children && staged.nodes == doc.outline.nodes {
        return Ok(false);
    }
    staged.reveal_position(&staged.selected.clone());
    doc.undo.record(&doc.outline, "AI edit", None);
    doc.outline = staged;
    doc.record_visit();
    Ok(true)
}

// No script execution, arbitrary paths, Save As or external writes from the
// bridge. Outlines needing those features keep the normal interactive Save.
fn save(ws: &mut Workspace) -> Result<(), String> {
    let doc = ws.active_doc().ok_or("wrong_outline")?;
    let path = doc.outline.file_path.as_deref().ok_or("save_in_app")?;
    if doc.is_personal
        || ws.personal.matches(path)
        || !ws.personal.hooks.is_empty()
        || !hooks::collect_local(&doc.outline, path, &ws.personal.commands).is_empty()
        || !atfile::find_all_external_positions(&doc.outline).is_empty()
    {
        return Err("save_in_app".into());
    }
    let file = Path::new(path);
    let stamp = doc.file_stamps.get(file).ok_or("save_in_app")?;
    if FileStamp::of(file).as_ref() != Some(stamp) {
        return Err("disk_changed".into());
    }
    if doc.outline.changed {
        ws.save_active(None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
