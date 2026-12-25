//! Importers for `@auto` / `@auto-md` files, `import-file`, and `recursive-import`.

use crate::model::{Outline, PosPath};
use std::path::Path;

/// The headline of a node that stands for a heading level the file skips (Leo's
/// `Importer.create_placeholders`): `# A` then `### B` puts B under one, so that B is still at
/// depth 3 and is written with three hashes again. Such a node is not written itself.
fn placeholder_headline(level: usize) -> String {
    format!("placeholder level {level}")
}

fn is_placeholder(headline: &str) -> bool {
    headline
        .strip_prefix("placeholder level ")
        .is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
}

/// Imports Markdown text into nested child nodes under `root_gnx` by ATX heading level (`#`, `##`, ...),
/// as Leo's markdown importer does: a node's depth below the root is its heading's level.
/// Respects fenced code blocks (` ``` ` / `~~~`) so `#` comments inside code are never split.
pub fn import_markdown_into(outline: &mut Outline, root_gnx: &str, content: &str) -> usize {
    let mut preamble = Vec::new();
    // The node of each level above the line being read; the root is level 0.
    let mut stack: Vec<String> = vec![root_gnx.to_string()];
    let mut active_gnx: Option<String> = None;
    let mut in_fence = false;
    let mut created = 0usize;

    if let Some(root) = outline.nodes.get_mut(root_gnx) {
        root.children.clear();
    }
    let add_child = |outline: &mut Outline, parent: &str, headline: String| -> String {
        let child = outline.alloc_node(headline, "");
        if let Some(parent) = outline.nodes.get_mut(parent) {
            parent.children.push(child.clone());
        }
        child
    };

    for line in content.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
        }

        if !in_fence {
            // A heading starts its line (Leo's `md_hash_pattern`): indented, it is text, a line
            // of code that happens to start with a hash.
            if let Some((level, title)) = parse_atx_heading(line) {
                stack.truncate(level);
                while stack.len() < level {
                    let parent = stack[stack.len() - 1].clone();
                    let placeholder = add_child(outline, &parent, placeholder_headline(stack.len()));
                    stack.push(placeholder);
                }
                let parent = stack[stack.len() - 1].clone();
                let child_gnx = add_child(outline, &parent, title);
                stack.push(child_gnx.clone());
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

/// The level and the text of a heading line: one to six hashes at the start of the line, then
/// a blank. The text is kept as it is but for the blanks around it (also hashes that close
/// it), so that it is written back as it was.
fn parse_atx_heading(line: &str) -> Option<(usize, String)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &line[hashes..];
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim();
    if title.is_empty() {
        None
    } else {
        Some((hashes, title.to_string()))
    }
}

/// Leo's Markdown writer skips directive lines in both the root and its descendants.
fn emit_md_body(body: &str, out: &mut String) {
    for (line, literal) in crate::sentinels::body_lines(body.lines()) {
        if !crate::sentinels::is_leo_directive(line)
            && (literal || crate::sentinels::save_directive(line).is_none())
        {
            out.push_str(line);
            out.push('\n');
        }
    }
}

/// Composes an `@auto-md` subtree back into clean Markdown with `#` headings matching tree depth.
pub fn compose_auto_markdown(outline: &Outline, root_gnx: &str) -> String {
    let mut out = String::new();
    emit_md_tree(outline, root_gnx, &mut out);
    out
}

/// One-way to_md export. The root headline is metadata, so the first
/// level of children retains the same heading depth as in @auto-md.
pub(crate) fn compose_markdown_document(outline: &Outline, root_gnx: &str) -> String {
    let Some(root) = outline.nodes.get(root_gnx) else { return String::new() };
    // A JSON string is a quoted YAML scalar, including for titles like "true" or "a: b".
    let title = serde_json::to_string(&root.headline).expect("a string is valid JSON");
    let mut out = format!("---\ntitle: {title}\n---\n\n");
    emit_md_tree(outline, root_gnx, &mut out);
    out
}

fn emit_md_tree(outline: &Outline, root_gnx: &str, out: &mut String) {
    if let Some(root) = outline.nodes.get(root_gnx) {
        emit_md_body(&root.body, out);
        for ch in &root.children {
            emit_md_node(outline, ch, 1, out);
        }
    }
}

/// The Markdown of one node of an `@auto-md` tree, `level` levels below the tree's root: its
/// heading, its text and the sections below it, as they are in the file.
pub fn compose_markdown_section(outline: &Outline, gnx: &str, level: usize) -> String {
    let mut out = String::new();
    emit_md_node(outline, gnx, level.max(1), &mut out);
    out
}

fn emit_md_node(outline: &Outline, gnx: &str, level: usize, out: &mut String) {
    let Some(node) = outline.nodes.get(gnx) else {
        return;
    };
    // A placeholder stands for a level the file skips, and Leo's `!Declarations` node for the
    // text before the first heading: neither has a heading line of its own (Leo's writer).
    if !is_placeholder(&node.headline) && node.headline != "!Declarations" {
        let hashes = "#".repeat(level.clamp(1, 6));
        out.push_str(&format!("{hashes} {}\n", node.headline.trim()));
    }
    emit_md_body(&node.body, out);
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

/// Imports a single file from disk as a child under `parent_pos`, named by its file name: an
/// `@clean` node, or `@auto-md` for Markdown (its headings become nodes that hold no heading
/// line of their own, which only `@auto-md` writes back).
pub fn import_file(outline: &mut Outline, parent_pos: &[usize], path: &Path) -> Result<PosPath, String> {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("imported.txt").to_string();
    import_file_as(outline, parent_pos, path, &name)
}

/// As `import_file`, with `shown` as the path the node's headline gives: what leads from the
/// directory the node's files are in to the file, so that the node stands for that very file.
pub fn import_file_as(outline: &mut Outline, parent_pos: &[usize], path: &Path, shown: &str) -> Result<PosPath, String> {
    let content = crate::atfile::read_text(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let kind = if matches!(ext.as_str(), "md" | "markdown") { "@auto-md" } else { "@clean" };

    let node_pos = outline.insert_child(parent_pos, &format!("{kind} {shown}"))?;
    let node_gnx = outline.gnx_at(&node_pos).ok_or("Missing node")?.to_string();
    import_code_into(outline, &node_gnx, &ext, &content);
    Ok(node_pos)
}

/// The way from the directory `base` to `file`, with `/` between its parts: `sub/a.py`,
/// `../other/a.py`. `None` when there is none (another drive) or the two cannot be looked up.
pub fn relative_path(base: &Path, file: &Path) -> Option<String> {
    let base = std::fs::canonicalize(base).ok()?;
    let file = std::fs::canonicalize(file).ok()?;
    let (b, f): (Vec<_>, Vec<_>) = (base.components().collect(), file.components().collect());
    let common = b.iter().zip(&f).take_while(|(x, y)| x == y).count();
    if common == 0 {
        return None;
    }
    let mut parts: Vec<String> = vec!["..".to_string(); b.len() - common];
    parts.extend(f[common..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    Some(parts.join("/"))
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
    fn markdown_document_quotes_the_title_without_demoting_children() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "Book: \"One\" #notes".into()).unwrap();
        o.set_body(&[0], "@language md\n@on-save1 @command to_md(\"./abook.md\")".into()).unwrap();
        let first = o.insert_child(&[0], "c1").unwrap();
        o.insert_child(&first, "detail").unwrap();
        o.insert_child(&[0], "c2").unwrap();
        let root = o.gnx_at(&[0]).unwrap();
        assert_eq!(compose_markdown_document(&o, root),
            "---\ntitle: \"Book: \\\"One\\\" #notes\"\n---\n\n# c1\n## detail\n# c2\n");
        assert_eq!(compose_auto_markdown(&o, root), "# c1\n## detail\n# c2\n");
    }

    #[test]
    fn auto_markdown_filters_leo_directives_at_every_level() {
        let mut o = Outline::new_empty();
        o.set_body(&[0], "@language md\n@pagewidth 80\nIntro\n\n".into()).unwrap();
        let child = o.insert_child(&[0], "Section").unwrap();
        let body = "  @language md\n@tabwidth\t-4\nText with @wrap\n@alice\n\n";
        o.set_body(&child, body.into()).unwrap();
        let sub = o.insert_child(&child, "Nested").unwrap();
        o.set_body(&sub, "@language markdown\n@nocolor-node\n@wrap\nDetails\n@others".into()).unwrap();

        let section = "# Section\nText with @wrap\n@alice\n\n## Nested\nDetails\n";
        for headline in ["@auto-md guide.md", "@auto-markdown guide.md", "@auto guide.md"] {
            o.set_headline(&[0], headline.into()).unwrap();
            let file = crate::atfile::compose_external(&o, &[0], None).unwrap();
            assert_eq!(file.content, format!("Intro\n\n{section}"), "{headline}");
        }
        assert_eq!(compose_markdown_section(&o, o.gnx_at(&child).unwrap(), 1), section);
        assert_eq!(o.node_at(&child).unwrap().body, body);
    }

    #[test]
    fn auto_markdown_keeps_at_signs_that_are_not_leo_directives() {
        let mut o = Outline::new_empty();
        let text = "@\n@ doc\n@@language md\n@language.extra\n@wrap()\n@code-review\n@verbatim\n";
        o.set_body(&[0], text.into()).unwrap();
        assert_eq!(compose_auto_markdown(&o, o.gnx_at(&[0]).unwrap()), text);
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

    #[test]
    fn auto_markdown_writes_back_the_file_it_read() {
        // A file that starts below level 1, skips a level, has a line of code that starts with
        // a hash, a heading closed by hashes and one that only looks like one.
        let md = "Intro\n\n## Setup\n\ntext\n\n    # install\n\n#### Deep\n\nmore\n\n# Top ##\n#hashtag, not a heading\n### Third\nend\n";
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "@auto-md guide.md".into()).unwrap();
        let root = o.gnx_at(&[0]).unwrap().to_string();
        assert_eq!(import_markdown_into(&mut o, &root, md), 4);
        assert_eq!(compose_auto_markdown(&o, &root), md);

        // Each heading is as deep in the tree as its level says, under placeholders where the
        // file skips levels (as Leo imports it).
        let head = |pos: &[usize]| o.node_at(pos).unwrap().headline.clone();
        assert_eq!(head(&[0, 0]), "placeholder level 1");
        assert_eq!(head(&[0, 0, 0]), "Setup");
        assert!(o.node_at(&[0, 0, 0]).unwrap().body.contains("    # install\n"));
        assert_eq!(head(&[0, 0, 0, 0]), "placeholder level 3");
        assert_eq!(head(&[0, 0, 0, 0, 0]), "Deep");
        assert_eq!(head(&[0, 1]), "Top ##");
        assert_eq!(head(&[0, 1, 0]), "placeholder level 2");
        assert_eq!(head(&[0, 1, 0, 0]), "Third");
    }

    #[test]
    fn the_way_from_a_directory_to_a_file() {
        let dir = std::env::temp_dir().join(format!("leo_nsh_rel_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::create_dir_all(dir.join("c")).unwrap();
        std::fs::write(dir.join("a/b/x.py"), "").unwrap();
        std::fs::write(dir.join("c/y.py"), "").unwrap();
        assert_eq!(relative_path(&dir, &dir.join("a/b/x.py")).as_deref(), Some("a/b/x.py"));
        assert_eq!(relative_path(&dir.join("a/b"), &dir.join("a/b/x.py")).as_deref(), Some("x.py"));
        assert_eq!(relative_path(&dir.join("a/b"), &dir.join("c/y.py")).as_deref(), Some("../../c/y.py"));
        assert_eq!(relative_path(&dir, &dir.join("no/such.py")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
