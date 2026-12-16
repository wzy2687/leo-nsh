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
        } else {
            // The last hit is one no more (it was replaced, or the text changed): the search
            // goes on from where it was, not from the top of the outline.
            let order: std::collections::HashMap<String, usize> = scoped_positions(outline, opts.scope)
                .into_iter()
                .enumerate()
                .map(|(i, (path, _))| (encode_pos(&path), i))
                .collect();
            let place = |pos_id: &str, line: usize, column: usize| order.get(pos_id).map(|o| (*o, line, column));
            let was = parse_hit_key(prev_key).and_then(|(pos_id, line, column)| place(&pos_id, line, column));
            let at = |h: &SearchHit| place(&h.pos_id, h.line, h.column);
            match (was, forward) {
                (Some(was), true) => hits.iter().position(|h| at(h) >= Some(was)).unwrap_or(0),
                (Some(was), false) => hits.iter().rposition(|h| at(h) < Some(was)).unwrap_or(hits.len() - 1),
                (None, true) => 0,
                (None, false) => hits.len() - 1,
            }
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

/// The parts of the key that names a hit: the position, the line (0: the headline) and the column.
pub fn parse_hit_key(key: &str) -> Option<(String, usize, usize)> {
    let mut parts = key.rsplitn(3, ':');
    let column = parts.next()?.parse().ok()?;
    let line = parts.next()?.parse().ok()?;
    Some((parts.next()?.to_string(), line, column))
}

/// `text` with the match that starts at character `column` replaced; `None` when no match
/// starts there (`column` `None`: the first match of the text).
fn replace_match(re: &Regex, opts: &SearchOptions, text: &str, column: Option<usize>, replacement: &str) -> Option<String> {
    let caps = match column {
        None => re.captures(text)?,
        Some(column) => {
            let start = text.char_indices().nth(column).map(|(i, _)| i).unwrap_or(text.len());
            // Searched from there in the whole text, so that `^`, `\b` and the like still hold.
            let caps = re.captures_at(text, start)?;
            if caps.get(0)?.start() != start {
                return None;
            }
            caps
        }
    };
    let m = caps.get(0)?;
    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(&text[..m.start()]);
    if opts.regexp {
        caps.expand(replacement, &mut out);
    } else {
        out.push_str(replacement);
    }
    out.push_str(&text[m.end()..]);
    Some(out)
}

/// Replaces one match in the selected node and returns true if it did. `last_hit_key` names the
/// hit that Find stopped at: when that is in the selected node and still a match, it is the one
/// replaced. Without it (nothing was found yet, or the hit is elsewhere or gone), the first match
/// of the node is: of its headline, then of its body, line by line as Find goes.
pub fn replace_one_in_selected(
    outline: &mut Outline,
    opts: &SearchOptions,
    replacement: &str,
    last_hit_key: Option<&str>,
) -> bool {
    let Some(re) = build_matcher(opts) else {
        return false;
    };
    let selected = encode_pos(&outline.selected);
    let Some(gnx) = outline.gnx_at(&outline.selected).map(|s| s.to_string()) else {
        return false;
    };
    let Some(node) = outline.nodes.get_mut(&gnx) else {
        return false;
    };
    let found = last_hit_key
        .and_then(parse_hit_key)
        .filter(|(pos_id, _, _)| *pos_id == selected)
        .map(|(_, line, column)| (line, column));

    // One line of the body with a match replaced (`column` as in `replace_match`).
    let in_body_line = |body: &str, line: usize, column: Option<usize>| -> Option<String> {
        let mut out = String::with_capacity(body.len() + replacement.len());
        let mut done = false;
        for (idx, whole) in body.split_inclusive('\n').enumerate() {
            if idx + 1 == line {
                let text = whole.strip_suffix('\n').unwrap_or(whole);
                let text = text.strip_suffix('\r').unwrap_or(text);
                out.push_str(&replace_match(&re, opts, text, column, replacement)?);
                out.push_str(&whole[text.len()..]);
                done = true;
            } else {
                out.push_str(whole);
            }
        }
        done.then_some(out)
    };

    let mut new_headline = None;
    let mut new_body = None;
    match found {
        Some((0, column)) if opts.search_headline => {
            new_headline = replace_match(&re, opts, &node.headline, Some(column), replacement);
        }
        Some((line, column)) if line > 0 && opts.search_body => {
            new_body = in_body_line(&node.body, line, Some(column));
        }
        _ => {}
    }
    if new_headline.is_none() && new_body.is_none() {
        if opts.search_headline {
            new_headline = replace_match(&re, opts, &node.headline, None, replacement);
        }
        if new_headline.is_none() && opts.search_body {
            let first = node.body.lines().position(|l| re.is_match(l));
            new_body = first.and_then(|idx| in_body_line(&node.body, idx + 1, None));
        }
    }
    match (new_headline, new_body) {
        (Some(h), _) => node.headline = h,
        (None, Some(b)) => node.body = b,
        (None, None) => return false,
    }
    node.dirty = true;
    if opts.mark_changes {
        node.marked = true;
    }
    outline.changed = true;
    true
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
                // Line by line, as Find goes: what a pattern says of a line's start or end
                // holds for every line, and no match takes a line end with it.
                let mut body = String::with_capacity(node.body.len());
                let mut n = 0usize;
                for whole in node.body.split_inclusive('\n') {
                    let text = whole.strip_suffix('\n').unwrap_or(whole);
                    let text = text.strip_suffix('\r').unwrap_or(text);
                    let here = re.find_iter(text).count();
                    if here == 0 {
                        body.push_str(whole);
                        continue;
                    }
                    n += here;
                    if opts.regexp {
                        body.push_str(&re.replace_all(text, replacement));
                    } else {
                        body.push_str(&re.replace_all(text, regex::NoExpand(replacement)));
                    }
                    body.push_str(&whole[text.len()..]);
                }
                if n > 0 {
                    node.body = body;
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

    fn plain(query: &str) -> SearchOptions {
        SearchOptions {
            query: query.into(),
            case_sensitive: false,
            whole_word: false,
            regexp: false,
            search_headline: true,
            search_body: true,
            scope: 0,
            mark_finds: false,
            mark_changes: false,
        }
    }

    #[test]
    fn replace_changes_the_match_that_find_stopped_at() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "foo head".into()).unwrap();
        o.set_body(&[0], "foo one\n中文 x foo two\nfoo three\n".into()).unwrap();
        let opts = plain("foo");
        let key = |h: &SearchHit| format!("{}:{}:{}", h.pos_id, h.line, h.column);

        // Find three times: the headline, line 1, then line 2 (after text that is not ASCII).
        let mut last = None;
        for _ in 0..3 {
            let hit = find_step(&mut o, &opts, true, last.as_deref()).unwrap();
            last = Some(key(&hit));
        }
        assert_eq!(last.as_deref(), Some("0:2:5"));
        assert!(replace_one_in_selected(&mut o, &opts, "BAR", last.as_deref()));
        assert_eq!(o.node_at(&[0]).unwrap().headline, "foo head");
        assert_eq!(o.node_at(&[0]).unwrap().body, "foo one\n中文 x BAR two\nfoo three\n");

        // The search goes on from there, not from the top.
        let next = find_step(&mut o, &opts, true, last.as_deref()).unwrap();
        assert_eq!((next.line, next.column), (3, 0));

        // With no hit to go by, the first match of the node is the one: its headline.
        assert!(replace_one_in_selected(&mut o, &opts, "BAR", None));
        assert_eq!(o.node_at(&[0]).unwrap().headline, "BAR head");
        // A hit that is one no more is not gone by either.
        assert!(replace_one_in_selected(&mut o, &opts, "BAR", Some("0:2:5")));
        assert_eq!(o.node_at(&[0]).unwrap().body, "BAR one\n中文 x BAR two\nfoo three\n");
    }

    #[test]
    fn replace_at_a_hit_keeps_what_a_pattern_says_about_the_text_around_it() {
        let mut o = Outline::new_empty();
        o.set_body(&[0], "cat concat cat\r\nlast cat".into()).unwrap();
        let mut opts = plain(r"\bc(at)\b");
        opts.regexp = true;
        opts.search_headline = false;
        // A match at column 7 would be inside "concat": there is none, so the first one is taken.
        assert!(replace_one_in_selected(&mut o, &opts, "b$1", Some("0:1:7")));
        assert_eq!(o.node_at(&[0]).unwrap().body, "bat concat cat\r\nlast cat");
        assert!(replace_one_in_selected(&mut o, &opts, "b$1", Some("0:1:11")));
        assert_eq!(o.node_at(&[0]).unwrap().body, "bat concat bat\r\nlast cat");
        // The last line has no line end: none is added.
        assert!(replace_one_in_selected(&mut o, &opts, "b$1", Some("0:2:5")));
        assert_eq!(o.node_at(&[0]).unwrap().body, "bat concat bat\r\nlast bat");
        assert!(!replace_one_in_selected(&mut o, &opts, "b$1", None));
    }

    #[test]
    fn replace_all_goes_line_by_line_as_find_does() {
        let mut o = Outline::new_empty();
        o.set_body(&[0], "TODO a\nkeep\nTODO b\r\nx;  \ny;".into()).unwrap();
        let mut opts = plain("^TODO");
        opts.regexp = true;
        opts.search_headline = false;
        // What Find shows is what Replace All changes: the start of every line, not of the body.
        assert_eq!(search_all(&o, &opts).len(), 2);
        assert_eq!(replace_all(&mut o, &opts, "DONE"), 2);
        assert_eq!(o.node_at(&[0]).unwrap().body, "DONE a\nkeep\nDONE b\r\nx;  \ny;");

        // The end of a line, also of one that ends in CR LF and of the last one without an end.
        opts.query = r"[b;]$".into();
        assert_eq!(search_all(&o, &opts).len(), 2);
        assert_eq!(replace_all(&mut o, &opts, "!"), 2);
        assert_eq!(o.node_at(&[0]).unwrap().body, "DONE a\nkeep\nDONE !\r\nx;  \ny!");

        // A match does not take the line end with it.
        opts.query = r";\s*".into();
        assert_eq!(replace_all(&mut o, &opts, ","), 1);
        assert_eq!(o.node_at(&[0]).unwrap().body, "DONE a\nkeep\nDONE !\r\nx,\ny!");
    }
}
