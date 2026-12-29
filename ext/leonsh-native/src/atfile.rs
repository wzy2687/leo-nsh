//! External files of an outline: which nodes own a file, where the file is, and how the two are
//! kept the same.
//!
//! - `@file` / `@thin <path>`: the file holds Leo's sentinels and so the whole tree ([`crate::sentinels`]).
//! - `@clean <path>`: the file holds no sentinels; changes made to it outside are brought back
//!   into the nodes they belong to with Leo's update algorithm.
//! - `@nosent <path>`: written like `@clean`, never read back.
//! - `@edit <path>`: one node, one file.
//! - `@auto-md` / `@auto <path>`: the file is imported into nodes when read.
//! - `@path` in ancestors, `~`, and `@ignore` are honoured.

use crate::model::{Outline, OutlineSettings, PosPath, VNode};
use crate::sentinels::{self, FileContext};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Returns true if `pos` or any of its ancestors carries `@ignore` (in headline or body).
pub fn is_ignored(outline: &Outline, pos: &[usize]) -> bool {
    for depth in 1..=pos.len() {
        if let Some(node) = outline.node_at(&pos[..depth]) {
            if node.is_ignored() {
                return true;
            }
        }
    }
    false
}

/// The text of a file, without the byte order mark some editors put at its start (Leo takes
/// it off too: `g.stripBOM`). With the mark left in, the first line of an `@file` would not be
/// seen as the `@+leo` sentinel, and the whole file would not be read.
pub fn read_text(path: &Path) -> std::io::Result<String> {
    let text = std::fs::read_to_string(path)?;
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => text,
    })
}

/// Expands leading `~` or `~/` using `HOME` (Unix/macOS) or `USERPROFILE` (Windows).
pub fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" || trimmed.starts_with("~/") || trimmed.starts_with("~\\") {
        if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
            if trimmed == "~" {
                return PathBuf::from(home);
            }
            return PathBuf::from(home).join(&trimmed[2..]);
        }
    }
    PathBuf::from(trimmed)
}

/// Extracts `@path <dir>` from a node's headline or body lines (headline first, then body).
pub(crate) fn node_at_path_segments(node: &VNode) -> Vec<String> {
    let mut segs = Vec::new();
    let h = node.headline.trim();
    if let Some(rest) = h.strip_prefix("@path ") {
        let p = rest.trim();
        if !p.is_empty() {
            segs.push(p.to_string());
        }
    }
    for line in node.body.lines() {
        if let Some(rest) = line.trim().strip_prefix("@path ") {
            let p = rest.trim();
            if !p.is_empty() {
                segs.push(p.to_string());
            }
        }
    }
    segs
}

/// Resolves an external file path for `pos` by combining:
/// 1. The `.leo` file's parent directory (base)
/// 2. All `@path <dir>` directives along the ancestor chain down to `pos`
/// 3. The `@<file> <rel>` path itself (supporting `~` and absolute overrides at any step)
pub fn resolve_external_path_for_pos(outline: &Outline, pos: &[usize], rel: &str) -> PathBuf {
    resolve_external_path_at(outline, pos, rel, outline.file_path.as_deref())
}

/// During Save As, resolve paths against the destination before the outline is written.
pub(crate) fn resolve_external_path_at(outline: &Outline, pos: &[usize], rel: &str, target: Option<&str>) -> PathBuf {
    let mut base = target
        .and_then(|p| Path::new(p).parent())
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .unwrap_or_default();

    for depth in 1..=pos.len() {
        if let Some(node) = outline.node_at(&pos[..depth]) {
            for seg in node_at_path_segments(node) {
                let expanded = expand_tilde(&seg);
                if expanded.is_absolute() {
                    base = expanded;
                } else if base.as_os_str().is_empty() {
                    base = expanded;
                } else {
                    base = base.join(expanded);
                }
            }
        }
    }

    let final_p = expand_tilde(rel);
    if final_p.is_absolute() || base.as_os_str().is_empty() {
        final_p
    } else {
        base.join(final_p)
    }
}

/// Legacy single-arg resolver (relative to `.leo` directory, with `~` expansion).
pub fn resolve_external_path(outline: &Outline, rel: &str) -> PathBuf {
    resolve_external_path_for_pos(outline, &[], rel)
}

/// Language, comment delimiters and tab width for the file node at `pos`. Pass the outline's
/// settings when composing many files, so that they are read once.
pub fn context_for(outline: &Outline, pos: &[usize], settings: Option<&OutlineSettings>) -> FileContext {
    match settings {
        Some(s) => sentinels::file_context_with(outline, pos, s),
        None => sentinels::file_context(outline, pos),
    }
}

/// The text of the subtree of `root_gnx` as a file without sentinels: `@others`, sections and
/// doc parts expanded, directives left out. This is also how a script is put together.
pub fn compose_clean_text(outline: &Outline, root_gnx: &str) -> String {
    let pos = outline.find_position_of_gnx(root_gnx).unwrap_or_default();
    let ctx = sentinels::file_context(outline, &pos);
    sentinels::compose(outline, root_gnx, &ctx, false).public_text()
}

/// The text of the subtree of `root_gnx` as a file with Leo's sentinels. `lang` is used only
/// when the node is not in the outline's tree.
pub fn compose_at_file_text(outline: &Outline, root_gnx: &str, lang: &str) -> String {
    let ctx = match outline.find_position_of_gnx(root_gnx) {
        Some(pos) => sentinels::file_context(outline, &pos),
        None => FileContext::for_language(lang),
    };
    sentinels::compose(outline, root_gnx, &ctx, false).private_text()
}

/// Drops the nodes a read left behind and puts the selection somewhere that exists.
fn tidy(outline: &mut Outline) {
    outline.garbage_collect();
    outline.repair_positions();
}

/// Reads the text of a file with sentinels into the tree of the file node `root_gnx`.
/// Returns the number of nodes that changed.
pub fn sync_at_file_from_text(outline: &mut Outline, root_gnx: &str, content: &str) -> Result<usize, String> {
    let updated = sync_file_raw(outline, root_gnx, content)?;
    tidy(outline);
    Ok(updated)
}

fn sync_file_raw(outline: &mut Outline, root_gnx: &str, content: &str) -> Result<usize, String> {
    let parsed = sentinels::parse(content, root_gnx)?;
    let (_, updated) = sentinels::apply(outline, root_gnx, parsed);
    Ok(updated)
}

/// Brings the text of an `@clean` file, as it now is on disk, into the tree of `root_gnx`:
/// changed and added lines go to the nodes that hold the lines around them.
/// Returns the number of nodes that changed.
pub fn sync_at_clean_from_text(outline: &mut Outline, root_gnx: &str, disk_content: &str) -> Result<usize, String> {
    let pos = outline.find_position_of_gnx(root_gnx).unwrap_or_default();
    let ctx = sentinels::file_context(outline, &pos);
    let updated = sync_clean_raw(outline, root_gnx, disk_content, &ctx)?;
    tidy(outline);
    Ok(updated)
}

fn sync_clean_raw(outline: &mut Outline, root_gnx: &str, disk_content: &str, ctx: &FileContext) -> Result<usize, String> {
    let old = sentinels::compose(outline, root_gnx, ctx, true);
    let disk = disk_content.replace('\r', "");
    let disk = if disk.is_empty() || disk.ends_with('\n') { disk } else { format!("{disk}\n") };
    if old.public_text() == disk {
        return Ok(0);
    }
    if old.public_text().is_empty() {
        // A node that writes nothing yet (a new @clean node for a file that exists): as in Leo,
        // the file becomes its body. Directives already there stay, above the text.
        let node = outline.nodes.get_mut(root_gnx).ok_or("Missing node")?;
        let mut body = node.body.clone();
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        body.push_str(&disk);
        node.body = body;
        return Ok(1);
    }
    if !old.errors.is_empty() {
        // The tree does not write all of itself (an orphan node, an undefined section), so
        // reading the file back would lose what is not in it.
        return Err(format!("not updated from the file: {}", old.errors.join("; ")));
    }
    let private = sentinels::propagate(&old, &disk, ctx);
    let parsed = sentinels::parse(&private, root_gnx)?;
    let (_, updated) = sentinels::apply(outline, root_gnx, parsed);
    Ok(updated)
}

/// Returns true if the node at `pos` or any of its descendants is marked `dirty`.
pub fn is_subtree_dirty(outline: &Outline, pos: &[usize]) -> bool {
    let Some(root_gnx) = outline.gnx_at(pos) else {
        return false;
    };
    let mut stack = vec![root_gnx];
    let mut seen = HashSet::new();
    while let Some(g) = stack.pop() {
        if !seen.insert(g) {
            continue;
        }
        if let Some(n) = outline.nodes.get(g) {
            if n.dirty {
                return true;
            }
            for ch in &n.children {
                stack.push(ch.as_str());
            }
        }
    }
    false
}

/// What a file node would write: where, what, and what stands in the way.
#[derive(Debug, Clone)]
pub struct ExternalText {
    pub kind: &'static str,
    pub path: PathBuf,
    pub content: String,
    /// Problems for which the file must not be written (as in Leo): orphan nodes, undefined
    /// sections and the like. The outline itself still holds everything.
    pub errors: Vec<String>,
}

/// Composes the file of the node at `pos` without touching the disk.
pub fn compose_external(outline: &Outline, pos: &[usize], settings: Option<&OutlineSettings>) -> Result<ExternalText, String> {
    if is_ignored(outline, pos) {
        return Err("Node is under @ignore".to_string());
    }
    let gnx = outline.gnx_at(pos).ok_or("Invalid position")?;
    let node = outline.nodes.get(gnx).ok_or("Missing node")?;
    let (kind, rel_path) = node
        .at_file_directive()
        .ok_or("Selected node does not own an external file")?;
    let path = resolve_external_path_for_pos(outline, pos, rel_path);
    let is_markdown = matches!(kind, "@auto-md" | "@auto-markdown")
        || (kind == "@auto" && (rel_path.ends_with(".md") || rel_path.ends_with(".markdown")));
    let (content, errors) = match kind {
        "@edit" => {
            // As in Leo: the directives of an @edit node (the @language line put there when the
            // file was read, say) are not part of the file.
            let text: String = node
                .body
                .split_inclusive('\n')
                .filter(|l| !sentinels::is_directive_line(l))
                .collect();
            let errors = if node.children.is_empty() {
                Vec::new()
            } else {
                vec!["@edit nodes must not have children (use @clean or @file)".to_string()]
            };
            (text, errors)
        }
        _ if is_markdown => (crate::importer::compose_auto_markdown(outline, gnx), Vec::new()),
        "@file" | "@thin" => {
            let c = sentinels::compose(outline, gnx, &context_for(outline, pos, settings), true);
            (c.private_text(), c.errors)
        }
        "@clean" | "@nosent" => {
            let c = sentinels::compose(outline, gnx, &context_for(outline, pos, settings), true);
            (c.public_text(), c.errors)
        }
        "@auto" => {
            let c = sentinels::compose(outline, gnx, &context_for(outline, pos, settings), false);
            (c.public_text(), Vec::new())
        }
        _ => return Err(format!("Unsupported directive: {kind}")),
    };
    Ok(ExternalText { kind, path, content, errors })
}

/// Writes already composed text. Returns false, and leaves the file alone, when the file
/// already holds exactly this text.
pub fn write_composed(ext: &ExternalText) -> Result<bool, String> {
    if !ext.errors.is_empty() {
        return Err(format!("not written: {}: {}", ext.path.display(), ext.errors.join("; ")));
    }
    if let Ok(existing) = std::fs::read(&ext.path) {
        if existing == ext.content.as_bytes() {
            return Ok(false);
        }
    }
    if let Some(parent) = ext.path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
    }
    std::fs::write(&ext.path, &ext.content)
        .map_err(|e| format!("Failed writing {}: {e}", ext.path.display()))?;
    Ok(true)
}

/// Writes the file of the node at `pos` (respecting `@path` and `@ignore`). The file is left
/// alone when it already holds the same text, and not written at all when the tree has errors.
pub fn write_external_node(outline: &Outline, pos: &[usize]) -> Result<PathBuf, String> {
    let ext = compose_external(outline, pos, None)?;
    write_composed(&ext)?;
    Ok(ext.path)
}

/// Reads an `@edit`, `@file`, or `@clean` node at `pos` back from disk and syncs into the outline.
/// If `mark_dirty` is false (e.g. during initial `.leo` file open), synced nodes stay clean.
pub fn read_external_node_ex(
    outline: &mut Outline,
    pos: &[usize],
    mark_dirty: bool,
) -> Result<(PathBuf, usize), String> {
    let done = read_external_node_deferred(outline, pos, mark_dirty, None);
    tidy(outline);
    done
}

/// As [`read_external_node_ex`], for reading many files: the nodes the files no longer have
/// are left in place, so call `Outline::garbage_collect` and `Outline::repair_positions` when
/// all are read. Pass the outline's settings so that they are read once.
pub fn read_external_node_deferred(
    outline: &mut Outline,
    pos: &[usize],
    mark_dirty: bool,
    settings: Option<&OutlineSettings>,
) -> Result<(PathBuf, usize), String> {
    import_external(outline, pos, mark_dirty, settings, None)
}

/// Sync may supply a verified in-memory group member. Never open a path
/// from a downloaded outline while preparing or validating a group.
pub(crate) fn import_external(
    outline: &mut Outline,
    pos: &[usize],
    mark_dirty: bool,
    settings: Option<&OutlineSettings>,
    staged: Option<&str>,
) -> Result<(PathBuf, usize), String> {
    if is_ignored(outline, pos) {
        return Err("Node is under @ignore".to_string());
    }
    let gnx = outline.gnx_at(pos).ok_or("Invalid position")?.to_string();
    let (kind, rel_path) = {
        let node = outline.nodes.get(&gnx).ok_or("Missing node")?;
        let (k, p) = node
            .at_file_directive()
            .ok_or("Selected node is not an @edit, @file, or @clean node")?;
        (k.to_string(), p.to_string())
    };
    let target = resolve_external_path_for_pos(outline, pos, &rel_path);
    if kind == "@nosent" {
        return Ok((target, 0)); // Written, never read.
    }
    let content = match staged {
        Some(s) => s.trim_start_matches('\u{feff}').to_owned(),
        None => read_text(&target).map_err(|e| format!("Failed reading {}: {e}", target.display()))?,
    };

    // Reimporting unchanged @auto trees would discard saved GNXs, clones and
    // local directives. Still split a flat source file on its first import.
    let markdown = matches!(kind.as_str(), "@auto-md" | "@auto-markdown")
        || (kind == "@auto" && matches!(target.extension().and_then(|s| s.to_str()), Some("md" | "markdown")));
    let has_auto_tree = kind == "@auto" && !outline.nodes[&gnx].children.is_empty();
    if !mark_dirty && (markdown || has_auto_tree)
        && compose_external(outline, pos, settings)?.content == content.replace('\r', "")
    {
        return Ok((target, 0));
    }

    let updated = match kind.as_str() {
        "@edit" => {
            // As in Leo: the body is the file, under a line saying how to colour it.
            let ext = target.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            let head = match ext.as_str() {
                "html" | "htm" => "@language html\n".to_string(),
                "txt" | "text" => "@nocolor\n".to_string(),
                _ => match crate::langs::language_for_extension(&ext) {
                    Some(lang) if lang != "unknown_language" => format!("@language {lang}\n"),
                    _ => "@nocolor\n".to_string(),
                },
            };
            let new_body = format!("{head}{}", content.replace('\r', ""));
            match outline.nodes.get_mut(&gnx) {
                Some(node) if node.body != new_body => {
                    node.body = new_body;
                    if mark_dirty {
                        node.dirty = true;
                        outline.changed = true;
                    }
                    1
                }
                _ => 0,
            }
        }
        "@file" | "@thin" => {
            let parsed = sentinels::parse(&content, &gnx)?;
            if staged.is_some() && (parsed.file_root_gnx != gnx || !parsed.warnings.is_empty()) {
                return Err("External sentinels are ambiguous or do not match the outline GNX".into());
            }
            let (_, n) = sentinels::apply(outline, &gnx, parsed);
            if mark_dirty && n > 0 {
                outline.changed = true;
            }
            n
        }
        "@clean" => {
            let ctx = context_for(outline, pos, settings);
            let n = sync_clean_raw(outline, &gnx, &content, &ctx)?;
            if mark_dirty && n > 0 {
                if let Some(node) = outline.nodes.get_mut(&gnx) {
                    node.dirty = true;
                }
                outline.changed = true;
            }
            n
        }
        "@auto-md" | "@auto-markdown" => {
            let n = crate::importer::import_markdown_into(outline, &gnx, &content);
            if mark_dirty {
                outline.changed = true;
            }
            n.max(1)
        }
        "@auto" => {
            let ext = target
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            let n = crate::importer::import_code_into(outline, &gnx, &ext, &content);
            if mark_dirty {
                outline.changed = true;
            }
            n.max(1)
        }
        _ => return Err(format!("Unsupported directive: {kind}")),
    };
    Ok((target, updated))
}

pub fn read_external_node(outline: &mut Outline, pos: &[usize]) -> Result<(PathBuf, usize), String> {
    read_external_node_ex(outline, pos, true)
}

/// Finds all non-ignored `@edit` / `@file` / `@clean` positions in the outline.
pub fn find_all_external_positions(outline: &Outline) -> Vec<PosPath> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (path, gnx) in outline.all_positions() {
        if let Some(node) = outline.nodes.get(&gnx) {
            if node.at_file_directive().is_some() && !is_ignored(outline, &path) && seen.insert(gnx) {
                out.push(path);
            }
        }
    }
    out
}

/// Returns `(pos, resolved_path)` for every non-ignored `@edit` / `@file` / `@clean` node.
pub fn external_file_targets(outline: &Outline) -> Vec<(PosPath, PathBuf)> {
    let mut out = Vec::new();
    for pos in find_all_external_positions(outline) {
        if let Some(node) = outline.node_at(&pos) {
            if let Some((_, rel)) = node.at_file_directive() {
                let resolved = resolve_external_path_for_pos(outline, &pos, rel);
                out.push((pos, resolved));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_clean_node_takes_an_existing_file_as_its_body() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "@clean x.py".into()).unwrap();
        o.set_body(&[0], "@language python".into()).unwrap();
        let root = o.gnx_at(&[0]).unwrap().to_string();
        let n = sync_at_clean_from_text(&mut o, &root, "import os\nprint(os.name)").unwrap();
        assert_eq!(n, 1);
        assert_eq!(o.node_at(&[0]).unwrap().body, "@language python\nimport os\nprint(os.name)\n");
        // And it writes the file back as it was.
        assert_eq!(compose_clean_text(&o, &root), "import os\nprint(os.name)\n");
        assert_eq!(sync_at_clean_from_text(&mut o, &root, "import os\nprint(os.name)\n").unwrap(), 0);
    }

    #[test]
    fn expands_sections_and_others_cleanly() {
        let o = Outline::new_starter();
        let file_gnx = o.gnx_at(&[1, 0]).unwrap();
        let text = compose_clean_text(&o, file_gnx);
        assert!(text.contains("use std::collections::HashMap;"));
        assert!(text.contains("fn greet(name: &str)"));
        assert!(text.contains("fn main()"));
        assert!(!text.contains("@language"));
        assert!(!text.contains("@others"));
        assert!(!text.contains("<< imports >>"));
    }

    #[test]
    fn supports_doc_parts_first_last_and_at_all() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "@clean hello.py".into()).unwrap();
        o.set_body(
            &[0],
            "@first #!/usr/bin/env python3\n@language python\n@\nModule docs line 1\nline 2\n@c\n@all\n@last # EOF\n"
                .into(),
        )
        .unwrap();
        let c1 = o.insert_child(&[0], "<< sec >>").unwrap();
        o.set_body(&c1, "X = 42\n".into()).unwrap();

        let root_gnx = o.gnx_at(&[0]).unwrap();
        let text = compose_clean_text(&o, root_gnx);
        assert!(text.starts_with("#!/usr/bin/env python3\n"));
        assert!(text.contains("# Module docs line 1\n# line 2\n"));
        assert!(text.contains("X = 42\n"));
        assert!(text.ends_with("# EOF\n"));
    }

    #[test]
    fn resolves_nested_at_path_and_respects_at_ignore() {
        let mut o = Outline::new_empty();
        o.file_path = Some("/tmp/proj/app.leo".to_string());
        o.set_headline(&[0], "@path src".into()).unwrap();
        let sub = o.insert_child(&[0], "core").unwrap();
        o.set_body(&sub, "@path core/utils\n".into()).unwrap();
        let f = o.insert_child(&sub, "@clean helper.rs").unwrap();

        let resolved = resolve_external_path_for_pos(&o, &f, "helper.rs");
        assert_eq!(resolved, PathBuf::from("/tmp/proj/src/core/utils/helper.rs"));
        assert!(!is_ignored(&o, &f));

        // Adding @ignore on ancestor excludes the subtree
        o.set_body(&sub, "@path core/utils\n@ignore\n".into()).unwrap();
        assert!(is_ignored(&o, &f));
        assert!(find_all_external_positions(&o).is_empty());
    }

    #[test]
    fn at_clean_bidirectional_sync_updates_child_node() {
        let mut o = Outline::new_starter();
        let file_gnx = o.gnx_at(&[1, 0]).unwrap().to_string();
        let fn_gnx = o.gnx_at(&[1, 0, 1]).unwrap().to_string();

        let generated = compose_clean_text(&o, &file_gnx);
        let edited_on_disk = generated.replace("Hello from {}!", "Welcome to {}!");

        let updated = sync_at_clean_from_text(&mut o, &file_gnx, &edited_on_disk).unwrap();
        assert_eq!(updated, 1);
        assert!(o.nodes.get(&fn_gnx).unwrap().body.contains("Welcome to {}!"));
        assert!(o.nodes.get(&file_gnx).unwrap().body.contains("@others"));
        assert!(o.nodes.get(&file_gnx).unwrap().body.contains("<< imports >>"));
    }

    #[test]
    fn at_file_reconstructs_full_child_tree_from_sentinels() {
        let orig = Outline::new_starter();
        let orig_file_gnx = orig.gnx_at(&[1, 0]).unwrap();
        let sentineled = compose_at_file_text(&orig, orig_file_gnx, "rust");

        // Fresh outline with ONLY the empty root @file node (just like a thin .leo XML!)
        let mut thin = Outline::new_empty();
        thin.set_headline(&[0], "@file demo_app.rs".into()).unwrap();
        let thin_root = thin.gnx_at(&[0]).unwrap().to_string();

        let updated = sync_at_file_from_text(&mut thin, &thin_root, &sentineled).unwrap();
        assert!(updated >= 3);
        // As in Leo, the file node takes the gnx its file gives it.
        let thin_root = thin.gnx_at(&[0]).unwrap().to_string();
        assert_eq!(thin_root, orig_file_gnx);
        let root_node = thin.nodes.get(&thin_root).unwrap();
        assert_eq!(root_node.children.len(), 2);
        let child0 = thin.nodes.get(&root_node.children[0]).unwrap();
        let child1 = thin.nodes.get(&root_node.children[1]).unwrap();
        assert_eq!(child0.headline, "<< imports >>");
        assert_eq!(child1.headline, "fn greet");
        assert!(child1.body.contains("Hello from {}!"));
    }

    #[test]
    fn at_file_reads_real_leo_source_file() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../leo-editor/leo/core/leoVersion.py");
        if !path.exists() {
            return;
        }
        let content = std::fs::read_to_string(&path).unwrap();
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "@file leoVersion.py".into()).unwrap();
        let root_gnx = o.gnx_at(&[0]).unwrap().to_string();
        let count = sync_at_file_from_text(&mut o, &root_gnx, &content).unwrap();
        assert!(count >= 1);
    }
}
