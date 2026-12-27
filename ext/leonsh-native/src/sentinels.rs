//! Leo's external-file format (`@+leo-ver=5-thin` sentinels), written and read the way Leo's own
//! `leoAtFile.py` does it, so that files go back and forth between this program and Leo unchanged.
//!
//! The writer follows `AtFile.putFile` / `putBody` and friends; the reader follows
//! `FastAtRead.scan_lines`; `propagate` follows `ShadowController.propagate_changed_lines`
//! (the update algorithm behind `@clean`). Names of functions mirror Leo's where that helps.

use crate::langs::{delims_for_language, language_for_extension};
use crate::model::{NodeMap, Outline, OutlineSettings, VNode};
use similar::{DiffOp, TextDiff};
use std::collections::{HashMap, HashSet};

/// Leo's `g.globalDirectiveList`: an `@word` at the start of a body line is a directive only if
/// the word is in this list. Anything else (a Python decorator, say) is ordinary text.
const DIRECTIVES: &[&str] = &[
    "all", "beautify", "c", "code", "color", "colorcache", "comment", "delims", "doc", "encoding",
    "first", "header", "ignore", "killbeautify", "killcolor", "language", "last", "lineending",
    "markup", "nobeautify", "nocolor-node", "nocolor", "noheader", "nowrap", "nopyflakes",
    "nosearch", "others", "pagewidth", "path", "quiet", "section-delims", "silent", "tabwidth",
    "unit", "verbose", "wrap",
];

const MAX_DEPTH: usize = 200;

// ------------------------------------------------------------------------------------------------
// Small helpers shared by the writer and the reader
// ------------------------------------------------------------------------------------------------

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A LeoNSH save action occupies one line at column zero. Require a complete
/// directive name and an action so that near matches remain ordinary text.
pub(crate) fn save_directive(line: &str) -> Option<(&'static str, &str)> {
    if !line.starts_with("@on-save") {
        return None;
    }
    let (name, action) = line.split_once([' ', '\t'])?;
    let tag = match name {
        "@on-save1" => "save1",
        "@on-save2" => "save2",
        _ => return None,
    };
    let action = action.trim();
    (!action.is_empty()).then_some((tag, action))
}

/// Both hook discovery and Markdown export must leave examples in code fences alone.
pub(crate) fn body_lines<'a>(lines: impl Iterator<Item = &'a str>) -> impl Iterator<Item = (&'a str, bool)> {
    let mut fence = None;
    let mut verbatim = false;
    lines.map(move |line| {
        let s = line.trim_start();
        let literal = verbatim || fence.is_some();
        verbatim = false;
        if let Some((ch, width)) = fence {
            if s.trim_end().len() >= width && s.trim_end().trim_matches(ch).is_empty() {
                fence = None;
            }
        } else if !literal {
            if s.starts_with("```") || s.starts_with("~~~") {
                let ch = s.chars().next().unwrap();
                fence = Some((ch, s.len() - s.trim_start_matches(ch).len()));
            }
            verbatim = line.trim_end() == "@verbatim";
        }
        (line, literal)
    })
}

/// Leo's `g.isDirective` (used by the Markdown writer). Unlike the sentinel
/// writer, it accepts indentation and requires a named directive even for `@`.
pub(crate) fn is_leo_directive(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix('@') else {
        return false;
    };
    let end = rest.find(|c| !is_word_char(c) && c != '-').unwrap_or(rest.len());
    let (name, suffix) = rest.split_at(end);
    // "@language.x" and "@wrap(" are code, not directives.
    !suffix.starts_with(['.', '(']) && DIRECTIVES.contains(&name)
}

/// Leo's `g.match_word(s, 0, pattern)`: the pattern, not followed by another word character.
pub fn match_word(s: &str, pattern: &str) -> bool {
    match s.strip_prefix(pattern) {
        Some(rest) => {
            let ends_in_word = pattern.chars().last().map(is_word_char).unwrap_or(false);
            !ends_in_word || !rest.chars().next().map(is_word_char).unwrap_or(false)
        }
        None => false,
    }
}

/// Number of leading blanks and tabs.
fn skip_ws(s: &str) -> usize {
    s.len() - s.trim_start_matches([' ', '\t']).len()
}

/// Leo's `g.skip_leading_ws_with_indent`: `(bytes skipped, width in columns)`.
fn leading_ws(s: &str, tab_width: i32) -> (usize, usize) {
    let w = tab_width.unsigned_abs().max(1) as usize;
    let mut count = 0usize;
    let mut i = 0usize;
    for ch in s.chars() {
        match ch {
            ' ' => count += 1,
            '\t' => count += w - (count % w),
            _ => break,
        }
        i += 1;
    }
    (i, count)
}

/// Leo's `v.matchHeadline`: compare ignoring case, blanks and tabs; the headline may go on.
fn munge(s: &str) -> String {
    s.to_lowercase().replace([' ', '\t'], "")
}

pub fn headline_matches_section(headline: &str, name: &str) -> bool {
    let h = munge(headline);
    h.trim_start_matches('.').starts_with(&munge(name))
}

/// Leo's `at.isSectionName(h, skip_ws(h))`: the headline names a section (`<< name >>`).
pub fn is_section_definition(headline: &str) -> bool {
    let h = headline.trim_start_matches([' ', '\t']).trim_start_matches('.');
    match h.strip_prefix("<<") {
        Some(rest) => rest.contains(">>"),
        None => false,
    }
}

/// Leo's `at.findSectionName`: a reference counts only when it stands alone on its line.
/// Returns the reference including its brackets.
pub fn find_section_name(line: &str) -> Option<&str> {
    let body = line.strip_suffix('\n').unwrap_or(line);
    let n1 = body.find("<<")?;
    let n2 = body.find(">>")?;
    if n1 >= n2 {
        return None;
    }
    let n3 = n2 + 2;
    let blank = |s: &str| s.chars().all(|c| c == ' ' || c == '\t');
    if blank(&body[..n1]) && blank(&body[n3..]) {
        Some(&body[n1..n3])
    } else {
        None
    }
}

/// Leo's `g.findReference`: the first node below `gnx`, in outline order, whose headline
/// matches the section name.
fn find_reference(nodes: &NodeMap, name: &str, gnx: &str, level: usize) -> Option<(String, usize)> {
    fn walk(o: &NodeMap, name: &str, gnx: &str, level: usize, depth: usize) -> Option<(String, usize)> {
        if depth > MAX_DEPTH {
            return None;
        }
        let node = o.get(gnx)?;
        for ch in &node.children {
            if let Some(c) = o.get(ch) {
                if headline_matches_section(&c.headline, name) && !is_at_ignore_node(c) {
                    return Some((ch.clone(), level + 1));
                }
                if let Some(found) = walk(o, name, ch, level + 1, depth + 1) {
                    return Some(found);
                }
            }
        }
        None
    }
    walk(nodes, name, gnx, level, 0)
}

/// Lines for rendering a body, with real section references distinguished from
/// examples inside code fences or after @verbatim.
pub(crate) fn content_lines(body: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
    body_lines(body.lines()).filter_map(|(line, literal)| {
        if literal {
            Some((line, None))
        } else if is_leo_directive(line) || save_directive(line).is_some() || line.trim() == "@verbatim" {
            None
        } else {
            Some((line, find_section_name(line)))
        }
    })
}

/// A single body as plain text for scripts. Expand references in place using
/// the same lookup as @file, leaving the caller in charge of ordinary children.
pub(crate) fn expanded_body(nodes: &NodeMap, gnx: &str) -> Result<String, String> {
    fn emit(o: &NodeMap, gnx: &str, indent: &str, depth: usize, out: &mut String) -> Result<(), String> {
        let node = o.get(gnx).ok_or("Missing node")?;
        if depth > MAX_DEPTH {
            return Err(format!("Section nesting too deep in {}", node.headline));
        }
        for (line, reference) in content_lines(&node.body) {
            if let Some(name) = reference {
                let (child, _) = find_reference(o, name, gnx, 0)
                    .ok_or_else(|| format!("undefined section: {name} (referenced from: {})", node.headline))?;
                let prefix = format!("{indent}{}", &line[..skip_ws(line)]);
                emit(o, &child, &prefix, depth + 1, out)?;
                continue;
            }
            if !line.is_empty() { out.push_str(indent); }
            out.push_str(line);
            out.push('\n');
        }
        Ok(())
    }
    let mut out = String::new();
    emit(nodes, gnx, "", 0, &mut out)?;
    Ok(out)
}

/// A directive at the start of some line of `body` (Leo's `g.is_special`).
fn has_directive(body: &str, directive: &str) -> bool {
    body.lines().any(|l| match_word(l, directive))
}

/// Leo's `v.isAtIgnoreNode`.
pub fn is_at_ignore_node(node: &VNode) -> bool {
    match_word(&node.headline, "@ignore") || has_directive(&node.body, "@ignore")
}

// ------------------------------------------------------------------------------------------------
// Language and comment delimiters in effect for a file node
// ------------------------------------------------------------------------------------------------

/// What Leo needs to know to write a file: the language, the comment delimiters used for
/// sentinels, and the tab width (positive: indent with tabs; negative: with blanks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileContext {
    pub language: String,
    pub start: String,
    pub end: String,
    pub tab_width: i32,
}

impl FileContext {
    pub fn for_language(language: &str) -> Self {
        let (start, end) = sentinel_delims(delims_for_language(language).unwrap_or(("#", "", "")));
        FileContext { language: language.to_string(), start, end, tab_width: -4 }
    }
}

fn sentinel_delims(d: (&str, &str, &str)) -> (String, String) {
    let (single, block1, block2) = d;
    if !single.is_empty() {
        (single.to_string(), String::new())
    } else if !block1.is_empty() && !block2.is_empty() {
        (block1.to_string(), block2.to_string())
    } else {
        ("#".to_string(), String::new())
    }
}

/// All valid `@language` directives of a body, in order (Leo's `g_language_pat`).
fn languages_in(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("@language") {
            let t = rest.trim_start();
            if t.len() == rest.len() {
                continue; // "@languagex"
            }
            let word: String = t.chars().take_while(|c| is_word_char(*c)).collect();
            if !word.is_empty() && delims_for_language(&word).is_some() {
                out.push(word);
            }
        }
    }
    out
}

/// Leo's `g.set_delims_from_string`: one, two or three delimiters after `@comment`.
fn delims_from_string(s: &str) -> (String, String, String) {
    let words: Vec<&str> = s.split_whitespace().take(3).collect();
    let fix = |w: &str| w.replace("__", "\n").replace('_', " ");
    match words.len() {
        1 => (fix(words[0]), String::new(), String::new()),
        2 => (String::new(), fix(words[0]), fix(words[1])),
        3 => (fix(words[0]), fix(words[1]), fix(words[2])),
        _ => (String::new(), String::new(), String::new()),
    }
}

/// The language Leo would use for the node at `pos` (`c.getLanguage`): the node's own first
/// `@language`, then an unambiguous one in an ancestor, then the extension of an enclosing
/// `@<file>` node, then the outline's default.
pub fn language_at(outline: &Outline, pos: &[usize], settings: &OutlineSettings) -> String {
    if let Some(node) = outline.node_at(pos) {
        if let Some(first) = languages_in(&node.body).into_iter().next() {
            return first;
        }
    }
    for depth in (1..=pos.len()).rev() {
        if let Some(node) = outline.node_at(&pos[..depth]) {
            let mut langs = languages_in(&node.body);
            langs.sort();
            langs.dedup();
            if langs.len() == 1 {
                return langs.remove(0);
            }
        }
    }
    for depth in (1..=pos.len()).rev() {
        if let Some(node) = outline.node_at(&pos[..depth]) {
            if let Some((_, path)) = node.at_file_directive() {
                let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
                if let Some((_, ext)) = name.rsplit_once('.') {
                    if let Some(lang) = language_for_extension(ext) {
                        return lang.to_string();
                    }
                }
            }
        }
    }
    settings
        .target_language
        .clone()
        .filter(|l| delims_for_language(l).is_some())
        .unwrap_or_else(|| "python".to_string())
}

/// Language, sentinel delimiters and tab width for the file node at `pos`.
pub fn file_context(outline: &Outline, pos: &[usize]) -> FileContext {
    file_context_with(outline, pos, &outline.parse_settings())
}

/// As [`file_context`], with the outline's settings already at hand.
pub fn file_context_with(outline: &Outline, pos: &[usize], settings: &OutlineSettings) -> FileContext {
    let language = language_at(outline, pos, settings);
    // An @comment directive in the node or an ancestor wins (headline before body).
    let mut delims: Option<(String, String, String)> = None;
    'search: for depth in (1..=pos.len()).rev() {
        if let Some(node) = outline.node_at(&pos[..depth]) {
            for text in [node.headline.as_str(), node.body.as_str()] {
                for line in text.lines() {
                    if let Some(rest) = line.strip_prefix("@comment") {
                        if rest.starts_with([' ', '\t']) {
                            delims = Some(delims_from_string(rest));
                            break 'search;
                        }
                    }
                }
            }
        }
    }
    let (start, end) = match &delims {
        Some((a, b, c)) => sentinel_delims((a, b, c)),
        None => sentinel_delims(delims_for_language(&language).unwrap_or(("#", "", ""))),
    };
    FileContext { language, start, end, tab_width: tab_width_at(outline, pos, settings) }
}

/// The `@tabwidth` in effect at `pos`: the nearest one in the node or an ancestor.
fn tab_width_at(outline: &Outline, pos: &[usize], settings: &OutlineSettings) -> i32 {
    for depth in (1..=pos.len()).rev() {
        if let Some(node) = outline.node_at(&pos[..depth]) {
            for line in node.body.lines() {
                if let Some(rest) = line.strip_prefix("@tabwidth") {
                    if let Ok(n) = rest.trim().parse::<i32>() {
                        if n != 0 {
                            return n.clamp(-16, 16);
                        }
                    }
                }
            }
        }
    }
    settings.tab_width.unwrap_or(-4)
}

// ------------------------------------------------------------------------------------------------
// The writer
// ------------------------------------------------------------------------------------------------

/// One line of composed output. Sentinel lines exist only in the file with sentinels; the other
/// lines are what a file without sentinels (`@clean`) contains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutLine {
    pub text: String,
    pub sentinel: bool,
    /// An `@verbatim` sentinel: the next line is plain text even though it looks like a sentinel.
    pub verbatim: bool,
}

/// The result of composing a file node.
#[derive(Debug, Clone, Default)]
pub struct Composed {
    pub lines: Vec<OutLine>,
    /// Problems for which Leo refuses to write the file (orphan nodes, undefined sections...).
    pub errors: Vec<String>,
}

impl Composed {
    /// The file with sentinels (`@file`).
    pub fn private_text(&self) -> String {
        self.lines.iter().map(|l| l.text.as_str()).collect()
    }

    /// The file without sentinels (`@clean`, scripts).
    pub fn public_text(&self) -> String {
        self.lines.iter().filter(|l| !l.sentinel).map(|l| l.text.as_str()).collect()
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    None,
    At,
    Doc,
    C,
    Code,
    All,
    Others,
    Verbatim,
    Misc,
}

/// Leo's `at.directiveKind4`.
fn directive_kind(line: &str, cweb: bool) -> Kind {
    if !line.starts_with('@') {
        let t = &line[skip_ws(line)..];
        if match_word(t, "@others") {
            return Kind::Others;
        }
        if match_word(t, "@all") {
            return Kind::All;
        }
        return Kind::None;
    }
    match line[1..].chars().next() {
        None | Some(' ') | Some('\t') | Some('\n') => {
            return if cweb { Kind::None } else { Kind::At };
        }
        Some(c) if !c.is_alphabetic() => return Kind::None,
        _ => {}
    }
    if cweb && match_word(line, "@c") {
        return Kind::None;
    }
    for (name, kind) in [
        ("@all", Kind::All),
        ("@c", Kind::C),
        ("@code", Kind::Code),
        ("@doc", Kind::Doc),
        ("@others", Kind::Others),
        ("@verbatim", Kind::Verbatim),
    ] {
        if match_word(line, name) {
            return kind;
        }
    }
    if is_leo_directive(line) { Kind::Misc } else { Kind::None }
}

/// True when Leo treats the line as a directive (`@language`, `@others`, a doc part's `@`...)
/// rather than as text.
pub fn is_directive_line(line: &str) -> bool {
    directive_kind(line, false) != Kind::None
}

struct Writer<'a> {
    o: &'a Outline,
    root: &'a str,
    ctx: FileContext,
    indent: usize,
    doc_indent: usize,
    out: Vec<OutLine>,
    visited: HashSet<String>,
    active: Vec<String>,
    errors: Vec<String>,
}

/// Composes the external file of the node `root_gnx`, with sentinels marked as such.
/// `check_orphans` is false when composing a script rather than a file.
pub fn compose(outline: &Outline, root_gnx: &str, ctx: &FileContext, check_orphans: bool) -> Composed {
    let mut w = Writer {
        o: outline,
        root: root_gnx,
        ctx: ctx.clone(),
        indent: 0,
        doc_indent: 0,
        out: Vec::new(),
        visited: HashSet::new(),
        active: Vec::new(),
        errors: Vec::new(),
    };
    w.put_file(check_orphans);
    Composed { lines: w.out, errors: w.errors }
}

impl<'a> Writer<'a> {
    fn python(&self) -> bool {
        self.ctx.language == "python"
    }

    /// Leo's `at.putIndent`: `n` columns, as tabs when the tab width is positive.
    fn indent_str(&self, n: usize) -> String {
        if n == 0 {
            return String::new();
        }
        let w = self.ctx.tab_width;
        if w > 1 {
            let w = w as usize;
            format!("{}{}", "\t".repeat(n / w), " ".repeat(n % w))
        } else {
            " ".repeat(n)
        }
    }

    fn plain(&mut self, text: String) {
        self.out.push(OutLine { text, sentinel: false, verbatim: false });
    }

    fn sentinel_line(&self, s: &str) -> String {
        // The cweb hack: when the comment delimiter ends in '@', double the others.
        let s = if self.ctx.start.ends_with('@') { s.replace('@', "@@")[1..].to_string() } else { s.to_string() };
        format!(
            "{}{}{}{}{}\n",
            self.indent_str(self.indent),
            self.ctx.start,
            if self.python() { " " } else { "" },
            s,
            self.ctx.end
        )
    }

    /// Leo's `at.putSentinel`.
    fn sentinel(&mut self, s: &str) {
        let text = self.sentinel_line(s);
        self.out.push(OutLine { text, sentinel: true, verbatim: false });
    }

    fn put_file(&mut self, check_orphans: bool) {
        let o: &'a Outline = self.o;
        let Some(root) = o.nodes.get(self.root) else {
            self.errors.push("missing root node".to_string());
            return;
        };
        let body = root.body.clone();
        self.put_at_first_lines(&body);
        self.sentinel("@+leo-ver=5-thin");
        self.open_node(self.root, 1);
        self.put_body(self.root, 1);
        self.sentinel("@-leo");
        self.put_at_last_lines(&body);
        if check_orphans && self.errors.is_empty() && !has_directive(&body, "@all") {
            self.check_orphans();
        }
    }

    /// Leo's `at.warnAboutOrphandAndIgnoredNodes`: every node below the root must have been
    /// written, or the file would silently lose it.
    fn check_orphans(&mut self) {
        let o: &'a Outline = self.o;
        let mut stack: Vec<&str> = match o.nodes.get(self.root) {
            Some(n) => n.children.iter().rev().map(|s| s.as_str()).collect(),
            None => return,
        };
        let mut seen: HashSet<&str> = HashSet::new();
        while let Some(g) = stack.pop() {
            if !seen.insert(g) {
                continue;
            }
            if let Some(n) = o.nodes.get(g) {
                if !self.visited.contains(g) {
                    self.errors.push(format!(
                        "Orphan node: {} (included neither by @others nor by a section reference)",
                        n.headline
                    ));
                }
                stack.extend(n.children.iter().rev().map(|s| s.as_str()));
            }
        }
    }

    /// Leo's `at.putAtFirstLines`: the lines of leading `@first` directives come before `@+leo`.
    fn put_at_first_lines(&mut self, body: &str) {
        let mut rest = body;
        while let Some(after) = rest.strip_prefix("@first") {
            let after = &after[skip_ws(after)..];
            let (line, tail) = match after.find('\n') {
                Some(i) => (&after[..i], &after[i + 1..]),
                None => (after, ""),
            };
            self.plain(format!("{line}\n"));
            rest = tail;
        }
    }

    /// Leo's `at.putAtLastLines`: the lines of trailing `@last` directives come after `@-leo`.
    fn put_at_last_lines(&mut self, body: &str) {
        let lines: Vec<&str> = body.split_inclusive('\n').collect();
        let mut j = lines.len();
        while j > 0 && (lines[j - 1].starts_with("@last") || lines[j - 1].trim().is_empty()) {
            j -= 1;
        }
        for line in &lines[j..] {
            if let Some(rest) = line.strip_prefix("@last") {
                let rest = &rest[skip_ws(rest)..];
                let rest = rest.strip_suffix('\n').unwrap_or(rest);
                self.plain(format!("{rest}\n"));
            }
        }
    }

    /// Leo's `at.putOpenNodeSentinel` and `at.nodeSentinelText`.
    fn open_node(&mut self, gnx: &str, level: usize) {
        let o: &'a Outline = self.o;
        let Some(node) = o.nodes.get(gnx) else { return };
        if gnx != self.root && is_at_file_headline(&node.headline) {
            self.errors.push(format!("@file not valid in: {}", node.headline));
            return;
        }
        let mut h = node.headline.clone();
        if !self.ctx.end.is_empty() {
            h = h.replace(&self.ctx.start, "").replace(&self.ctx.end, "");
        }
        let text = if level > 2 {
            format!("@+node:{gnx}: *{level}* {h}")
        } else {
            format!("@+node:{gnx}: {} {h}", "*".repeat(level))
        };
        self.sentinel(&text);
    }

    /// Leo's `at.putBody`. Returns true if the body contains `@others`.
    fn put_body(&mut self, gnx: &str, level: usize) -> bool {
        let o: &'a Outline = self.o;
        let Some(node) = o.nodes.get(gnx) else { return false };
        self.visited.insert(gnx.to_string());
        if self.active.len() > MAX_DEPTH || self.active.iter().any(|g| g == gnx) {
            self.errors.push(format!("recursive reference to: {}", node.headline));
            return false;
        }
        self.active.push(gnx.to_string());

        let mut body = node.body.clone();
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        let old_doc_indent = self.doc_indent;
        self.doc_indent = 0;
        let mut in_code = true;
        let mut has_others = false;
        for (line, literal) in body_lines(body.split_inclusive('\n')) {
            let kind = if !literal && save_directive(line).is_some() {
                Kind::Misc
            } else {
                directive_kind(line, self.ctx.language == "cweb")
            };
            self.put_line(line, kind, gnx, level, &mut in_code, &mut has_others);
        }
        if !in_code {
            self.put_end_doc_line();
            self.indent -= self.doc_indent.min(self.indent);
        }
        self.doc_indent = old_doc_indent;
        self.active.pop();
        has_others
    }

    /// Leo's `at.putLine`.
    fn put_line(&mut self, line: &str, kind: Kind, gnx: &str, level: usize, in_code: &mut bool, has_others: &mut bool) {
        match kind {
            Kind::None => {
                if *in_code {
                    match find_section_name(line) {
                        Some(name) => self.put_ref_line(line, name, gnx, level),
                        None => self.put_code_line(line),
                    }
                } else {
                    self.put_doc_line(line);
                }
            }
            Kind::Doc | Kind::At => {
                if !*in_code {
                    self.put_end_doc_line();
                } else {
                    self.indent += self.doc_indent;
                }
                self.put_start_doc_line(line, kind == Kind::Doc);
                *in_code = false;
            }
            Kind::C | Kind::Code => {
                if !*in_code {
                    self.put_end_doc_line();
                }
                self.put_directive(line, gnx);
                if !*in_code {
                    self.indent -= self.doc_indent.min(self.indent);
                }
                *in_code = true;
            }
            Kind::All => {
                if *in_code {
                    if gnx == self.root {
                        self.put_at_all_line(line, gnx, level);
                    } else {
                        let h = self.o.nodes.get(gnx).map(|n| n.headline.clone()).unwrap_or_default();
                        self.errors.push(format!("@all not valid in: {h}"));
                    }
                } else {
                    self.put_doc_line(line);
                }
            }
            Kind::Others => {
                if *in_code {
                    if *has_others {
                        let h = self.o.nodes.get(gnx).map(|n| n.headline.clone()).unwrap_or_default();
                        self.errors.push(format!("multiple @others in: {h}"));
                    } else {
                        self.put_at_others_line(line, gnx, level);
                        *has_others = true;
                    }
                } else {
                    self.put_doc_line(line);
                }
            }
            Kind::Verbatim => {
                let h = self.o.nodes.get(gnx).map(|n| n.headline.clone()).unwrap_or_default();
                self.errors.push(format!("@verbatim is not a Leo directive: {h}"));
            }
            Kind::Misc => self.put_directive(line, gnx),
        }
    }

    /// Leo's `at.putCodeLine`.
    fn put_code_line(&mut self, line: &str) {
        if !line.trim().is_empty() {
            self.doc_indent = leading_ws(line, self.ctx.tab_width).1;
        }
        let k = skip_ws(line);
        let rest = &line[k..];
        let looks_like_sentinel = if self.python() {
            rest.starts_with("#@") || rest.starts_with("# @")
        } else {
            rest.starts_with(&format!("{}@", self.ctx.start))
        };
        if looks_like_sentinel {
            let text = format!("{}{}", self.indent_str(k), self.sentinel_line("@verbatim"));
            self.out.push(OutLine { text, sentinel: true, verbatim: true });
        }
        // No whitespace in otherwise blank lines.
        if line.len() > 1 {
            let text = format!("{}{}", self.indent_str(self.indent), line);
            self.plain(if text.ends_with('\n') { text } else { format!("{text}\n") });
        } else {
            self.plain("\n".to_string());
        }
    }

    /// Leo's `at.putRefLine`.
    fn put_ref_line(&mut self, line: &str, name: &str, gnx: &str, level: usize) {
        match find_reference(&self.o.nodes, name, gnx, level) {
            Some((ref_gnx, ref_level)) => {
                let delta = leading_ws(line, self.ctx.tab_width).1;
                self.indent += delta;
                self.sentinel(&format!("@+{name}"));
                self.open_node(&ref_gnx, ref_level);
                self.put_body(&ref_gnx, ref_level);
                self.sentinel(&format!("@-{name}"));
                self.indent -= delta;
            }
            None => {
                let h = self.o.nodes.get(gnx).map(|n| n.headline.clone()).unwrap_or_default();
                self.errors.push(format!("undefined section: {name} (referenced from: {h})"));
                self.put_code_line(line);
            }
        }
    }

    /// Leo's `at.putAtOthersLine`.
    fn put_at_others_line(&mut self, line: &str, gnx: &str, level: usize) {
        let (j, delta) = leading_ws(line, self.ctx.tab_width);
        let directive = line[j + 1..].trim().to_string(); // "others", plus whatever follows it
        self.indent += delta;
        self.sentinel(&format!("@+{directive}"));
        let children = self.o.nodes.get(gnx).map(|n| n.children.clone()).unwrap_or_default();
        for child in children {
            self.put_others_tree(&child, level + 1);
        }
        self.sentinel("@-others");
        self.indent -= delta;
    }

    fn put_others_tree(&mut self, gnx: &str, level: usize) {
        let o: &'a Outline = self.o;
        let Some(node) = o.nodes.get(gnx) else { return };
        if is_section_definition(&node.headline) || level > MAX_DEPTH {
            return; // A section definition: written where it is referenced.
        }
        self.open_node(gnx, level);
        if !self.put_body(gnx, level) {
            for child in node.children.clone() {
                self.put_others_tree(&child, level + 1);
            }
        }
    }

    /// Leo's `at.putAtAllLine`: every descendant, as it is.
    fn put_at_all_line(&mut self, line: &str, gnx: &str, level: usize) {
        let (j, delta) = leading_ws(line, self.ctx.tab_width);
        let directive = line[j + 1..].trim().to_string();
        self.indent += delta;
        self.sentinel(&format!("@+{directive}"));
        let children = self.o.nodes.get(gnx).map(|n| n.children.clone()).unwrap_or_default();
        for child in children {
            self.put_all_child(&child, level + 1);
        }
        self.sentinel("@-all");
        self.indent -= delta;
    }

    fn put_all_child(&mut self, gnx: &str, level: usize) {
        let o: &'a Outline = self.o;
        let Some(node) = o.nodes.get(gnx) else { return };
        if level > MAX_DEPTH {
            return;
        }
        let text = if level > 2 {
            format!("@+node:{gnx}: *{level}* {}", node.headline)
        } else {
            format!("@+node:{gnx}: {} {}", "*".repeat(level), node.headline)
        };
        self.sentinel(&text);
        self.visited.insert(gnx.to_string());
        let mut body = node.body.clone();
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        for line in body.split_inclusive('\n') {
            self.put_code_line(line);
        }
        for child in node.children.clone() {
            self.put_all_child(&child, level + 1);
        }
    }

    /// Leo's `at.putDocLine`.
    fn put_doc_line(&mut self, line: &str) {
        if line.trim().is_empty() {
            if self.ctx.end.is_empty() {
                self.plain(format!("{}{}\n", self.indent_str(self.indent), self.ctx.start));
            } else {
                self.plain("\n".to_string());
            }
            return;
        }
        let lead = if self.ctx.end.is_empty() { format!("{} ", self.ctx.start) } else { String::new() };
        let text = format!("{}{}{}", self.indent_str(self.indent), lead, line);
        self.plain(if text.ends_with('\n') { text } else { format!("{text}\n") });
    }

    /// Leo's `at.putStartDocLine`.
    fn put_start_doc_line(&mut self, line: &str, is_doc: bool) {
        let directive_len = if is_doc { 4 } else { 1 };
        let follow = line[directive_len..].trim_end_matches('\n');
        self.sentinel(&format!("{}{follow}", if is_doc { "@+doc" } else { "@+at" }));
        if !self.ctx.end.is_empty() {
            self.plain(format!("{}{}\n", self.indent_str(self.indent), self.ctx.start));
        }
    }

    /// Leo's `at.putEndDocLine`.
    fn put_end_doc_line(&mut self) {
        if !self.ctx.end.is_empty() {
            self.plain(format!("{}{}\n", self.indent_str(self.indent), self.ctx.end));
        }
    }

    /// Leo's `at.putDirective`.
    fn put_directive(&mut self, line: &str, gnx: &str) {
        let directive = line.trim_end_matches('\n');
        if match_word(directive, "@delims") {
            self.sentinel(&format!("{directive} "));
            let mut words = directive["@delims".len()..].split_whitespace();
            if let Some(first) = words.next() {
                self.ctx.start = first.to_string();
                self.ctx.end = words.next().unwrap_or("").to_string();
            } else {
                self.errors.push("Bad @delims directive".to_string());
            }
        } else if match_word(directive, "@last") || match_word(directive, "@first") {
            let name = if match_word(directive, "@last") { "@last" } else { "@first" };
            if gnx == self.root {
                // The sentinel carries no text: the line itself is outside the sentinels.
                self.sentinel(&format!("@{name}"));
            } else {
                let h = self.o.nodes.get(gnx).map(|n| n.headline.clone()).unwrap_or_default();
                self.errors.push(format!("{name} is valid only in the file node itself, not in: {h}"));
            }
        } else {
            self.sentinel(&format!("@{directive}"));
        }
    }
}

/// True for the headline of any node that owns an external file.
pub fn is_at_file_headline(headline: &str) -> bool {
    let h = headline.trim_start();
    for name in [
        "@file", "@thin", "@clean", "@edit", "@asis", "@nosent", "@shadow", "@auto", "@file-thin",
        "@file-asis", "@file-nosent",
    ] {
        if let Some(rest) = h.strip_prefix(name) {
            if rest.starts_with([' ', '\t']) && !rest.trim().is_empty() {
                return true;
            }
        }
    }
    if let Some(rest) = h.strip_prefix("@auto-") {
        if let Some((_, path)) = rest.split_once([' ', '\t']) {
            return !path.trim().is_empty();
        }
    }
    false
}

// ------------------------------------------------------------------------------------------------
// The reader
// ------------------------------------------------------------------------------------------------

/// The outline found in a file with sentinels.
#[derive(Debug, Clone, Default)]
pub struct ParsedFile {
    /// The gnx the file gives its root node (may differ from the outline's).
    pub file_root_gnx: String,
    /// Every node of the file, root first, each once, in the order first met.
    pub order: Vec<String>,
    pub headlines: HashMap<String, String>,
    pub bodies: HashMap<String, String>,
    pub children: HashMap<String, Vec<String>>,
    pub warnings: Vec<String>,
}

struct ReadDelims {
    d1: String,
    d2: String,
}

impl ReadDelims {
    /// The text of a sentinel line after its opening delimiter, without the closing delimiter
    /// and the newline; and the number of bytes of white space before it.
    fn sentinel<'a>(&self, line: &'a str) -> Option<(usize, &'a str)> {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let t = body.trim_start();
        let ws = body.len() - t.len();
        let r = t.strip_prefix(self.d1.as_str())?;
        if self.d2.is_empty() {
            Some((ws, r))
        } else {
            Some((ws, r.strip_suffix(self.d2.as_str())?))
        }
    }
}

/// Leo's `FastAtRead.scan_header`: the lines before `@+leo`, the delimiters, and where to go on.
fn scan_header(lines: &[&str]) -> Option<(ReadDelims, Vec<String>, usize)> {
    let mut first_lines = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let body = line.strip_suffix('\n').unwrap_or(line);
        if let Some(idx) = body.rfind("@+leo") {
            if idx > 0 {
                let d1 = body[..idx].to_string();
                let mut rest = &body[idx + "@+leo".len()..];
                if let Some(r) = rest.strip_prefix("-ver=") {
                    let digits = r.len() - r.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                    if digits > 0 {
                        rest = &r[digits..];
                    }
                }
                rest = rest.strip_prefix("-thin").unwrap_or(rest);
                if let Some(r) = rest.strip_prefix("-encoding=") {
                    if let Some(dot) = r.rfind('.') {
                        rest = &r[dot + 1..];
                    }
                }
                return Some((ReadDelims { d1, d2: rest.to_string() }, first_lines, i + 1));
            }
        }
        first_lines.push(line.to_string());
    }
    None
}

/// `text` starts with `word`, which is not followed by another word character.
fn after_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(word)?;
    if rest.chars().next().map(is_word_char).unwrap_or(false) {
        None
    } else {
        Some(rest)
    }
}

/// The parts of a `@+node:` sentinel: gnx, level, headline.
fn parse_node_sentinel(r: &str) -> Option<(&str, usize, &str)> {
    let rest = r.strip_prefix("@+node:")?;
    let (gnx, after) = rest.split_once(':')?;
    if gnx.is_empty() {
        return None;
    }
    // Leo writes one blank here; files written by early versions of this program have none.
    let after = after.strip_prefix(' ').unwrap_or(after);
    let after = after.strip_prefix('*')?;
    let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (number, after) = after.split_at(digits);
    let (star, after) = match after.strip_prefix('*') {
        Some(a) => (1, a),
        None => (0, after),
    };
    let head = after.strip_prefix(' ')?;
    let level = if number.is_empty() { 1 + star } else { number.parse().ok()? };
    Some((gnx, level, head))
}

/// Parses the text of a file with sentinels (Leo's `FastAtRead.scan_lines`).
/// `root_gnx` is the gnx of the outline's file node; the file's own root node maps onto it.
pub fn parse(contents: &str, root_gnx: &str) -> Result<ParsedFile, String> {
    let contents = contents.replace('\r', "");
    let lines: Vec<&str> = contents.split_inclusive('\n').collect();
    let (mut delims, first_lines, start) =
        scan_header(&lines).ok_or("not a Leo external file: no @+leo sentinel")?;

    let mut parsed = ParsedFile::default();
    parsed.order.push(root_gnx.to_string());
    parsed.children.insert(root_gnx.to_string(), Vec::new());

    // Bodies are kept by number, because a node met twice (a clone) starts a new body while
    // an enclosing @others may still hold the old one, exactly as in Leo.
    let mut bodies: Vec<Vec<String>> = vec![first_lines.clone()];
    let mut gnx2body: HashMap<String, usize> = HashMap::new();
    gnx2body.insert(root_gnx.to_string(), 0);
    let mut body = 0usize;
    let mut gnx = root_gnx.to_string();

    let mut afterref = false;
    let mut verbatim = false;
    let mut in_doc = false;
    let mut indent = 0usize;
    let mut first_i = 0usize;
    let mut root_seen = false;
    let mut stack: Vec<(String, usize, usize)> = Vec::new(); // (gnx, indent, body)
    let mut level_stack: Vec<String> = vec![root_gnx.to_string()];
    let mut end_index: Option<usize> = None;

    for (i, raw) in lines[start..].iter().enumerate() {
        let mut line: &str = raw;
        let strip_line = line.trim();
        if afterref {
            match bodies[body].last_mut() {
                Some(last) => *last = format!("{}{}", last.trim_end(), line),
                None => bodies[body].push(line.to_string()),
            }
            afterref = false;
            continue;
        }
        let unindent = |l: &'_ str| -> usize {
            if indent > 0 && l.len() > indent && l.is_char_boundary(indent) && l[..indent].chars().all(char::is_whitespace) {
                indent
            } else {
                0
            }
        };
        if verbatim {
            // The line after an @verbatim sentinel is text, whatever it looks like.
            line = &line[unindent(line)..];
            bodies[body].push(line.to_string());
            verbatim = false;
            continue;
        }
        if strip_line == format!("{}@verbatim{}", delims.d1, delims.d2) {
            verbatim = true;
            continue;
        }
        // Undo the cweb hack, as Leo does: the writer doubled every '@' of a sentinel but the
        // first, because the comment delimiter of cweb ends in '@'.
        let undone: String;
        if delims.d1 == "@q@" && delims.d2 == "@>" {
            let sentinel = format!("{}@", delims.d1);
            if line.starts_with(&sentinel) {
                undone = format!("{sentinel}{}", line[sentinel.len()..].replace("@@", "@"));
                line = &undone;
            }
        }
        line = &line[unindent(line)..];
        if !in_doc && !strip_line.starts_with(&format!("{}@", delims.d1)) {
            bodies[body].push(line.to_string());
            continue;
        }
        let sent = delims.sentinel(line);

        // @+others, @-others
        if let Some((ws, r)) = sent {
            let open = after_word(r, "@+others");
            if let Some(rest) = open.or_else(|| after_word(r, "@-others")) {
                in_doc = false;
                if open.is_some() {
                    bodies[body].push(format!("{}@others{}\n", &line[..ws], rest));
                    stack.push((gnx.clone(), indent, body));
                    indent += ws;
                } else if let Some((g, ind, b)) = stack.pop() {
                    gnx = g;
                    indent = ind;
                    body = b;
                }
                continue;
            }
            // @+<< name >>, @-<< name >>
            let open = r.strip_prefix("@+<<");
            if let Some(rest) = open.or_else(|| r.strip_prefix("@-<<")) {
                if let Some(end) = rest.rfind(">>") {
                    if rest[end + 2..].trim().is_empty() {
                        in_doc = false;
                        if open.is_some() {
                            bodies[body].push(format!("{}<<{}>>\n", &line[..ws], &rest[..end]));
                            stack.push((gnx.clone(), indent, body));
                            indent += ws;
                        } else if let Some((g, ind, b)) = stack.pop() {
                            gnx = g;
                            indent = ind;
                            body = b;
                        }
                        continue;
                    }
                }
            }
            // @+node
            if let Some((node_gnx, level, head)) = parse_node_sentinel(r) {
                in_doc = false;
                if !root_seen {
                    // The first node is the root, whatever its gnx. Its headline stays.
                    root_seen = true;
                    parsed.file_root_gnx = node_gnx.to_string();
                    gnx = root_gnx.to_string();
                    bodies.push(Vec::new());
                    body = bodies.len() - 1;
                    gnx2body.insert(gnx.clone(), body);
                    parsed.children.insert(gnx.clone(), Vec::new());
                    continue;
                }
                let level = level.max(2);
                let parent = level_stack
                    .get(level - 2)
                    .or_else(|| level_stack.last())
                    .cloned()
                    .unwrap_or_else(|| root_gnx.to_string());
                // The last version of the body, headline and children wins.
                gnx = node_gnx.to_string();
                bodies.push(Vec::new());
                body = bodies.len() - 1;
                gnx2body.insert(gnx.clone(), body);
                if !parsed.headlines.contains_key(&gnx) {
                    parsed.order.push(gnx.clone());
                }
                parsed.headlines.insert(gnx.clone(), head.to_string());
                parsed.children.insert(gnx.clone(), Vec::new());
                level_stack.truncate(level - 1);
                level_stack.push(gnx.clone());
                parsed.children.entry(parent).or_default().push(gnx.clone());
                continue;
            }
        }

        if in_doc {
            // With block comments, the doc part is wrapped in lines holding one delimiter each.
            if !delims.d2.is_empty() && (line == format!("{}\n", delims.d1) || line == format!("{}\n", delims.d2)) {
                continue;
            }
            if let Some((_, r)) = sent {
                if let Some(rest) = r.strip_prefix("@@c") {
                    let code = rest.strip_prefix("ode");
                    let tail = code.unwrap_or(rest);
                    if !tail.chars().next().map(is_word_char).unwrap_or(false) {
                        in_doc = false;
                        bodies[body].push(if code.is_some() { "@code\n" } else { "@c\n" }.to_string());
                        continue;
                    }
                }
            }
        } else if let Some((_, r)) = sent {
            // @+at, @+doc
            if let Some(rest) = r.strip_prefix("@+") {
                let (doc, tail) = match rest.strip_prefix("at") {
                    Some(t) if t.is_empty() || t.starts_with(char::is_whitespace) => ("@", t),
                    _ => match rest.strip_prefix("doc") {
                        Some(t) if t.is_empty() || t.starts_with(char::is_whitespace) => ("@doc", t),
                        _ => ("@", rest),
                    },
                };
                if (tail.is_empty() || tail.starts_with(char::is_whitespace)) && line.ends_with('\n') {
                    bodies[body].push(format!("{doc}{tail}\n"));
                    in_doc = true;
                    continue;
                }
            }
        }

        if line.starts_with(&format!("{}@-leo", delims.d1)) {
            end_index = Some(start + i + 1);
            break;
        }

        if let Some((ws, r)) = sent {
            // @+all, @-all
            let open = after_word(r, "@+all");
            if let Some(rest) = open.or_else(|| after_word(r, "@-all")) {
                if open.is_some() {
                    bodies[body].push(format!("{}@all{}\n", &line[..ws], rest));
                    stack.push((gnx.clone(), indent, body));
                } else if let Some((g, ind, b)) = stack.pop() {
                    gnx = g;
                    indent = ind;
                    body = b;
                    gnx2body.insert(gnx.clone(), body);
                }
                continue;
            }
            if r == "@afterref" {
                afterref = true;
                continue;
            }
            if r == "@@first" {
                match first_lines.get(first_i) {
                    Some(first) => bodies[body].push(format!("@first {first}")),
                    None => parsed.warnings.push("more @first sentinels than leading lines".to_string()),
                }
                first_i += 1;
                continue;
            }
            if r == "@@last" {
                continue; // Filled in from the lines after @-leo.
            }
        }

        // @@comment and @delims change the delimiters for the rest of the file.
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix(&format!("{}@@comment", delims.d1)) {
            let rest = rest.strip_suffix('\n').unwrap_or(rest);
            let text = if delims.d2.is_empty() { rest } else { rest.rsplit_once(delims.d2.as_str()).map(|x| x.0).unwrap_or(rest) };
            let text = text.trim();
            bodies[body].push(format!("@comment {text}\n"));
            let (a, b, c) = delims_from_string(text);
            if !a.is_empty() {
                delims = ReadDelims { d1: a, d2: String::new() };
            } else {
                delims = ReadDelims { d1: b, d2: c };
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix(&format!("{}@delims", delims.d1)) {
            let rest = rest.strip_suffix('\n').unwrap_or(rest);
            let text = if delims.d2.is_empty() { rest } else { rest.rsplit_once(delims.d2.as_str()).map(|x| x.0).unwrap_or(rest) };
            let text = text.trim();
            bodies[body].push(format!("@delims {text}\n"));
            let mut words = text.split_whitespace();
            if let Some(first) = words.next() {
                let fix = |w: &str| w.replace("__", "\n").replace('_', " ");
                delims = ReadDelims { d1: fix(first), d2: words.next().map(fix).unwrap_or_default() };
            }
            continue;
        }

        // Any other @@ sentinel is a directive: "@@language python" is "@language python".
        if let Some(rest) = line.strip_prefix(&format!("{}@@", delims.d1)) {
            let rest = rest.strip_suffix('\n').unwrap_or(rest);
            let text = if delims.d2.is_empty() { rest } else { rest.rsplit_once(delims.d2.as_str()).map(|x| x.0).unwrap_or(rest) };
            bodies[body].push(format!("@{text}\n"));
            continue;
        }

        if in_doc {
            if !delims.d2.is_empty() {
                bodies[body].push(line.to_string()); // Inner lines of a block comment have no delimiter.
                continue;
            }
            // Drop the comment delimiter and the blank after it.
            let skip = delims.d1.trim_end().chars().count() + 1;
            let tail: String = line.trim_start().chars().skip(skip).collect();
            bodies[body].push(if tail.trim().is_empty() { "\n".to_string() } else { tail });
            continue;
        }

        // Something that looks like a sentinel but is none: keep it as text.
        parsed.warnings.push(format!("unexpected line kept as text: {}", line.trim_end()));
        bodies[body].push(line.to_string());
    }

    let end = end_index.ok_or("damaged Leo external file: no @-leo sentinel")?;
    if !root_seen {
        return Err("damaged Leo external file: no @+node sentinel".to_string());
    }
    // The lines after @-leo are the @last lines.
    for tail in &lines[end..] {
        let b = gnx2body.get(&gnx).copied().unwrap_or(body);
        bodies[b].push(format!("@last {}\n", tail.trim_end()));
    }
    for (g, b) in gnx2body {
        parsed.bodies.insert(g, bodies[b].concat());
    }
    Ok(parsed)
}

/// Puts a parsed file into the outline under the file node `root_gnx`: nodes already in the
/// outline (clones, or the tree as it was) are updated, the others are created, and the
/// children of every node of the file become what the file says.
/// Returns the gnx of the root (the file's, when it could be adopted) and the number of nodes
/// that changed.
/// Nodes that the file no longer has are left for the caller to drop
/// (`Outline::garbage_collect`, then `Outline::repair_positions`): when many files are read,
/// once is enough.
pub fn apply(outline: &mut Outline, root_gnx: &str, mut parsed: ParsedFile) -> (String, usize) {
    let mut root = root_gnx.to_string();
    // Leo adopts the gnx the file gives its root, so that the file is stable from then on.
    let file_root = parsed.file_root_gnx.clone();
    if !file_root.is_empty() && file_root != root && !outline.nodes.contains_key(&file_root) && !parsed.headlines.contains_key(&file_root) {
        if outline.rename_gnx(&root, &file_root) {
            for map_key in [&root] {
                if let Some(b) = parsed.bodies.remove(map_key.as_str()) {
                    parsed.bodies.insert(file_root.clone(), b);
                }
                if let Some(c) = parsed.children.remove(map_key.as_str()) {
                    parsed.children.insert(file_root.clone(), c);
                }
            }
            for g in parsed.order.iter_mut() {
                if *g == root {
                    *g = file_root.clone();
                }
            }
            root = file_root;
        }
    }

    let mut updated = 0usize;
    for gnx in &parsed.order {
        let body = parsed.bodies.remove(gnx).unwrap_or_default();
        let children = parsed.children.remove(gnx).unwrap_or_default();
        let headline = parsed.headlines.remove(gnx);
        match outline.nodes.get(gnx) {
            Some(existing) => {
                let head_changed = headline.as_ref().map(|h| *h != existing.headline).unwrap_or(false);
                if existing.body != body || existing.children != children || head_changed {
                    if let Some(node) = outline.nodes.get_mut(gnx) {
                        node.body = body;
                        node.children = children;
                        if let Some(h) = headline {
                            node.headline = h;
                        }
                    }
                    updated += 1;
                }
            }
            None => {
                let mut v = VNode::new(gnx.clone(), headline.unwrap_or_default(), body);
                v.children = children;
                outline.nodes.insert(gnx.clone(), v);
                updated += 1;
            }
        }
    }
    (root, updated)
}

// ------------------------------------------------------------------------------------------------
// @clean: bringing changes made to the file without sentinels back into the outline
// ------------------------------------------------------------------------------------------------

/// Leo's `ShadowController.propagate_changed_lines` (the Mulder update algorithm): given the
/// file as the outline would write it, with sentinels, and the file without sentinels as it now
/// is on disk, returns the new file with sentinels. Sentinels are never moved or dropped;
/// changed and added lines go between them where the old lines were.
pub fn propagate(old: &Composed, new_public: &str, ctx: &FileContext) -> String {
    // The lines of @first directives stand before @+leo and those of @last after @-leo, outside
    // every node. Split `old.lines` into those three regions first so that opening and closing
    // sentinels never share a bucket even when the node bodies have no plain lines yet.
    let total = old.lines.len();
    let first = old.lines.iter().take_while(|l| !l.sentinel).count();
    let last = old.lines[first..].iter().rev().take_while(|l| !l.sentinel).count();
    let mid_lines = &old.lines[first..total - last];

    // The sentinels before each middle public line (an @verbatim sentinel is not kept: it is put
    // back wherever a line needs it).
    let mut sentinels: Vec<Vec<&str>> = Vec::new();
    let mut pending: Vec<&str> = Vec::new();
    let mut a_mid: Vec<&str> = Vec::new();
    for l in mid_lines {
        if l.verbatim {
            continue;
        }
        if l.sentinel {
            pending.push(l.text.as_str());
        } else {
            sentinels.push(std::mem::take(&mut pending));
            a_mid.push(l.text.as_str());
        }
    }
    let trailing = pending;

    let new_public = new_public.replace('\r', "");
    let b_owned: Vec<String> = new_public
        .split_inclusive('\n')
        .map(|l| if l.ends_with('\n') { l.to_string() } else { format!("{l}\n") })
        .collect();
    let b: Vec<&str> = b_owned.iter().map(|s| s.as_str()).collect();

    let first_now = first.min(b.len());
    let last_now = last.min(b.len() - first_now);
    let b_mid = &b[first_now..b.len() - last_now];

    let python = ctx.language == "python";
    let start_at = format!("{}@", ctx.start);
    let looks_like_sentinel = |line: &str| {
        let t = line.trim_start();
        if python { t.starts_with("#@") || t.starts_with("# @") } else { t.starts_with(&start_at) }
    };
    let verbatim_line = |line: &str| {
        let ws = &line[..line.len() - line.trim_start().len()];
        format!("{ws}{}{}@verbatim{}\n", ctx.start, if python { " " } else { "" }, ctx.end)
    };

    let mut out = String::new();
    let put_plain = |out: &mut String, line: &str| {
        if looks_like_sentinel(line) {
            out.push_str(&verbatim_line(line));
        }
        out.push_str(line);
    };
    let put_sentinels = |out: &mut String, i: usize| {
        if let Some(list) = sentinels.get(i) {
            for s in list {
                out.push_str(s);
            }
        }
    };

    // 1. @first lines (before @+leo).
    for line in &b[..first_now] {
        out.push_str(line);
    }

    // 2. Sentinels and body lines between @+leo and @-leo.
    if a_mid.is_empty() {
        // Every sentinel from @+leo through @-leo is in `trailing`; keep new lines before @-leo.
        let split = trailing.len().saturating_sub(1);
        for s in &trailing[..split] {
            out.push_str(s);
        }
        for line in b_mid {
            put_plain(&mut out, line);
        }
        for s in &trailing[split..] {
            out.push_str(s);
        }
    } else {
        // The leading sentinels come first, so that lines added at the top land in the root.
        put_sentinels(&mut out, 0);
        let sentinels_at = |out: &mut String, i: usize| {
            if i != 0 {
                put_sentinels(out, i);
            }
        };

        let diff = TextDiff::from_slices(&a_mid, b_mid);
        for op in diff.ops() {
            match *op {
                DiffOp::Equal { old_index, len, .. } => {
                    for i in old_index..old_index + len {
                        sentinels_at(&mut out, i);
                        put_plain(&mut out, a_mid[i]);
                    }
                }
                DiffOp::Delete { old_index, old_len, .. } => {
                    for i in old_index..old_index + old_len {
                        sentinels_at(&mut out, i);
                    }
                }
                DiffOp::Insert { new_index, new_len, .. } => {
                    for line in &b_mid[new_index..new_index + new_len] {
                        put_plain(&mut out, line);
                    }
                }
                DiffOp::Replace { old_index, old_len, new_index, new_len } => {
                    let mut new_lines = b_mid[new_index..new_index + new_len].iter();
                    for i in old_index..old_index + old_len {
                        sentinels_at(&mut out, i);
                        if let Some(line) = new_lines.next() {
                            put_plain(&mut out, line);
                        }
                    }
                    for line in new_lines {
                        put_plain(&mut out, line);
                    }
                }
            }
        }
        for s in trailing {
            out.push_str(s);
        }
    }

    // 3. @last lines (after @-leo).
    for line in &b[b.len() - last_now..] {
        out.push_str(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline_with(nodes: &[(&str, &str, &str, &[&str])], roots: &[&str]) -> Outline {
        let mut o = Outline::new_empty();
        o.nodes.clear();
        for (gnx, h, b, children) in nodes {
            let mut v = VNode::new(gnx.to_string(), *h, *b);
            v.children = children.iter().map(|s| s.to_string()).collect();
            o.nodes.insert(gnx.to_string(), v);
        }
        o.root_children = roots.iter().map(|s| s.to_string()).collect();
        o.selected = vec![0];
        o
    }

    fn python() -> FileContext {
        FileContext::for_language("python")
    }

    #[test]
    fn writes_what_leo_writes_for_others_sections_and_doc_parts() {
        let o = outline_with(
            &[
                ("r.1", "@file a.py", "@first #!/usr/bin/env python\n@language python\n<< imports >>\n@\nA doc part,\nof two lines.\n@c\n\n@others\n", &["r.2", "r.3"]),
                ("r.2", "<< imports >>", "import sys\n", &[]),
                ("r.3", "class K", "class K:\n    @others\n", &["r.4"]),
                ("r.4", "m1", "def m1(self):\n    return 1\n", &[]),
            ],
            &["r.1"],
        );
        let c = compose(&o, "r.1", &python(), true);
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        let expected = "\
#!/usr/bin/env python
# @+leo-ver=5-thin
# @+node:r.1: * @file a.py
# @@first
# @@language python
# @+<< imports >>
# @+node:r.2: ** << imports >>
import sys
# @-<< imports >>
# @+at
# A doc part,
# of two lines.
# @@c

# @+others
# @+node:r.3: ** class K
class K:
    # @+others
    # @+node:r.4: *3* m1
    def m1(self):
        return 1
    # @-others
# @-others
# @-leo
";
        assert_eq!(c.private_text(), expected);
        assert_eq!(
            c.public_text(),
            "#!/usr/bin/env python\nimport sys\n# A doc part,\n# of two lines.\n\nclass K:\n    def m1(self):\n        return 1\n"
        );
    }

    #[test]
    fn reads_back_what_it_wrote() {
        let o = outline_with(
            &[
                ("r.1", "@file a.py", "@first #!/usr/bin/env python\n@language python\n<<Imports>>\n#@+node:fake: * not a node\n@others  # trailing\n@last # end\n", &["r.2", "r.3", "r.5"]),
                ("r.2", "<< imports >>", "import sys\n", &[]),
                ("r.3", "group ", "# group\n@others\n", &["r.4"]),
                ("r.4", "shared", "shared = True\n\n", &[]),
                ("r.5", "group 2", "@others\n", &["r.4"]),
            ],
            &["r.1"],
        );
        let c = compose(&o, "r.1", &python(), true);
        assert!(c.errors.is_empty(), "{:?}", c.errors);
        let text = c.private_text();
        assert!(text.contains("# @verbatim\n#@+node:fake: * not a node\n"), "{text}");
        assert!(text.contains("# @+others  # trailing\n"), "{text}");

        let mut thin = outline_with(&[("r.1", "@file a.py", "", &[])], &["r.1"]);
        let parsed = parse(&text, "r.1").unwrap();
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        apply(&mut thin, "r.1", parsed);
        for gnx in ["r.1", "r.2", "r.3", "r.4", "r.5"] {
            assert_eq!(thin.nodes[gnx].body, o.nodes[gnx].body, "body of {gnx}");
            assert_eq!(thin.nodes[gnx].headline, o.nodes[gnx].headline, "headline of {gnx}");
            assert_eq!(thin.nodes[gnx].children, o.nodes[gnx].children, "children of {gnx}");
        }
        // And writing it again gives the same file.
        assert_eq!(compose(&thin, "r.1", &python(), true).private_text(), text);
    }

    #[test]
    fn reads_files_with_and_without_a_blank_in_the_sentinels() {
        for prefix in ["#", "# "] {
            let text = format!(
                "{p}@+leo-ver=5-thin\n{p}@+node:a.1: * @file x.py\n{p}@@language python\nx = 1\n{p}@+others\n{p}@+node:a.2: ** child\ny = 2\n{p}@-others\n{p}@-leo\n",
                p = prefix
            );
            let parsed = parse(&text, "root").unwrap();
            assert_eq!(parsed.bodies["root"], "@language python\nx = 1\n@others\n");
            assert_eq!(parsed.bodies["a.2"], "y = 2\n");
            assert_eq!(parsed.children["root"], vec!["a.2".to_string()]);
            assert_eq!(parsed.file_root_gnx, "a.1");
        }
    }

    #[test]
    fn a_comment_after_a_doc_part_stays_a_comment() {
        let text = "#@+leo-ver=5-thin\n#@+node:a.1: * @file x.py\n#@+<< notes >>\n#@+node:a.2: ** << notes >>\n#@+at\n# About it.\n#@-<< notes >>\n# A real comment.\nx = 1\n#@-leo\n";
        let parsed = parse(text, "a.1").unwrap();
        assert_eq!(parsed.bodies["a.1"], "<< notes >>\n# A real comment.\nx = 1\n");
        assert_eq!(parsed.bodies["a.2"], "@\nAbout it.\n");
    }

    #[test]
    fn reports_orphans_and_undefined_sections() {
        let o = outline_with(
            &[("r.1", "@file a.py", "x = 1\n", &["r.2"]), ("r.2", "lost", "y = 2\n", &[])],
            &["r.1"],
        );
        let c = compose(&o, "r.1", &python(), true);
        assert!(c.errors.iter().any(|e| e.contains("Orphan node: lost")), "{:?}", c.errors);

        let o = outline_with(&[("r.1", "@file a.py", "<< nowhere >>\n", &[])], &["r.1"]);
        let c = compose(&o, "r.1", &python(), true);
        assert!(c.errors.iter().any(|e| e.contains("undefined section")), "{:?}", c.errors);
    }

    #[test]
    fn block_comment_languages_wrap_sentinels_and_doc_parts() {
        let o = outline_with(
            &[("r.1", "@file a.html", "@language html\n<p>\n@\nabout\n@c\n@others\n", &["r.2"]), ("r.2", "child", "<b/>\n", &[])],
            &["r.1"],
        );
        let ctx = FileContext::for_language("html");
        let text = compose(&o, "r.1", &ctx, true).private_text();
        assert!(text.starts_with("<!--@+leo-ver=5-thin-->\n<!--@+node:r.1: * @file a.html-->\n"), "{text}");
        let mut thin = outline_with(&[("r.1", "@file a.html", "", &[])], &["r.1"]);
        apply(&mut thin, "r.1", parse(&text, "r.1").unwrap());
        assert_eq!(thin.nodes["r.1"].body, o.nodes["r.1"].body);
        assert_eq!(thin.nodes["r.2"].body, o.nodes["r.2"].body);
    }

    #[test]
    fn propagate_puts_new_lines_at_the_end_of_the_node_before() {
        let o = outline_with(
            &[
                ("r.1", "@clean a.py", "import os\n\n@others\nmain()\n", &["r.2", "r.3"]),
                ("r.2", "f", "def f():\n    return 1\n", &[]),
                ("r.3", "g", "def g():\n    pass\n", &[]),
            ],
            &["r.1"],
        );
        let ctx = python();
        let old = compose(&o, "r.1", &ctx, true);
        assert_eq!(old.public_text(), "import os\n\ndef f():\n    return 1\ndef g():\n    pass\nmain()\n");
        let edited = "import os\nimport sys\n\ndef f():\n    value = 1\n    return value\n\ndef h():\n    pass\ndef g():\n    pass\nmain()\n# the end\n";
        let private = propagate(&old, edited, &ctx);
        let mut o2 = o.clone();
        apply(&mut o2, "r.1", parse(&private, "r.1").unwrap());
        assert_eq!(o2.nodes["r.1"].body, "import os\nimport sys\n\n@others\nmain()\n# the end\n");
        assert_eq!(o2.nodes["r.2"].body, "def f():\n    value = 1\n    return value\n\ndef h():\n    pass\n");
        assert_eq!(o2.nodes["r.3"].body, "def g():\n    pass\n");
        // What the outline now writes is what is on disk.
        assert_eq!(compose(&o2, "r.1", &ctx, true).public_text(), edited);
    }

    #[test]
    fn propagate_keeps_every_line_added_around_first_and_last_lines() {
        let o = outline_with(
            &[
                ("r.1", "@clean run.py", "@first #!/usr/bin/env python3\n@language python\nimport os\n@others\n@last # EOF\n", &["r.2"]),
                ("r.2", "a", "def a():\n    return 1\n", &[]),
            ],
            &["r.1"],
        );
        let ctx = python();
        let old = compose(&o, "r.1", &ctx, true);
        let written = "#!/usr/bin/env python3\nimport os\ndef a():\n    return 1\n# EOF\n";
        assert_eq!(old.public_text(), written);
        let update = |edited: &str| {
            let mut o2 = o.clone();
            apply(&mut o2, "r.1", parse(&propagate(&old, edited, &ctx), "r.1").unwrap());
            // Whatever was done to the file, the outline writes that file.
            assert_eq!(compose(&o2, "r.1", &ctx, true).public_text(), edited, "{edited}");
            o2
        };

        // Untouched, and a change in the middle.
        assert_eq!(update(written).nodes["r.1"].body, o.nodes["r.1"].body);
        let o2 = update("#!/usr/bin/env python3\nimport os\ndef a():\n    return 2\n# EOF\n");
        assert_eq!(o2.nodes["r.2"].body, "def a():\n    return 2\n");
        assert_eq!(o2.nodes["r.1"].body, o.nodes["r.1"].body);

        // The first and the last line themselves changed.
        let o2 = update("#!/usr/bin/python\nimport os\ndef a():\n    return 1\n# The end\n");
        assert_eq!(o2.nodes["r.1"].body, "@first #!/usr/bin/python\n@language python\nimport os\n@others\n@last # The end\n");

        // A line above the first line: it is the first line now, and the old one is kept.
        let o2 = update("# coding: utf-8\n#!/usr/bin/env python3\nimport os\ndef a():\n    return 1\n# EOF\n");
        assert_eq!(o2.nodes["r.1"].body, "@first # coding: utf-8\n@language python\n#!/usr/bin/env python3\nimport os\n@others\n@last # EOF\n");

        // A line below the last line: it is the last line now, and the old one is kept.
        let o2 = update("#!/usr/bin/env python3\nimport os\ndef a():\n    return 1\n# EOF\nmain()\n");
        assert_eq!(o2.nodes["r.1"].body, "@first #!/usr/bin/env python3\n@language python\nimport os\n@others\n@last main()\n");
        assert_eq!(o2.nodes["r.2"].body, "def a():\n    return 1\n# EOF\n");

        // Nearly everything deleted.
        update("#!/usr/bin/env python3\n# EOF\n");
        update("#!/usr/bin/env python3\n");
    }

    #[test]
    fn propagate_handles_empty_body_with_first_and_last_only() {
        let ctx = python();
        let cases = [
            (
                "@first #!/usr/bin/env python3\n@language python\n",
                "#!/usr/bin/env python3\nprint(1)\n",
                "@first #!/usr/bin/env python3\n@language python\nprint(1)\n",
            ),
            (
                "@language python\n@last # EOF\n",
                "print(1)\n# EOF\n",
                "@language python\nprint(1)\n@last # EOF\n",
            ),
            (
                "@first #!/usr/bin/env python3\n@language python\n@last # EOF\n",
                "#!/usr/bin/env python3\nprint(1)\n# EOF\n",
                "@first #!/usr/bin/env python3\n@language python\nprint(1)\n@last # EOF\n",
            ),
        ];
        for (initial_body, edited, expected_body) in cases {
            let o = outline_with(&[("r.1", "@clean run.py", initial_body, &[])], &["r.1"]);
            let old = compose(&o, "r.1", &ctx, true);
            let private = propagate(&old, edited, &ctx);
            let mut o2 = o.clone();
            apply(&mut o2, "r.1", parse(&private, "r.1").unwrap());
            assert_eq!(o2.nodes["r.1"].body, expected_body, "{initial_body:?}");
            assert_eq!(compose(&o2, "r.1", &ctx, true).public_text(), edited, "{initial_body:?}");
        }
    }
}
