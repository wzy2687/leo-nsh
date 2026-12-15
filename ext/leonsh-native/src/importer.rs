//! Importers for `@auto` / `@auto-md` files, `import-file`, and `recursive-import`.

use crate::model::{Outline, PosPath};
use std::path::Path;

/// Imports Markdown text into nested child nodes under `root_gnx` by ATX heading level (`#`, `##`, ...).
/// Respects fenced code blocks (` ``` ` / `~~~`) so `#` comments inside code are never split.
pub fn import_markdown_into(outline: &mut Outline, root_gnx: &str, content: &str) -> usize {
    let mut preamble = Vec::new();
    // Stack of (heading_level, gnx)
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut active_gnx: Option<String> = None;
    let mut in_fence = false;
    let mut created = 0usize;

    if let Some(root) = outline.nodes.get_mut(root_gnx) {
        root.children.clear();
    }

    for line in content.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
        }

        if !in_fence {
            if let Some((level, title)) = parse_atx_heading(trimmed) {
                while let Some(&(top_lvl, _)) = stack.last() {
                    if top_lvl >= level {
                        stack.pop();
                    } else {
                        break;
                    }
                }
                let child_gnx = outline.alloc_node(title, "");
                let parent_gnx = stack
                    .last()
                    .map(|(_, g)| g.clone())
                    .unwrap_or_else(|| root_gnx.to_string());
                if let Some(parent) = outline.nodes.get_mut(&parent_gnx) {
                    parent.children.push(child_gnx.clone());
                }
                stack.push((level, child_gnx.clone()));
                active_gnx = Some(child_gnx);
                created += 1;
                continue;
            }
        }

        if let Some(ref g) = active_gnx {
            if let Some(n) = outline.nodes.get_mut(g) {
                n.body.push_str(line);
                n.body.push('\n');
            }
        } else {
            preamble.push(line);
        }
    }

    if let Some(root) = outline.nodes.get_mut(root_gnx) {
        let mut root_body = String::from("@language markdown\n");
        if !preamble.is_empty() {
            root_body.push_str(&preamble.join("\n"));
            root_body.push('\n');
        }
        root.body = root_body;
    }

    created
}

fn parse_atx_heading(trimmed: &str) -> Option<(usize, String)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim();
    if title.is_empty() {
        None
    } else {
        Some((hashes, title.to_string()))
    }
}

/// Composes an `@auto-md` subtree back into clean Markdown with `#` headings matching tree depth.
pub fn compose_auto_markdown(outline: &Outline, root_gnx: &str) -> String {
    let mut out = String::new();
    if let Some(root) = outline.nodes.get(root_gnx) {
        for line in root.body.lines() {
            if !line.trim().starts_with("@language ") && !line.trim().starts_with("@tabwidth ") {
                out.push_str(line);
                out.push('\n');
            }
        }
        let children = root.children.clone();
        for ch in children {
            emit_md_node(outline, &ch, 1, &mut out);
        }
    }
    out
}

fn emit_md_node(outline: &Outline, gnx: &str, level: usize, out: &mut String) {
    let Some(node) = outline.nodes.get(gnx) else {
        return;
    };
    let hashes = "#".repeat(level.clamp(1, 6));
    out.push_str(&format!("{hashes} {}\n", node.headline.trim()));
    if !node.body.is_empty() {
        out.push_str(&node.body);
        if !node.body.ends_with('\n') {
            out.push('\n');
        }
    }
    let children = node.children.clone();
    for ch in children {
        emit_md_node(outline, &ch, level + 1, out);
    }
}

/// Imports source code (Rust, Python, JS/TS, Go, etc.) into top-level declaration child nodes under `root_gnx`,
/// putting preamble + `@others` in `root_gnx`.
pub fn import_code_into(outline: &mut Outline, root_gnx: &str, ext: &str, content: &str) -> usize {
    if matches!(ext, "md" | "markdown") {
        return import_markdown_into(outline, root_gnx, content);
    }

    if let Some(root) = outline.nodes.get_mut(root_gnx) {
        root.children.clear();
    }

    let mut preamble: Vec<&str> = Vec::new();
    let mut sections: Vec<(String, Vec<&str>)> = Vec::new();

    for line in content.lines() {
        if let Some(decl_name) = detect_top_level_decl(ext, line) {
            sections.push((decl_name, vec![line]));
        } else if let Some((_, body)) = sections.last_mut() {
            body.push(line);
        } else {
            preamble.push(line);
        }
    }

    if sections.is_empty() {
        if let Some(root) = outline.nodes.get_mut(root_gnx) {
            root.body = content.to_string();
        }
        return 0;
    }

    let mut root_body = String::new();
    if !preamble.is_empty() {
        root_body.push_str(&preamble.join("\n"));
        root_body.push('\n');
    }
    root_body.push_str("@others\n");

    let mut child_gnxs = Vec::with_capacity(sections.len());
    for (name, lines) in sections {
        let mut body = lines.join("\n");
        body.push('\n');
        let g = outline.alloc_node(name, body);
        child_gnxs.push(g);
    }
    let count = child_gnxs.len();
    if let Some(root) = outline.nodes.get_mut(root_gnx) {
        root.body = root_body;
        root.children = child_gnxs;
    }
    count
}

fn detect_top_level_decl(ext: &str, line: &str) -> Option<String> {
    // Only split top-level (zero-indentation) declarations for clean round-trip fidelity
    if line.starts_with(' ') || line.starts_with('\t') || line.is_empty() {
        return None;
    }
    let t = line.trim();
    match ext {
        "rs" => {
            for kw in [
                "pub async fn ",
                "pub fn ",
                "async fn ",
                "fn ",
                "pub struct ",
                "struct ",
                "pub enum ",
                "enum ",
                "pub trait ",
                "trait ",
                "impl ",
                "impl<",
            ] {
                if t.starts_with(kw) {
                    return Some(t.split('{').next().unwrap_or(t).trim().chars().take(60).collect());
                }
            }
            None
        }
        "py" | "pyi" => {
            for kw in ["def ", "async def ", "class "] {
                if t.starts_with(kw) {
                    return Some(t.split(':').next().unwrap_or(t).trim().chars().take(60).collect());
                }
            }
            None
        }
        "ts" | "tsx" | "js" | "jsx" => {
            for kw in [
                "export async function ",
                "export function ",
                "async function ",
                "function ",
                "export class ",
                "class ",
                "export interface ",
                "interface ",
            ] {
                if t.starts_with(kw) {
                    return Some(t.split('{').next().unwrap_or(t).trim().chars().take(60).collect());
                }
            }
            None
        }
        "go" => {
            if t.starts_with("func ") || t.starts_with("type ") {
                return Some(t.split('{').next().unwrap_or(t).trim().chars().take(60).collect());
            }
            None
        }
        _ => None,
    }
}

/// Imports a single file from disk as a `@clean <filename>` child under `parent_pos`.
pub fn import_file(outline: &mut Outline, parent_pos: &[usize], path: &Path) -> Result<PosPath, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("imported.txt");
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    let node_pos = outline.insert_child(parent_pos, &format!("@clean {name}"))?;
    let node_gnx = outline.gnx_at(&node_pos).ok_or("Missing node")?.to_string();
    import_code_into(outline, &node_gnx, &ext, &content);
    Ok(node_pos)
}

const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".nsh",
    "__pycache__",
    ".venv",
    "venv",
    "dist",
    "build",
];

const TEXT_EXTENSIONS: &[&str] = &[
    "rs", "py", "ts", "tsx", "js", "jsx", "md", "markdown", "json", "toml", "yaml", "yml",
    "html", "css", "go", "c", "h", "cpp", "hpp", "sh", "sql", "xml", "txt",
];

/// Recursively imports a directory of source files into `@path <dir>` + `@clean <file>` nodes.
/// Returns the number of imported files.
pub fn recursive_import(outline: &mut Outline, parent_pos: &[usize], dir: &Path) -> Result<usize, String> {
    if !dir.is_dir() {
        return Err(format!("Not a directory: {}", dir.display()));
    }
    let dir_name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("imported");
    let root_pos = outline.insert_child(parent_pos, &format!("@path {}", dir.display()))?;
    let _ = dir_name;
    let mut total = 0usize;
    import_dir_recursive(outline, &root_pos, dir, &mut total)?;
    Ok(total)
}

fn import_dir_recursive(
    outline: &mut Outline,
    parent_pos: &[usize],
    dir: &Path,
    total: &mut usize,
) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("Failed reading dir {}: {e}", dir.display()))?
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        if *total >= 500 {
            break;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if IGNORED_DIRS.contains(&name) || name.starts_with('.') {
                continue;
            }
            let sub_pos = outline.insert_child(parent_pos, &format!("@path {name}"))?;
            let before = *total;
            import_dir_recursive(outline, &sub_pos, &path, total)?;
            // Prune empty subdirectories
            if *total == before {
                let _ = outline.delete_node(&sub_pos);
            }
        } else if path.is_file() {
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            if TEXT_EXTENSIONS.contains(&ext.as_str()) {
                if import_file(outline, parent_pos, &path).is_ok() {
                    *total += 1;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_and_composes_auto_markdown_hierarchy() {
        let md = "Intro line\n# Section 1\nBody 1\n## Sub 1.1\n```sh\n# not a heading\n```\n# Section 2\nBody 2\n";
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "@auto-md guide.md".into()).unwrap();
        let root_gnx = o.gnx_at(&[0]).unwrap().to_string();
        let count = import_markdown_into(&mut o, &root_gnx, md);
        assert_eq!(count, 3);
        assert_eq!(o.nodes.get(&root_gnx).unwrap().children.len(), 2);
        assert_eq!(o.node_at(&[0, 0]).unwrap().headline, "Section 1");
        assert_eq!(o.node_at(&[0, 0, 0]).unwrap().headline, "Sub 1.1");
        assert!(o.node_at(&[0, 0, 0]).unwrap().body.contains("# not a heading"));

        let composed = compose_auto_markdown(&o, &root_gnx);
        assert!(composed.contains("# Section 1\nBody 1\n## Sub 1.1\n"));
        assert!(composed.contains("# Section 2\nBody 2\n"));
    }

    #[test]
    fn imports_rust_code_into_declaration_children() {
        let rs = "use std::io;\n\npub fn alpha() {\n    println!(\"a\");\n}\n\npub struct Beta {\n    x: i32,\n}\n";
        let mut o = Outline::new_empty();
        let root_gnx = o.gnx_at(&[0]).unwrap().to_string();
        let n = import_code_into(&mut o, &root_gnx, "rs", rs);
        assert_eq!(n, 2);
        assert_eq!(o.node_at(&[0, 0]).unwrap().headline, "pub fn alpha()");
        assert_eq!(o.node_at(&[0, 1]).unwrap().headline, "pub struct Beta");
    }

    #[test]
    fn recursive_import_creates_path_and_clean_tree() {
        let dir = std::env::temp_dir().join(format!("leo_nsh_rec_imp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("README.md"), "# Hello\nWorld\n").unwrap();
        std::fs::write(dir.join("sub/lib.rs"), "pub fn hi() {}\n").unwrap();

        let mut o = Outline::new_empty();
        let count = recursive_import(&mut o, &[0], &dir).unwrap();
        assert_eq!(count, 2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
