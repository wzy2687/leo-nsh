//! Leo Literate Programming & External File Sync Engine (P0 complete):
//! - Ancestor `@path` inheritance (headline & body) + `~` home expansion
//! - `@ignore` subtree exclusion
//! - Directives: `@others`, `<< section >>`, `@all`, `@`/`@doc`..`@c`, `@first`, `@last`
//! - `@edit <path>`: 1-to-1 single-node external file sync
//! - `@file <path>`: Leo v5 sentinel-based write & full multi-level tree reconstruction on read
//! - `@clean <path>`: Sentinel-free write & Mulder diff-based bidirectional sync

use crate::model::{Outline, PosPath, VNode};
use similar::{ChangeTag, TextDiff};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// One expanded output line paired with its source provenance in the outline.
#[derive(Debug, Clone)]
pub struct ExpandedLine {
    pub text: String,
    pub gnx: String,
    pub source_line_idx: usize,
    pub base_indent: String,
}

fn is_section_headline(h: &str) -> bool {
    let t = h.trim();
    t.starts_with("<<") && t.ends_with(">>") && t.len() >= 4
}

fn extract_section_ref(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    if is_section_headline(trimmed) {
        let indent_len = line.len() - line.trim_start().len();
        Some((&line[..indent_len], trimmed))
    } else {
        None
    }
}

fn is_leo_directive_line(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("@language ")
        || t.starts_with("@tabwidth ")
        || t.starts_with("@pagewidth ")
        || t.starts_with("@lineending ")
        || t.starts_with("@path ")
        || t == "@nosearch"
        || t == "@nowrap"
        || t == "@wrap"
        || t == "@killcolor"
        || t == "@nocolor"
        || t == "@color"
        || t == "@ignore"
        || t == "@raw"
        || t == "@end_raw"
}

fn is_doc_start(trimmed: &str) -> Option<&str> {
    if trimmed == "@" {
        Some("")
    } else if let Some(rest) = trimmed.strip_prefix("@ ") {
        Some(rest)
    } else if trimmed == "@doc" {
        Some("")
    } else if let Some(rest) = trimmed.strip_prefix("@doc ") {
        Some(rest)
    } else {
        None
    }
}

fn is_doc_end(trimmed: &str) -> bool {
    trimmed == "@c" || trimmed == "@code" || trimmed.starts_with("@c ") || trimmed.starts_with("@code ")
}

fn comment_prefix_for_lang(lang: &str) -> &'static str {
    match lang {
        "rust" | "typescript" | "tsx" | "javascript" | "jsx" | "c" | "cpp" | "go" | "css" => "// ",
        "sql" => "-- ",
        "xml" | "html" => "<!-- ",
        _ => "# ",
    }
}

fn comment_suffix_for_lang(lang: &str) -> &'static str {
    match lang {
        "xml" | "html" => " -->",
        _ => "",
    }
}

fn format_doc_comment(indent: &str, text: &str, pre: &str, suf: &str) -> String {
    if text.is_empty() {
        format!("{indent}{}{suf}", pre.trim_end())
    } else {
        format!("{indent}{pre}{text}{suf}")
    }
}

/// Returns true if `pos` or any of its ancestors carries `@ignore` (in headline or body).
pub fn is_ignored(outline: &Outline, pos: &[usize]) -> bool {
    for depth in 1..=pos.len() {
        if let Some(node) = outline.node_at(&pos[..depth]) {
            let h = node.headline.trim();
            if h == "@ignore" || h.starts_with("@ignore ") {
                return true;
            }
            if node.body.lines().any(|l| l.trim() == "@ignore") {
                return true;
            }
        }
    }
    false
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
fn node_at_path_segments(node: &VNode) -> Vec<String> {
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
    let mut base = outline
        .file_path
        .as_deref()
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

/// Extracts `@first` and `@last` directive lines from a root node's body.
fn extract_first_last(body: &str) -> (Vec<String>, Vec<String>) {
    let mut firsts = Vec::new();
    let mut lasts = Vec::new();
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("@first ") {
            firsts.push(rest.to_string());
        } else if line == "@first" {
            firsts.push(String::new());
        } else if let Some(rest) = line.strip_prefix("@last ") {
            lasts.push(rest.to_string());
        } else if line == "@last" {
            lasts.push(String::new());
        }
    }
    (firsts, lasts)
}

/// Finds a descendant VNode matching `section_name` (e.g. `<< imports >>`) under `root_gnx`.
fn find_section_node<'a>(
    outline: &'a Outline,
    root_gnx: &str,
    section_name: &str,
    visited: &mut HashSet<String>,
) -> Option<&'a VNode> {
    if !visited.insert(root_gnx.to_string()) {
        return None;
    }
    let root = outline.nodes.get(root_gnx)?;
    for ch_gnx in &root.children {
        if let Some(ch) = outline.nodes.get(ch_gnx) {
            if ch.headline.trim() == section_name {
                return Some(ch);
            }
            if let Some(found) = find_section_node(outline, ch_gnx, section_name, visited) {
                return Some(found);
            }
        }
    }
    None
}

/// Composes a subtree cleanly (expanding `@others`, `@all`, `<< section >>`, `@`/`@doc`..`@c`, `@first`, `@last`).
pub fn expand_clean_lines(outline: &Outline, root_gnx: &str) -> Vec<ExpandedLine> {
    let lang = outline
        .find_position_of_gnx(root_gnx)
        .map(|p| outline.detect_language(&p))
        .unwrap_or_else(|| "plain".to_string());
    let pre = comment_prefix_for_lang(&lang);
    let suf = comment_suffix_for_lang(&lang);

    let (firsts, lasts) = outline
        .nodes
        .get(root_gnx)
        .map(|n| extract_first_last(&n.body))
        .unwrap_or_default();

    let mut out = Vec::new();
    for (idx, line) in firsts.into_iter().enumerate() {
        out.push(ExpandedLine {
            text: line,
            gnx: root_gnx.to_string(),
            source_line_idx: idx,
            base_indent: String::new(),
        });
    }

    let mut stack = HashSet::new();
    expand_node_clean(outline, root_gnx, "", pre, suf, &mut stack, &mut out);

    let root_lines_len = outline
        .nodes
        .get(root_gnx)
        .map(|n| n.body.lines().count())
        .unwrap_or(0);
    for line in lasts {
        out.push(ExpandedLine {
            text: line,
            gnx: root_gnx.to_string(),
            source_line_idx: root_lines_len.saturating_sub(1),
            base_indent: String::new(),
        });
    }
    out
}

pub fn compose_clean_text(outline: &Outline, root_gnx: &str) -> String {
    let lines = expand_clean_lines(outline, root_gnx);
    if lines.is_empty() {
        return String::new();
    }
    let mut s = lines
        .into_iter()
        .map(|l| l.text)
        .collect::<Vec<_>>()
        .join("\n");
    s.push('\n');
    s
}

#[allow(clippy::too_many_arguments)]
fn expand_node_clean(
    outline: &Outline,
    gnx: &str,
    indent: &str,
    pre: &str,
    suf: &str,
    active: &mut HashSet<String>,
    out: &mut Vec<ExpandedLine>,
) {
    if !active.insert(gnx.to_string()) {
        return;
    }
    let Some(node) = outline.nodes.get(gnx) else {
        active.remove(gnx);
        return;
    };

    let body_lines: Vec<&str> = if node.body.is_empty() {
        Vec::new()
    } else {
        node.body.split('\n').collect()
    };
    let effective_len = if body_lines.last() == Some(&"") {
        body_lines.len().saturating_sub(1)
    } else {
        body_lines.len()
    };

    let mut in_doc = false;

    for (idx, &raw_line) in body_lines[..effective_len].iter().enumerate() {
        let trimmed = raw_line.trim();

        // @first / @last are already hoisted to top/bottom of root
        if raw_line.starts_with("@first ")
            || raw_line == "@first"
            || raw_line.starts_with("@last ")
            || raw_line == "@last"
        {
            continue;
        }

        if in_doc {
            if is_doc_end(trimmed) {
                in_doc = false;
                continue;
            }
            out.push(ExpandedLine {
                text: format_doc_comment(indent, raw_line, pre, suf),
                gnx: gnx.to_string(),
                source_line_idx: idx,
                base_indent: indent.to_string(),
            });
            continue;
        }

        if let Some(first_doc_text) = is_doc_start(trimmed) {
            in_doc = true;
            if !first_doc_text.is_empty() {
                out.push(ExpandedLine {
                    text: format_doc_comment(indent, first_doc_text, pre, suf),
                    gnx: gnx.to_string(),
                    source_line_idx: idx,
                    base_indent: indent.to_string(),
                });
            }
            continue;
        }

        if is_doc_end(trimmed) || is_leo_directive_line(raw_line) {
            continue;
        }

        if trimmed == "@others" {
            let local_indent_len = raw_line.len() - raw_line.trim_start().len();
            let combined_indent = format!("{}{}", indent, &raw_line[..local_indent_len]);
            for ch_gnx in &node.children {
                if let Some(ch) = outline.nodes.get(ch_gnx) {
                    if !is_section_headline(&ch.headline) {
                        expand_subtree_clean(outline, ch_gnx, &combined_indent, pre, suf, false, active, out);
                    }
                }
            }
            continue;
        }

        if trimmed == "@all" {
            let local_indent_len = raw_line.len() - raw_line.trim_start().len();
            let combined_indent = format!("{}{}", indent, &raw_line[..local_indent_len]);
            for ch_gnx in &node.children {
                expand_subtree_clean(outline, ch_gnx, &combined_indent, pre, suf, true, active, out);
            }
            continue;
        }

        if let Some((local_indent, section_name)) = extract_section_ref(raw_line) {
            let mut search_vis = HashSet::new();
            if let Some(sec_node) = find_section_node(outline, gnx, section_name, &mut search_vis) {
                let sec_gnx = sec_node.gnx.clone();
                let combined_indent = format!("{}{}", indent, local_indent);
                expand_node_clean(outline, &sec_gnx, &combined_indent, pre, suf, active, out);
                continue;
            }
        }

        let text = if raw_line.is_empty() {
            String::new()
        } else {
            format!("{}{}", indent, raw_line)
        };
        out.push(ExpandedLine {
            text,
            gnx: gnx.to_string(),
            source_line_idx: idx,
            base_indent: indent.to_string(),
        });
    }

    active.remove(gnx);
}

#[allow(clippy::too_many_arguments)]
fn expand_subtree_clean(
    outline: &Outline,
    gnx: &str,
    indent: &str,
    pre: &str,
    suf: &str,
    include_sections: bool,
    active: &mut HashSet<String>,
    out: &mut Vec<ExpandedLine>,
) {
    let has_own_expander = outline
        .nodes
        .get(gnx)
        .map(|n| {
            n.body
                .lines()
                .any(|l| matches!(l.trim(), "@others" | "@all"))
        })
        .unwrap_or(false);

    expand_node_clean(outline, gnx, indent, pre, suf, active, out);

    if !has_own_expander {
        if let Some(node) = outline.nodes.get(gnx) {
            let children = node.children.clone();
            for ch_gnx in children {
                if let Some(ch) = outline.nodes.get(&ch_gnx) {
                    if include_sections || !is_section_headline(&ch.headline) {
                        expand_subtree_clean(
                            outline,
                            &ch_gnx,
                            indent,
                            pre,
                            suf,
                            include_sections,
                            active,
                            out,
                        );
                    }
                }
            }
        }
    }
}

/// Generates Leo v5 sentinel-marked output for `@file <path>`.
pub fn compose_at_file_text(outline: &Outline, root_gnx: &str, lang: &str) -> String {
    let pre = comment_prefix_for_lang(lang);
    let suf = comment_suffix_for_lang(lang);
    let (firsts, lasts) = outline
        .nodes
        .get(root_gnx)
        .map(|n| extract_first_last(&n.body))
        .unwrap_or_default();

    let mut lines = Vec::new();
    for f in &firsts {
        lines.push(f.clone());
    }
    lines.push(format!("{pre}@+leo-ver=5-thin{suf}"));
    let mut active = HashSet::new();
    emit_at_file_node(outline, root_gnx, 1, "", pre, suf, &mut active, &mut lines);
    lines.push(format!("{pre}@-leo{suf}"));
    for l in &lasts {
        lines.push(l.clone());
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn level_stars(level: usize) -> String {
    match level {
        1 => "*".to_string(),
        2 => "**".to_string(),
        n => format!("*{n}*"),
    }
}

fn parse_star_level(s: &str) -> usize {
    let trimmed = s.trim();
    if trimmed == "*" {
        return 1;
    }
    if trimmed == "**" {
        return 2;
    }
    if let Some(inner) = trimmed.strip_prefix('*').and_then(|x| x.strip_suffix('*')) {
        if let Ok(n) = inner.parse::<usize>() {
            return n.max(1);
        }
    }
    // Count leading asterisks fallback
    trimmed.chars().take_while(|&c| c == '*').count().max(1)
}

#[allow(clippy::too_many_arguments)]
fn emit_at_file_node(
    outline: &Outline,
    gnx: &str,
    level: usize,
    indent: &str,
    pre: &str,
    suf: &str,
    active: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    if !active.insert(gnx.to_string()) {
        return;
    }
    let Some(node) = outline.nodes.get(gnx) else {
        active.remove(gnx);
        return;
    };
    let stars = level_stars(level);
    out.push(format!(
        "{indent}{pre}@+node:{}:{stars} {}{suf}",
        node.gnx, node.headline
    ));

    let body_lines: Vec<&str> = if node.body.is_empty() {
        Vec::new()
    } else {
        node.body.split('\n').collect()
    };
    let effective_len = if body_lines.last() == Some(&"") {
        body_lines.len().saturating_sub(1)
    } else {
        body_lines.len()
    };

    let mut in_doc = false;

    for &raw_line in &body_lines[..effective_len] {
        let trimmed = raw_line.trim();
        if raw_line.starts_with("@first ")
            || raw_line == "@first"
            || raw_line.starts_with("@last ")
            || raw_line == "@last"
        {
            out.push(format!("{indent}{pre}@{raw_line}{suf}"));
            continue;
        }

        if in_doc {
            if is_doc_end(trimmed) {
                out.push(format!("{indent}{pre}@@c{suf}"));
                in_doc = false;
                continue;
            }
            out.push(format_doc_comment(indent, raw_line, pre, suf));
            continue;
        }

        if let Some(first_doc_text) = is_doc_start(trimmed) {
            in_doc = true;
            if first_doc_text.is_empty() {
                out.push(format!("{indent}{pre}@+at{suf}"));
            } else {
                out.push(format!("{indent}{pre}@+at {first_doc_text}{suf}"));
            }
            continue;
        }

        if trimmed == "@others" {
            let local_indent = &raw_line[..(raw_line.len() - raw_line.trim_start().len())];
            let combined = format!("{indent}{local_indent}");
            out.push(format!("{combined}{pre}@+others{suf}"));
            for ch_gnx in &node.children {
                if let Some(ch) = outline.nodes.get(ch_gnx) {
                    if !is_section_headline(&ch.headline) {
                        emit_at_file_subtree(outline, ch_gnx, level + 1, &combined, pre, suf, false, active, out);
                    }
                }
            }
            out.push(format!("{combined}{pre}@-others{suf}"));
            continue;
        }

        if trimmed == "@all" {
            let local_indent = &raw_line[..(raw_line.len() - raw_line.trim_start().len())];
            let combined = format!("{indent}{local_indent}");
            out.push(format!("{combined}{pre}@+all{suf}"));
            for ch_gnx in &node.children {
                emit_at_file_subtree(outline, ch_gnx, level + 1, &combined, pre, suf, true, active, out);
            }
            out.push(format!("{combined}{pre}@-all{suf}"));
            continue;
        }

        if let Some((local_indent, section_name)) = extract_section_ref(raw_line) {
            let mut search_vis = HashSet::new();
            if let Some(sec_node) = find_section_node(outline, gnx, section_name, &mut search_vis) {
                let sec_gnx = sec_node.gnx.clone();
                let combined = format!("{indent}{local_indent}");
                out.push(format!("{combined}{pre}@+{section_name}{suf}"));
                emit_at_file_node(outline, &sec_gnx, level + 1, &combined, pre, suf, active, out);
                out.push(format!("{combined}{pre}@-{section_name}{suf}"));
                continue;
            }
        }

        if is_leo_directive_line(raw_line) {
            out.push(format!("{indent}{pre}@{raw_line}{suf}"));
            continue;
        }

        if raw_line.is_empty() {
            out.push(String::new());
        } else {
            out.push(format!("{indent}{raw_line}"));
        }
    }

    active.remove(gnx);
}

#[allow(clippy::too_many_arguments)]
fn emit_at_file_subtree(
    outline: &Outline,
    gnx: &str,
    level: usize,
    indent: &str,
    pre: &str,
    suf: &str,
    include_sections: bool,
    active: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    let has_own_expander = outline
        .nodes
        .get(gnx)
        .map(|n| n.body.lines().any(|l| matches!(l.trim(), "@others" | "@all")))
        .unwrap_or(false);

    emit_at_file_node(outline, gnx, level, indent, pre, suf, active, out);

    if !has_own_expander {
        if let Some(node) = outline.nodes.get(gnx) {
            let children = node.children.clone();
            for ch_gnx in children {
                if let Some(ch) = outline.nodes.get(&ch_gnx) {
                    if include_sections || !is_section_headline(&ch.headline) {
                        emit_at_file_subtree(
                            outline,
                            &ch_gnx,
                            level + 1,
                            indent,
                            pre,
                            suf,
                            include_sections,
                            active,
                            out,
                        );
                    }
                }
            }
        }
    }
}

/// Parses a Leo v5 sentinel-marked `@file` text and **reconstructs the full multi-level node tree**
/// under `root_gnx` (creating missing child VNodes, updating existing VNodes & clones by `gnx`,
/// and restoring `@others`, `@all`, `<< section >>`, `@@language`, `@+at`/`@@c` directives).
pub fn sync_at_file_from_text(
    outline: &mut Outline,
    root_gnx: &str,
    content: &str,
) -> Result<usize, String> {
    struct ParsedNode {
        gnx: String,
        level: usize,
        headline: String,
        base_indent: String,
        body_lines: Vec<String>,
        children: Vec<String>,
    }

    let mut parsed_order: Vec<String> = Vec::new();
    let mut parsed_map: HashMap<String, ParsedNode> = HashMap::new();
    // Hierarchy stack of (gnx, level, base_indent) for parent-child linking by star level
    let mut tree_stack: Vec<(String, usize, String)> = Vec::new();
    // Active body-capture stack (pushes when entering @+others/@+all/@+<<, pops on @-others/@-all/@-<<)
    let mut container_stack: Vec<String> = Vec::new();
    let mut in_doc = false;
    let mut seen_leo_header = false;
    let mut first_lines_before_header: Vec<String> = Vec::new();
    let mut after_end_leo = false;
    let mut last_lines_after_end: Vec<String> = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        let indent_len = line.len() - line.trim_start().len();
        let line_indent = &line[..indent_len];

        if !seen_leo_header {
            if strip_sentinel(trimmed, "@+leo").is_some() {
                seen_leo_header = true;
            } else {
                first_lines_before_header.push(line.to_string());
            }
            continue;
        }

        if after_end_leo {
            last_lines_after_end.push(line.to_string());
            continue;
        }

        if strip_sentinel(trimmed, "@-leo").is_some() {
            after_end_leo = true;
            continue;
        }

        if let Some(rest) = strip_sentinel(trimmed, "@+node:") {
            in_doc = false;
            if let Some((raw_gnx, after_gnx)) = rest.split_once(':') {
                let gnx = raw_gnx.trim().to_string();
                let after = after_gnx.trim_start();
                let (stars_str, headline) = match after.split_once(' ') {
                    Some((st, h)) => (st, h.trim_end().to_string()),
                    None => (after, String::new()),
                };
                let level = parse_star_level(stars_str);

                // Pop tree_stack to find parent with level < current level
                while let Some((_, top_lvl, _)) = tree_stack.last() {
                    if *top_lvl >= level {
                        tree_stack.pop();
                    } else {
                        break;
                    }
                }

                // Map level-1 root sentinel onto `root_gnx` if headline matches or it's the very first node
                let effective_gnx = if parsed_order.is_empty() && level == 1 {
                    root_gnx.to_string()
                } else {
                    gnx
                };

                if let Some((parent_gnx, _, _)) = tree_stack.last() {
                    if let Some(parent) = parsed_map.get_mut(parent_gnx) {
                        if !parent.children.contains(&effective_gnx) {
                            parent.children.push(effective_gnx.clone());
                        }
                    }
                }

                if !parsed_map.contains_key(&effective_gnx) {
                    parsed_order.push(effective_gnx.clone());
                    parsed_map.insert(
                        effective_gnx.clone(),
                        ParsedNode {
                            gnx: effective_gnx.clone(),
                            level,
                            headline,
                            base_indent: line_indent.to_string(),
                            body_lines: Vec::new(),
                            children: Vec::new(),
                        },
                    );
                }

                tree_stack.push((effective_gnx, level, line_indent.to_string()));
            }
            continue;
        }

        // Determine which node owns current body line
        let current_gnx_and_indent = || -> Option<(String, String)> {
            if let Some((g, _, ind)) = tree_stack.last() {
                return Some((g.clone(), ind.clone()));
            }
            None
        };

        if strip_sentinel(trimmed, "@+others").is_some() {
            if let Some((cur_gnx, cur_ind)) = current_gnx_and_indent() {
                let rel = line_indent.strip_prefix(cur_ind.as_str()).unwrap_or("");
                if let Some(p) = parsed_map.get_mut(&cur_gnx) {
                    p.body_lines.push(format!("{rel}@others"));
                }
                container_stack.push(cur_gnx);
            }
            continue;
        }
        if strip_sentinel(trimmed, "@-others").is_some() {
            if let Some(owner) = container_stack.pop() {
                while let Some((top_g, _, _)) = tree_stack.last() {
                    if top_g == &owner {
                        break;
                    }
                    tree_stack.pop();
                }
            }
            continue;
        }
        if strip_sentinel(trimmed, "@+all").is_some() {
            if let Some((cur_gnx, cur_ind)) = current_gnx_and_indent() {
                let rel = line_indent.strip_prefix(cur_ind.as_str()).unwrap_or("");
                if let Some(p) = parsed_map.get_mut(&cur_gnx) {
                    p.body_lines.push(format!("{rel}@all"));
                }
                container_stack.push(cur_gnx);
            }
            continue;
        }
        if strip_sentinel(trimmed, "@-all").is_some() {
            if let Some(owner) = container_stack.pop() {
                while let Some((top_g, _, _)) = tree_stack.last() {
                    if top_g == &owner {
                        break;
                    }
                    tree_stack.pop();
                }
            }
            continue;
        }
        if let Some(sec) = strip_sentinel(trimmed, "@+<<") {
            let sec_name = format!("<<{}", sec.trim_end());
            if let Some((cur_gnx, cur_ind)) = current_gnx_and_indent() {
                let rel = line_indent.strip_prefix(cur_ind.as_str()).unwrap_or("");
                if let Some(p) = parsed_map.get_mut(&cur_gnx) {
                    p.body_lines.push(format!("{rel}{sec_name}"));
                }
                container_stack.push(cur_gnx);
            }
            continue;
        }
        if strip_sentinel(trimmed, "@-<<").is_some() {
            if let Some(owner) = container_stack.pop() {
                while let Some((top_g, _, _)) = tree_stack.last() {
                    if top_g == &owner {
                        break;
                    }
                    tree_stack.pop();
                }
            }
            continue;
        }
        if let Some(doc_rest) = strip_sentinel(trimmed, "@+at") {
            in_doc = true;
            if let Some((cur_gnx, _)) = current_gnx_and_indent() {
                if let Some(p) = parsed_map.get_mut(&cur_gnx) {
                    let dr = doc_rest.trim_end();
                    if dr.is_empty() {
                        p.body_lines.push("@".to_string());
                    } else {
                        p.body_lines.push(format!("@{dr}"));
                    }
                }
            }
            continue;
        }
        if strip_sentinel(trimmed, "@@c").is_some() {
            in_doc = false;
            if let Some((cur_gnx, _)) = current_gnx_and_indent() {
                if let Some(p) = parsed_map.get_mut(&cur_gnx) {
                    p.body_lines.push("@c".to_string());
                }
            }
            continue;
        }
        if let Some(dir_rest) = strip_sentinel(trimmed, "@@") {
            if let Some((cur_gnx, _)) = current_gnx_and_indent() {
                if let Some(p) = parsed_map.get_mut(&cur_gnx) {
                    p.body_lines.push(format!("@{}", dir_rest.trim_end()));
                }
            }
            continue;
        }

        if let Some((cur_gnx, cur_ind)) = current_gnx_and_indent() {
            let unindented = line.strip_prefix(cur_ind.as_str()).unwrap_or(line);
            let final_line = if in_doc {
                strip_line_comment(unindented)
            } else {
                unindented.to_string()
            };
            if let Some(p) = parsed_map.get_mut(&cur_gnx) {
                p.body_lines.push(final_line);
            }
        }
    }

    if !seen_leo_header || parsed_order.is_empty() {
        return Err("Not a valid Leo v5 @file sentinel file".to_string());
    }

    // Preserve any raw @first/@last lines if they weren't already encoded as @@first/@@last
    if let Some(root_p) = parsed_map.get_mut(root_gnx) {
        if !first_lines_before_header.is_empty()
            && !root_p.body_lines.iter().any(|l| l.starts_with("@first"))
        {
            let mut prefix: Vec<String> = first_lines_before_header
                .into_iter()
                .map(|l| if l.is_empty() { "@first".to_string() } else { format!("@first {l}") })
                .collect();
            prefix.append(&mut root_p.body_lines);
            root_p.body_lines = prefix;
        }
        if !last_lines_after_end.is_empty()
            && !root_p.body_lines.iter().any(|l| l.starts_with("@last"))
        {
            for l in last_lines_after_end {
                root_p.body_lines.push(if l.is_empty() {
                    "@last".to_string()
                } else {
                    format!("@last {l}")
                });
            }
        }
    }

    let mut updated = 0usize;
    for gnx in parsed_order {
        let Some(p) = parsed_map.remove(&gnx) else {
            continue;
        };
        let mut new_body = p.body_lines.join("\n");
        if !new_body.is_empty() {
            new_body.push('\n');
        }
        let _ = p.level;
        let _ = p.base_indent;

        if let Some(existing) = outline.nodes.get_mut(&p.gnx) {
            let mut changed = false;
            if existing.body != new_body {
                existing.body = new_body;
                changed = true;
            }
            if !p.headline.is_empty() && p.gnx != root_gnx && existing.headline != p.headline {
                existing.headline = p.headline;
                changed = true;
            }
            if existing.children != p.children {
                existing.children = p.children;
                changed = true;
            }
            if changed {
                updated += 1;
            }
        } else {
            let mut v = VNode::new(p.gnx.clone(), p.headline, new_body);
            v.children = p.children;
            outline.nodes.insert(p.gnx, v);
            updated += 1;
        }
    }

    Ok(updated)
}

fn strip_line_comment(line: &str) -> String {
    let t = line.trim_start();
    for pre in ["# ", "// ", "-- ", "<!-- "] {
        if let Some(rest) = t.strip_prefix(pre) {
            return rest.strip_suffix(" -->").unwrap_or(rest).to_string();
        }
    }
    for bare in ["#", "//", "--"] {
        if t == bare {
            return String::new();
        }
    }
    line.to_string()
}

fn strip_sentinel<'a>(trimmed: &'a str, marker: &str) -> Option<&'a str> {
    let idx = trimmed.find(marker)?;
    let prefix = trimmed[..idx].trim();
    if prefix == "#" || prefix == "//" || prefix == "--" || prefix == "<!--" {
        let mut rest = &trimmed[idx + marker.len()..];
        if let Some(stripped) = rest.strip_suffix("-->") {
            rest = stripped.trim_end();
        }
        Some(rest)
    } else {
        None
    }
}

/// Sentinel-free `@clean` bidirectional sync (Mulder diff algorithm):
/// Compares the current expanded outline lines against `disk_content` and maps modified
/// hunks back into the owning `VNode`s while keeping `@others` and `<< section >>` intact.
pub fn sync_at_clean_from_text(
    outline: &mut Outline,
    root_gnx: &str,
    disk_content: &str,
) -> Result<usize, String> {
    let old_expanded = expand_clean_lines(outline, root_gnx);
    let old_lines: Vec<String> = old_expanded.iter().map(|l| l.text.clone()).collect();
    let new_lines: Vec<String> = disk_content.lines().map(|l| l.to_string()).collect();

    if old_lines == new_lines {
        return Ok(0);
    }

    if old_expanded.is_empty() {
        if let Some(root) = outline.nodes.get_mut(root_gnx) {
            root.body = disk_content.to_string();
            return Ok(1);
        }
        return Ok(0);
    }

    let mut node_lines: HashMap<String, Vec<Option<String>>> = HashMap::new();
    let mut node_inserts_before: HashMap<(String, usize), Vec<String>> = HashMap::new();
    let mut node_inserts_end: HashMap<String, Vec<String>> = HashMap::new();

    for exp in &old_expanded {
        node_lines.entry(exp.gnx.clone()).or_insert_with(|| {
            let body = outline
                .nodes
                .get(&exp.gnx)
                .map(|n| n.body.as_str())
                .unwrap_or("");
            let mut raw: Vec<&str> = if body.is_empty() {
                Vec::new()
            } else {
                body.split('\n').collect()
            };
            if raw.last() == Some(&"") {
                raw.pop();
            }
            raw.into_iter().map(|s| Some(s.to_string())).collect()
        });
    }

    let old_refs: Vec<&str> = old_lines.iter().map(|s| s.as_str()).collect();
    let new_refs: Vec<&str> = new_lines.iter().map(|s| s.as_str()).collect();
    let diff = TextDiff::from_slices(&old_refs, &new_refs);

    let mut old_idx = 0usize;
    let mut pending_deletes: Vec<usize> = Vec::new();
    let mut pending_inserts: Vec<String> = Vec::new();

    let flush_hunk = |old_idx: usize,
                      deletes: &mut Vec<usize>,
                      inserts: &mut Vec<String>,
                      old_expanded: &[ExpandedLine],
                      node_lines: &mut HashMap<String, Vec<Option<String>>>,
                      node_inserts_before: &mut HashMap<(String, usize), Vec<String>>,
                      node_inserts_end: &mut HashMap<String, Vec<String>>| {
        if deletes.is_empty() && inserts.is_empty() {
            return;
        }
        if !deletes.is_empty() {
            let anchor = &old_expanded[deletes[0]];
            let unindented: Vec<String> = inserts
                .iter()
                .map(|s| s.strip_prefix(anchor.base_indent.as_str()).unwrap_or(s).to_string())
                .collect();
            for &d_idx in deletes.iter() {
                let exp = &old_expanded[d_idx];
                if let Some(buf) = node_lines.get_mut(&exp.gnx) {
                    if exp.source_line_idx < buf.len() {
                        buf[exp.source_line_idx] = None;
                    }
                }
            }
            if !unindented.is_empty() {
                node_inserts_before
                    .entry((anchor.gnx.clone(), anchor.source_line_idx))
                    .or_default()
                    .extend(unindented);
            }
        } else if let Some(anchor) = old_expanded.get(old_idx) {
            let unindented: Vec<String> = inserts
                .iter()
                .map(|s| s.strip_prefix(anchor.base_indent.as_str()).unwrap_or(s).to_string())
                .collect();
            node_inserts_before
                .entry((anchor.gnx.clone(), anchor.source_line_idx))
                .or_default()
                .extend(unindented);
        } else if let Some(last) = old_expanded.last() {
            let unindented: Vec<String> = inserts
                .iter()
                .map(|s| s.strip_prefix(last.base_indent.as_str()).unwrap_or(s).to_string())
                .collect();
            node_inserts_end
                .entry(last.gnx.clone())
                .or_default()
                .extend(unindented);
        }
        deletes.clear();
        inserts.clear();
    };

    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Equal => {
                flush_hunk(
                    old_idx,
                    &mut pending_deletes,
                    &mut pending_inserts,
                    &old_expanded,
                    &mut node_lines,
                    &mut node_inserts_before,
                    &mut node_inserts_end,
                );
                old_idx += 1;
            }
            ChangeTag::Delete => {
                pending_deletes.push(old_idx);
                old_idx += 1;
            }
            ChangeTag::Insert => {
                pending_inserts.push((*change.value()).to_string());
            }
        }
    }
    flush_hunk(
        old_idx,
        &mut pending_deletes,
        &mut pending_inserts,
        &old_expanded,
        &mut node_lines,
        &mut node_inserts_before,
        &mut node_inserts_end,
    );

    let mut updated_nodes = 0usize;
    for (gnx, slots) in node_lines {
        let mut rebuilt = Vec::new();
        for (i, slot) in slots.into_iter().enumerate() {
            if let Some(ins) = node_inserts_before.remove(&(gnx.clone(), i)) {
                rebuilt.extend(ins);
            }
            if let Some(line) = slot {
                rebuilt.push(line);
            }
        }
        if let Some(end_ins) = node_inserts_end.remove(&gnx) {
            rebuilt.extend(end_ins);
        }
        let mut new_body = rebuilt.join("\n");
        if !new_body.is_empty() {
            new_body.push('\n');
        }
        if let Some(node) = outline.nodes.get_mut(&gnx) {
            if node.body != new_body {
                node.body = new_body;
                updated_nodes += 1;
            }
        }
    }
    Ok(updated_nodes)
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

/// Writes an `@edit`, `@file`, or `@clean` node at `pos` to disk (respecting `@path` & `@ignore`).
pub fn write_external_node(outline: &Outline, pos: &[usize]) -> Result<PathBuf, String> {
    if is_ignored(outline, pos) {
        return Err("Node is under @ignore".to_string());
    }
    let gnx = outline.gnx_at(pos).ok_or("Invalid position")?;
    let node = outline.nodes.get(gnx).ok_or("Missing node")?;
    let (kind, rel_path) = node
        .at_file_directive()
        .ok_or("Selected node is not an @edit, @file, or @clean node")?;
    let target = resolve_external_path_for_pos(outline, pos, rel_path);
    let lang = outline.detect_language(pos);

    let content = match kind {
        "@edit" => node.body.clone(),
        "@file" => compose_at_file_text(outline, gnx, &lang),
        "@clean" => compose_clean_text(outline, gnx),
        "@auto-md" | "@auto-markdown" => crate::importer::compose_auto_markdown(outline, gnx),
        "@auto" => {
            if rel_path.ends_with(".md") || rel_path.ends_with(".markdown") {
                crate::importer::compose_auto_markdown(outline, gnx)
            } else {
                compose_clean_text(outline, gnx)
            }
        }
        _ => return Err(format!("Unsupported directive: {kind}")),
    };

    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
    }
    std::fs::write(&target, content)
        .map_err(|e| format!("Failed writing {}: {e}", target.display()))?;
    Ok(target)
}

/// Reads an `@edit`, `@file`, or `@clean` node at `pos` back from disk and syncs into the outline.
/// If `mark_dirty` is false (e.g. during initial `.leo` file open), synced nodes stay clean.
pub fn read_external_node_ex(
    outline: &mut Outline,
    pos: &[usize],
    mark_dirty: bool,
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
    let content = std::fs::read_to_string(&target)
        .map_err(|e| format!("Failed reading {}: {e}", target.display()))?;

    let updated = match kind.as_str() {
        "@edit" => {
            if let Some(node) = outline.nodes.get_mut(&gnx) {
                if node.body != content {
                    node.body = content;
                    if mark_dirty {
                        node.dirty = true;
                        outline.changed = true;
                    }
                    1
                } else {
                    0
                }
            } else {
                0
            }
        }
        "@file" => {
            let n = sync_at_file_from_text(outline, &gnx, &content)?;
            if mark_dirty && n > 0 {
                outline.changed = true;
            }
            n
        }
        "@clean" => {
            let n = sync_at_clean_from_text(outline, &gnx, &content)?;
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
