//! Global search, Nav quick-search/lists, step-by-step Outline Find/Replace, and Clone-Find.

use crate::model::{encode_pos, Outline, PosPath};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchOptions {
    pub query: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub whole_word: bool,
    #[serde(default)]
    pub regexp: bool,
    #[serde(default = "default_true")]
    pub search_headline: bool,
    #[serde(default = "default_true")]
    pub search_body: bool,
    /// 0 = Entire outline, 1 = Subtree only, 2 = Node only
    #[serde(default)]
    pub scope: u8,
    #[serde(default)]
    pub mark_finds: bool,
    #[serde(default)]
    pub mark_changes: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub pos_id: String,
    pub gnx: String,
    pub headline: String,
    pub in_headline: bool,
    pub line: usize,
    pub column: usize,
    pub len: usize,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavEntryDto {
    pub key: String,
    /// "parent" | "headline" | "body" | "generic"
    pub kind: String,
    pub text: String,
    pub pos_id: String,
    pub gnx: String,
    pub line: usize,
    pub column: usize,
    pub len: usize,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn build_matcher(opts: &SearchOptions) -> Option<Regex> {
    if opts.query.is_empty() {
        return None;
    }
    let mut pat = if opts.regexp {
        opts.query.clone()
    } else {
        regex::escape(&opts.query)
    };
    if opts.whole_word {
        pat = format!(r"\b(?:{pat})\b");
    }
    RegexBuilder::new(&pat)
        .case_insensitive(!opts.case_sensitive)
        .build()
        .ok()
}

fn find_match_with_regex(re: &Regex, line: &str) -> Option<(usize, usize)> {
    let m = re.find(line)?;
    let col = line[..m.start()].chars().count();
    let len = m.as_str().chars().count();
    Some((col, len))
}

fn find_match_in_line(line: &str, query: &str, case_sensitive: bool, whole_word: bool) -> Option<(usize, usize)> {
    if query.is_empty() {
        return None;
    }
    let hay = if case_sensitive {
        line.to_string()
    } else {
        line.to_lowercase()
    };
    let needle = if case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };

    let mut search_from = 0usize;
    while search_from <= hay.len() {
        let rel = hay[search_from..].find(&needle)?;
        let byte_start = search_from + rel;
        let byte_end = byte_start + needle.len();
        if !whole_word {
            let col = hay[..byte_start].chars().count();
            return Some((col, query.chars().count()));
        }
        let before_ok = hay[..byte_start]
            .chars()
            .next_back()
            .map(|c| !is_word_char(c))
            .unwrap_or(true);
        let after_ok = hay[byte_end..]
            .chars()
            .next()
            .map(|c| !is_word_char(c))
            .unwrap_or(true);
        if before_ok && after_ok {
            let col = hay[..byte_start].chars().count();
            return Some((col, query.chars().count()));
        }
        search_from = byte_start + needle.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    None
}

fn scoped_positions(outline: &Outline, scope: u8) -> Vec<(PosPath, String)> {
    let all = outline.all_positions();
    match scope {
        1 => {
            // Subtree of selected node
            let sel = &outline.selected;
            all.into_iter()
                .filter(|(p, _)| p.len() >= sel.len() && &p[..sel.len()] == sel.as_slice())
                .collect()
        }
        2 => {
            // Current node only
            let sel = &outline.selected;
            all.into_iter().filter(|(p, _)| p == sel).collect()
        }
        _ => all,
    }
}

/// Searches positions within scope and returns all matching hits.
pub fn search_all(outline: &Outline, opts: &SearchOptions) -> Vec<SearchHit> {
    let Some(re) = build_matcher(opts) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for (path, gnx) in scoped_positions(outline, opts.scope) {
        let Some(node) = outline.nodes.get(&gnx) else {
            continue;
        };
        let pos_id = encode_pos(&path);
        if opts.search_headline {
            if let Some((col, len)) = find_match_with_regex(&re, &node.headline) {
                hits.push(SearchHit {
                    pos_id: pos_id.clone(),
                    gnx: gnx.clone(),
                    headline: node.headline.clone(),
                    in_headline: true,
                    line: 0,
                    column: col,
                    len,
                    snippet: node.headline.clone(),
                });
            }
        }
        if opts.search_body {
            for (idx, line) in node.body.lines().enumerate() {
                if let Some((col, len)) = find_match_with_regex(&re, line) {
                    hits.push(SearchHit {
                        pos_id: pos_id.clone(),
                        gnx: gnx.clone(),
                        headline: node.headline.clone(),
                        in_headline: false,
                        line: idx + 1,
                        column: col,
                        len,
                        snippet: line.trim().chars().take(120).collect(),
                    });
                }
            }
        }
    }
    hits
}

/// Steps to the next or previous match in the outline relative to the current selection.
pub fn find_step(
    outline: &mut Outline,
    opts: &SearchOptions,
    forward: bool,
    last_hit_key: Option<&str>,
) -> Option<SearchHit> {
    let hits = search_all(outline, opts);
    if hits.is_empty() {
        return None;
    }

    let cur_pos = encode_pos(&outline.selected);
    let hit_key = |h: &SearchHit| format!("{}:{}:{}", h.pos_id, h.line, h.column);

    let chosen_idx = if let Some(prev_key) = last_hit_key {
        if let Some(idx) = hits.iter().position(|h| hit_key(h) == prev_key) {
            if forward {
                (idx + 1) % hits.len()
            } else {
                (idx + hits.len() - 1) % hits.len()
            }
        } else if forward {
            0
        } else {
            hits.len() - 1
        }
    } else if let Some(idx) = hits.iter().position(|h| h.pos_id == cur_pos) {
        idx
    } else if forward {
        0
    } else {
        hits.len() - 1
    };

    let hit = hits[chosen_idx].clone();
    if let Some(path) = crate::model::decode_pos(&hit.pos_id) {
        outline.reveal_position(&path);
        outline.selected = path;
    }
    if opts.mark_finds {
        if let Some(n) = outline.nodes.get_mut(&hit.gnx) {
            n.marked = true;
        }
    }
    Some(hit)
}

/// Replaces the first match in the currently selected node (headline or body) and returns true if changed.
pub fn replace_one_in_selected(
    outline: &mut Outline,
    opts: &SearchOptions,
    replacement: &str,
) -> bool {
    let Some(re) = build_matcher(opts) else {
        return false;
    };
    let Some(gnx) = outline.gnx_at(&outline.selected).map(|s| s.to_string()) else {
        return false;
    };
    let Some(node) = outline.nodes.get_mut(&gnx) else {
        return false;
    };
    if opts.search_headline && re.is_match(&node.headline) {
        let new_h = if opts.regexp {
            re.replace(&node.headline, replacement).into_owned()
        } else {
            re.replace(&node.headline, regex::NoExpand(replacement)).into_owned()
        };
        node.headline = new_h;
        node.dirty = true;
        if opts.mark_changes {
            node.marked = true;
        }
        outline.changed = true;
        return true;
    }
    if opts.search_body && re.is_match(&node.body) {
        let new_b = if opts.regexp {
            re.replace(&node.body, replacement).into_owned()
        } else {
            re.replace(&node.body, regex::NoExpand(replacement)).into_owned()
        };
        node.body = new_b;
        node.dirty = true;
        if opts.mark_changes {
            node.marked = true;
        }
        outline.changed = true;
        return true;
    }
    false
}

/// Replaces all occurrences across unique VNodes in scope (clones are never double-replaced).
pub fn replace_all(outline: &mut Outline, opts: &SearchOptions, replacement: &str) -> usize {
    let Some(re) = build_matcher(opts) else {
        return 0;
    };
    let mut seen = HashSet::new();
    let target_gnxs: Vec<String> = scoped_positions(outline, opts.scope)
        .into_iter()
        .map(|(_, g)| g)
        .filter(|g| seen.insert(g.clone()))
        .collect();

    let mut total = 0usize;
    for gnx in target_gnxs {
        if let Some(node) = outline.nodes.get_mut(&gnx) {
            let mut node_changed = false;
            if opts.search_headline {
                let n = re.find_iter(&node.headline).count();
                if n > 0 {
                    node.headline = if opts.regexp {
                        re.replace_all(&node.headline, replacement).into_owned()
                    } else {
                        re.replace_all(&node.headline, regex::NoExpand(replacement)).into_owned()
                    };
                    total += n;
                    node_changed = true;
                }
            }
            if opts.search_body {
                let n = re.find_iter(&node.body).count();
                if n > 0 {
                    node.body = if opts.regexp {
                        re.replace_all(&node.body, replacement).into_owned()
                    } else {
                        re.replace_all(&node.body, regex::NoExpand(replacement)).into_owned()
                    };
                    total += n;
                    node_changed = true;
                }
            }
            if node_changed {
                node.dirty = true;
                if opts.mark_changes {
                    node.marked = true;
                }
                outline.changed = true;
            }
        }
    }
    total
}

/// Nav tab quick search: searches headlines (and optionally bodies) grouped nicely with parent headers.
pub fn nav_search(
    outline: &Outline,
    query: &str,
    include_bodies: bool,
    scope: u8,
) -> Vec<NavEntryDto> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seq = 0usize;
    for (path, gnx) in scoped_positions(outline, scope) {
        let Some(node) = outline.nodes.get(&gnx) else {
            continue;
        };
        let pos_id = encode_pos(&path);
        let head_match = find_match_in_line(&node.headline, q, false, false);
        let mut body_matches = Vec::new();
        if include_bodies {
            for (idx, line) in node.body.lines().enumerate() {
                if let Some((col, len)) = find_match_in_line(line, q, false, false) {
                    body_matches.push((idx + 1, col, len, line.trim().chars().take(120).collect::<String>()));
                    if body_matches.len() >= 10 {
                        break;
                    }
                }
            }
        }
        if head_match.is_some() || !body_matches.is_empty() {
            seq += 1;
            out.push(NavEntryDto {
                key: format!("h-{seq}-{pos_id}"),
                kind: "headline".to_string(),
                text: node.headline.clone(),
                pos_id: pos_id.clone(),
                gnx: gnx.clone(),
                line: 0,
                column: head_match.map(|(c, _)| c).unwrap_or(0),
                len: head_match.map(|(_, l)| l).unwrap_or(0),
            });
            for (line_no, col, len, snippet) in body_matches {
                seq += 1;
                out.push(NavEntryDto {
                    key: format!("b-{seq}-{pos_id}-{line_no}"),
                    kind: "body".to_string(),
                    text: snippet,
                    pos_id: pos_id.clone(),
                    gnx: gnx.clone(),
                    line: line_no,
                    column: col,
                    len,
                });
            }
        }
        if out.len() >= 300 {
            break;
        }
    }
    out
}

/// Nav quick lists: `"marked"`, `"changed"`, or `"history"`.
pub fn nav_quick_list(outline: &Outline, kind: &str, history: &[String]) -> Vec<NavEntryDto> {
    let mut out = Vec::new();
    match kind {
        "marked" | "changed" => {
            let mut seen = HashSet::new();
            for (path, gnx) in outline.all_positions() {
                if !seen.insert(gnx.clone()) {
                    continue;
                }
                if let Some(n) = outline.nodes.get(&gnx) {
                    let keep = if kind == "marked" { n.marked } else { n.dirty };
                    if keep {
                        let pos_id = encode_pos(&path);
                        out.push(NavEntryDto {
                            key: format!("q-{kind}-{pos_id}"),
                            kind: "headline".to_string(),
                            text: n.headline.clone(),
                            pos_id,
                            gnx,
                            line: 0,
                            column: 0,
                            len: 0,
                        });
                    }
                }
            }
        }
        "history" => {
            for (i, gnx) in history.iter().rev().enumerate() {
                if let Some(n) = outline.nodes.get(gnx) {
                    if let Some(path) = outline.find_position_of_gnx(gnx) {
                        let pos_id = encode_pos(&path);
                        out.push(NavEntryDto {
                            key: format!("hist-{i}-{pos_id}"),
                            kind: "headline".to_string(),
                            text: n.headline.clone(),
                            pos_id,
                            gnx: gnx.clone(),
                            line: 0,
                            column: 0,
                            len: 0,
                        });
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// Leo's signature Clone-Find: gathers all unique matching nodes as live Clones under a
/// new top-level `Found: <query>` organizer node.
pub fn clone_find_all(outline: &mut Outline, opts: &SearchOptions) -> Result<(PosPath, usize), String> {
    if opts.query.is_empty() {
        return Err("Search query is empty".to_string());
    }
    let hits = search_all(outline, opts);
    let mut seen = HashSet::new();
    let mut matched_gnxs = Vec::new();
    for hit in hits {
        if seen.insert(hit.gnx.clone()) {
            matched_gnxs.push(hit.gnx);
        }
    }
    let count = matched_gnxs.len();
    if count == 0 {
        return Err(format!("No matches found for '{}'", opts.query));
    }

    let summary = format!(
        "Clone-Find results for {:?}: {} unique node(s).\n\
         All children below are live Clones — editing them updates the originals in place.\n",
        opts.query, count
    );
    let organizer_gnx = outline.alloc_node(format!("Found: {} ({})", opts.query, count), summary);
    if let Some(org) = outline.nodes.get_mut(&organizer_gnx) {
        org.children = matched_gnxs;
        org.dirty = true;
    }
    let idx = outline.root_children.len();
    outline.root_children.push(organizer_gnx.clone());
    outline.expanded_gnxs.insert(organizer_gnx);
    let pos = vec![idx];
    outline.selected = pos.clone();
    outline.changed = true;
    Ok((pos, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_find_gathers_live_clones_and_edits_propagate() {
        let mut o = Outline::new_starter();
        let opts = SearchOptions {
            query: "greet".into(),
            case_sensitive: false,
            whole_word: false,
            regexp: false,
            search_headline: true,
            search_body: true,
            scope: 0,
            mark_finds: false,
            mark_changes: false,
        };
        let (found_pos, count) = clone_find_all(&mut o, &opts).unwrap();
        assert!(count >= 2);
        let first_clone_pos = vec![found_pos[0], 0];
        let gnx = o.gnx_at(&first_clone_pos).unwrap().to_string();
        assert!(o.is_clone(&gnx));

        o.set_body(&first_clone_pos, "edited via clone-find".into()).unwrap();
        assert_eq!(o.nodes.get(&gnx).unwrap().body, "edited via clone-find");
    }

    #[test]
    fn replace_all_does_not_double_replace_clones() {
        let mut o = Outline::new_empty();
        o.set_body(&[0], "foo bar foo".into()).unwrap();
        o.clone_node(&[0]).unwrap();
        let opts = SearchOptions {
            query: "foo".into(),
            case_sensitive: true,
            whole_word: true,
            regexp: false,
            search_headline: false,
            search_body: true,
            scope: 0,
            mark_finds: false,
            mark_changes: true,
        };
        let n = replace_all(&mut o, &opts, "baz");
        assert_eq!(n, 2);
        assert_eq!(o.node_at(&[0]).unwrap().body, "baz bar baz");
        assert_eq!(o.node_at(&[1]).unwrap().body, "baz bar baz");
        assert!(o.node_at(&[0]).unwrap().marked);
    }

    #[test]
    fn nav_search_finds_headlines_and_bodies() {
        let o = Outline::new_starter();
        let head_only = nav_search(&o, "demo", false, 0);
        assert!(!head_only.is_empty());
        assert!(head_only.iter().all(|e| e.kind == "headline"));

        let with_bodies = nav_search(&o, "greet", true, 0);
        assert!(with_bodies.iter().any(|e| e.kind == "body"));
    }

    #[test]
    fn regexp_search_and_capture_group_replace() {
        let mut o = Outline::new_empty();
        o.set_body(&[0], "item_12 and item_34".into()).unwrap();
        let opts = SearchOptions {
            query: r"item_(\d+)".into(),
            case_sensitive: true,
            whole_word: false,
            regexp: true,
            search_headline: false,
            search_body: true,
            scope: 0,
            mark_finds: false,
            mark_changes: false,
        };
        let hits = search_all(&o, &opts);
        assert_eq!(hits.len(), 1);
        let n = replace_all(&mut o, &opts, "id-$1");
        assert_eq!(n, 2);
        assert_eq!(o.node_at(&[0]).unwrap().body, "id-12 and id-34");
    }
}
