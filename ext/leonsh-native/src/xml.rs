//! Lossless `.leo` XML (file_format="2", Leo v5) parser and serializer.

use crate::model::{Outline, PosPath, VNode};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::{HashMap, HashSet};

/// Parses a `.leo` XML string into an [`Outline`].
pub fn parse_leo_xml(xml: &str) -> Result<Outline, String> {
    // XML says that a reader takes CR LF and a lone CR as one line end (2.11), and Leo's reader
    // does; this one's does not, so it is done first. A body that kept its CRs would have no
    // line that ends as a directive or a section reference must.
    let normalized;
    let xml = if xml.contains('\r') {
        normalized = xml.replace("\r\n", "\n").replace('\r', "\n");
        normalized.as_str()
    } else {
        xml
    };
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut nodes: HashMap<String, VNode> = HashMap::new();
    let mut root_children: Vec<String> = Vec::new();
    let mut expanded_rows = Vec::new();
    let mut tnodes: HashMap<String, String> = HashMap::new();
    let mut t_attrs: HashMap<String, Vec<(String, String)>> = HashMap::new();

    // The E flag belongs to this occurrence of <v>, including a clone reference.
    let mut v_stack: Vec<(String, bool, usize)> = Vec::new();
    let mut in_vnodes = false;
    let mut in_tnodes = false;
    let mut in_vh = false;
    let mut current_vh = String::new();
    let mut current_t_gnx: Option<String> = None;
    let mut current_t_body = String::new();

    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                match name.as_ref() {
                    b"vnodes" => in_vnodes = true,
                    b"tnodes" => in_tnodes = true,
                    b"v" if in_vnodes => {
                        let entry = handle_v_open(&e, &mut nodes, &mut root_children, &mut expanded_rows, &v_stack)?;
                        v_stack.push(entry);
                    }
                    b"vh" if in_vnodes => {
                        in_vh = true;
                        current_vh.clear();
                    }
                    b"t" if in_tnodes => {
                        current_t_gnx = read_t_attributes(&e, &mut t_attrs)?;
                        current_t_body.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let name = e.name();
                match name.as_ref() {
                    b"v" if in_vnodes => {
                        let _ = handle_v_open(
                            &e,
                            &mut nodes,
                            &mut root_children,
                            &mut expanded_rows,
                            &v_stack,
                        )?;
                    }
                    b"t" if in_tnodes => {
                        if let Some(tx) = read_t_attributes(&e, &mut t_attrs)? {
                            tnodes.entry(tx).or_default();
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                let text = e.unescape().map_err(|err| err.to_string())?;
                if in_vh {
                    current_vh.push_str(&text);
                } else if current_t_gnx.is_some() {
                    current_t_body.push_str(&text);
                }
            }
            Ok(Event::CData(e)) => {
                let text = String::from_utf8_lossy(e.as_ref());
                if in_vh {
                    current_vh.push_str(&text);
                } else if current_t_gnx.is_some() {
                    current_t_body.push_str(&text);
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                match name.as_ref() {
                    b"vnodes" => in_vnodes = false,
                    b"tnodes" => in_tnodes = false,
                    b"vh" if in_vh => {
                        in_vh = false;
                        if let Some((gnx, _, _)) = v_stack.last() {
                            if let Some(node) = nodes.get_mut(gnx) {
                                node.headline = std::mem::take(&mut current_vh);
                            }
                        }
                    }
                    b"v" if in_vnodes => {
                        v_stack.pop();
                    }
                    b"t" if in_tnodes => {
                        if let Some(tx) = current_t_gnx.take() {
                            tnodes.insert(tx, std::mem::take(&mut current_t_body));
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("XML parse error at byte {}: {}", reader.error_position(), e)),
            _ => {}
        }
        buf.clear();
    }

    // Attach bodies from <tnodes> to VNodes
    for (tx, body) in tnodes {
        if let Some(node) = nodes.get_mut(&tx) {
            node.body = body;
        }
    }
    for (tx, attrs) in t_attrs {
        if let Some(node) = nodes.get_mut(&tx) {
            node.tua.extend(attrs);
        }
    }

    let mut outline = Outline::new_empty();
    outline.nodes = nodes.into_iter().collect();
    outline.root_children = root_children;
    outline.expand_rows(expanded_rows);
    outline.selected = vec![0];
    outline.hoist_stack.clear();
    outline.changed = false;
    outline.logs.clear();
    outline.ensure_non_empty();
    Ok(outline)
}

fn handle_v_open(
    e: &BytesStart<'_>,
    nodes: &mut HashMap<String, VNode>,
    root_children: &mut Vec<String>,
    expanded_rows: &mut Vec<(PosPath, String)>,
    v_stack: &[(String, bool, usize)],
) -> Result<(String, bool, usize), String> {
    let mut gnx = String::new();
    let mut a_attr = String::new();
    let mut ua = Vec::new();

    for attr in e.attributes().flatten() {
        let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("");
        let val = attr
            .unescape_value()
            .map_err(|err| err.to_string())?
            .into_owned();
        match key {
            "t" => gnx = val,
            "a" => a_attr = val,
            other => ua.push((other.to_string(), val)),
        }
    }

    if gnx.is_empty() {
        return Err("Encountered <v> without required `t` (gnx) attribute".to_string());
    }

    let is_first = !nodes.contains_key(&gnx);
    if is_first {
        let mut node = VNode::new(gnx.clone(), "", "");
        for (k, v) in ua {
            node.ua.insert(k, v);
        }
        nodes.insert(gnx.clone(), node);
    }

    if a_attr.contains('M') {
        if let Some(n) = nodes.get_mut(&gnx) {
            n.marked = true;
        }
    }

    // Link into parent only if parent is the first definition of that parent VNode
    // (clones in .leo XML don't duplicate children, and even if a legacy file does,
    // we avoid duplicating children on an already-populated parent).
    let siblings = match v_stack.last() {
        Some((parent, true, _)) => &mut nodes.get_mut(parent).unwrap().children,
        Some(_) => return Ok((gnx, false, 0)),
        None => root_children,
    };
    let index = siblings.len();
    siblings.push(gnx.clone());
    if a_attr.contains('E') {
        let mut path: PosPath = v_stack.iter().map(|entry| entry.2).collect();
        path.push(index);
        expanded_rows.push((path, gnx.clone()));
    }

    Ok((gnx, is_first, index))
}

/// Reads the attributes of a `<t>` element: its gnx, and any others (a node's uAs).
fn read_t_attributes(
    e: &BytesStart<'_>,
    t_attrs: &mut HashMap<String, Vec<(String, String)>>,
) -> Result<Option<String>, String> {
    let mut tx = None;
    let mut others = Vec::new();
    for attr in e.attributes().flatten() {
        let key = std::str::from_utf8(attr.key.as_ref()).unwrap_or("").to_string();
        let val = attr.unescape_value().map_err(|err| err.to_string())?.into_owned();
        if key == "tx" {
            tx = Some(val);
        } else {
            others.push((key, val));
        }
    }
    if let (Some(gnx), false) = (&tx, others.is_empty()) {
        t_attrs.entry(gnx.clone()).or_default().extend(others);
    }
    Ok(tx)
}

/// Text as Leo writes it (`xml.sax.saxutils.escape`): `&`, `<`, `>` escaped, control characters
/// that XML does not allow dropped.
fn escape_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if (c as u32) < 32 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
}

fn escape_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            c if (c as u32) < 32 && c != '\t' => {}
            c => out.push(c),
        }
    }
}

/// The value of an `@string stylesheet = ...` setting, which Leo writes as an
/// `<?xml-stylesheet ... ?>` line.
fn stylesheet_setting(outline: &Outline) -> Option<String> {
    // Leo's c.config.getString('stylesheet'): a setting, so only under @settings.
    let settings = outline.own_settings();
    let value = settings.values.get("stylesheet")?.value.trim();
    if value.is_empty() { None } else { Some(value.to_string()) }
}

/// Serializes an [`Outline`] to Leo's `.leo` XML (`file_format="2"`), every node included.
pub fn write_leo_xml(outline: &Outline) -> Result<String, String> {
    write_leo_xml_thin(outline, &HashSet::new())
}

/// Serializes an [`Outline`] the way Leo does, byte for byte. The nodes in `thin_roots` are
/// file nodes whose external file holds their tree: as in Leo, only their headline is stored
/// (unless a node below them is also cloned elsewhere, where it is stored as usual).
pub fn write_leo_xml_thin(outline: &Outline, thin_roots: &HashSet<String>) -> Result<String, String> {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str("<!-- Created by Leo: https://leo-editor.github.io/leo-editor/leo_toc.html -->\n");
    if let Some(sheet) = stylesheet_setting(outline) {
        out.push_str(&format!("<?xml-stylesheet {sheet} ?>\n"));
    }
    out.push_str("<leo_file xmlns:leo=\"https://leo-editor.github.io/leo-editor/namespaces/leo-python-editor/1.1\" >\n");
    out.push_str("<leo_header file_format=\"2\"/>\n<globals/>\n<preferences/>\n<find_panel_settings/>\n");

    out.push_str("<vnodes>\n");
    let mut written: HashSet<String> = HashSet::new();
    let mut with_body: Vec<&str> = Vec::new();
    for (i, gnx) in outline.root_children.iter().enumerate() {
        write_vnode(&mut out, outline, gnx, thin_roots, &mut written, &mut with_body, &mut vec![i]);
    }
    out.push_str("</vnodes>\n");

    out.push_str("<tnodes>\n");
    with_body.sort_unstable();
    with_body.dedup();
    for gnx in with_body {
        let Some(node) = outline.nodes.get(gnx) else { continue };
        out.push_str("<t tx=\"");
        escape_attr(gnx, &mut out);
        out.push('"');
        for (k, v) in &node.tua {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            escape_attr(v, &mut out);
            out.push('"');
        }
        out.push('>');
        // A file node whose tree its file holds: only the attributes are kept here.
        if !thin_roots.contains(gnx) {
            escape_text(&node.body, &mut out);
        }
        out.push_str("</t>\n");
    }
    out.push_str("</tnodes>\n</leo_file>\n");
    Ok(out)
}

const DESCENDENT_V: &str = "descendentVnodeUnknownAttributes";

/// Leo keeps the attributes of the nodes of an `@file` tree, which the `.leo` file does not
/// hold, on the `<v>` element of the tree's root: one pickled dict, from the place of each
/// node under the root ("0.2.1": the second child of the third child) to its attributes
/// (`fc.putDescendentVnodeUas`). `None`: no node below `root` has attributes of its own here,
/// and the root's element is written as it was read.
fn below_thin(outline: &Outline, root: &crate::model::VNode) -> Option<String> {
    use serde_json::{Map, Value};
    fn walk(outline: &Outline, node: &crate::model::VNode, place: &str, seen: &mut HashSet<String>, found: &mut Vec<(String, Value)>, depth: usize) {
        if depth > 500 {
            return;
        }
        for (i, gnx) in node.children.iter().enumerate() {
            let Some(child) = outline.nodes.get(gnx) else { continue };
            if !seen.insert(gnx.clone()) {
                continue;
            }
            let here = format!("{place}.{i}");
            if let Some(attrs) = crate::ua::to_json(&child.tua) {
                found.push((here.clone(), attrs));
            }
            walk(outline, child, &here, seen, found, depth + 1);
        }
    }
    let mut found = Vec::new();
    walk(outline, root, "0", &mut HashSet::new(), &mut found, 0);
    if found.is_empty() {
        return None;
    }
    // What Leo wrote there and this program cannot read (values that are no plain data) is
    // left alone rather than written again without them.
    let was = match root.ua.get(DESCENDENT_V) {
        Some(hex) => Some(crate::ua::unpickle_hex(hex)?),
        None => None,
    };
    let mut all = match &was {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    };
    for (place, attrs) in found {
        let Value::Object(attrs) = attrs else { continue };
        match all.entry(place).or_insert_with(|| Value::Object(Map::new())) {
            Value::Object(entry) => entry.extend(attrs),
            other => *other = Value::Object(attrs),
        }
    }
    let all = Value::Object(all);
    // Nothing new: the text Leo wrote stays, byte for byte.
    (was.as_ref() != Some(&all)).then(|| crate::ua::pickle_hex(&all))
}

fn write_vnode<'a>(
    out: &mut String,
    outline: &'a Outline,
    gnx: &'a str,
    thin_roots: &HashSet<String>,
    written: &mut HashSet<String>,
    with_body: &mut Vec<&'a str>,
    path: &mut PosPath,
) {
    let Some(node) = outline.nodes.get(gnx) else { return };
    if path.len() > 501 {
        return;
    }
    out.push_str("<v t=\"");
    escape_attr(gnx, out);
    out.push('"');
    let mut flags = String::new();
    if !node.children.is_empty() && outline.is_expanded(path) {
        flags.push('E');
    }
    if node.marked {
        flags.push('M');
    }
    if !flags.is_empty() {
        out.push_str(&format!(" a=\"{flags}\""));
    }
    // The attributes of the nodes below a thin root go on its <v> element (see `below_thin`).
    let with_below = if thin_roots.contains(gnx) { below_thin(outline, node) } else { None };
    let own;
    let attrs = match with_below {
        Some(hex) => {
            own = {
                let mut all = node.ua.clone();
                all.insert(DESCENDENT_V.to_string(), hex);
                all
            };
            &own
        }
        None => &node.ua,
    };
    for (k, v) in attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        escape_attr(v, out);
        out.push('"');
    }
    out.push('>');
    if !written.insert(gnx.to_string()) {
        out.push_str("</v>\n"); // A clone met again.
        return;
    }
    out.push_str("<vh>");
    escape_text(&node.headline, out);
    out.push_str("</vh>");
    let thin = thin_roots.contains(gnx);
    // Leo writes no <t> for such a file node. One that came with attributes of its own on its
    // <t> keeps the element, without the text, so that they are not lost.
    if !thin || !node.tua.is_empty() {
        with_body.push(gnx);
    }
    if thin || node.children.is_empty() {
        out.push_str("</v>\n");
        return;
    }
    out.push('\n');
    for (i, child) in node.children.iter().enumerate() {
        path.push(i);
        write_vnode(out, outline, child, thin_roots, written, with_body, path);
        path.pop();
    }
    out.push_str("</v>\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_expansion_of_individual_clone_rows() {
        let mut o = Outline::new_empty();
        o.insert_child(&[0], "abc").unwrap();
        o.clone_node(&[0]).unwrap();
        for expanded in [vec!["1"], vec!["0"], vec!["0", "1"], vec![]] {
            o.set_expanded_rows(&expanded.iter().map(|id| id.to_string()).collect());
            let parsed = parse_leo_xml(&write_leo_xml(&o).unwrap()).unwrap();
            assert_eq!(parsed.build_tree_view().1, expanded);
            assert_eq!(parsed.gnx_at(&[0, 0]), parsed.gnx_at(&[1, 0]));
        }
    }

    #[test]
    fn roundtrip_starter_outline_with_clones() {
        let orig = Outline::new_starter();
        let xml = write_leo_xml(&orig).unwrap();
        let parsed = parse_leo_xml(&xml).unwrap();

        assert_eq!(parsed.root_children, orig.root_children);
        assert_eq!(parsed.nodes.len(), orig.nodes.len());

        // Verify the cloned node under Project Demo and Active View stayed cloned
        let shared_gnx_1 = parsed.gnx_at(&[1, 1]).unwrap();
        let shared_gnx_2 = parsed.gnx_at(&[2, 0]).unwrap();
        assert_eq!(shared_gnx_1, shared_gnx_2);
        assert!(parsed.is_clone(shared_gnx_1));

        for (gnx, orig_node) in &orig.nodes {
            let p_node = parsed.nodes.get(gnx).expect("missing node after roundtrip");
            assert_eq!(p_node.headline, orig_node.headline);
            assert_eq!(p_node.body, orig_node.body);
            assert_eq!(p_node.children, orig_node.children);
        }
    }

    #[test]
    fn parses_and_roundtrips_real_leopyref_leo() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../leo-editor/leo/core/LeoPyRef.leo");
        if !path.exists() {
            return;
        }
        let xml = std::fs::read_to_string(&path).expect("read LeoPyRef.leo");
        let parsed = parse_leo_xml(&xml).expect("parse LeoPyRef.leo");
        assert!(parsed.nodes.len() > 200, "expected hundreds of nodes in LeoPyRef.leo");
        assert!(
            parsed.root_children.len() >= 3,
            "expected Startup / The attic / Code roots"
        );

        // Verify roundtrip fidelity on the real LeoPyRef.leo file!
        let re_xml = write_leo_xml(&parsed).expect("write LeoPyRef.leo");
        let reparsed = parse_leo_xml(&re_xml).expect("reparse LeoPyRef.leo");
        assert_eq!(reparsed.nodes.len(), parsed.nodes.len());
        assert_eq!(reparsed.root_children, parsed.root_children);
        for (gnx, orig_v) in &parsed.nodes {
            let rv = reparsed.nodes.get(gnx).unwrap();
            assert_eq!(rv.headline, orig_v.headline);
            assert_eq!(rv.body, orig_v.body);
            assert_eq!(rv.children, orig_v.children);
        }
    }

    #[test]
    fn a_thin_file_node_keeps_the_attributes_of_its_t_element_and_the_stylesheet_is_a_setting() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "@file a.py".into()).unwrap();
        o.set_body(&[0], "@others\n".into()).unwrap();
        o.insert_child(&[0], "kid").unwrap();
        let root = o.gnx_at(&[0]).unwrap().to_string();
        let thin: HashSet<String> = [root.clone()].into_iter().collect();

        // As Leo writes it: no <t> for the file node.
        let plain = write_leo_xml_thin(&o, &thin).unwrap();
        assert!(!plain.contains(&format!("<t tx=\"{root}\"")), "{plain}");

        o.nodes.get_mut(&root).unwrap().tua.insert("note".into(), "kept".into());
        let text = write_leo_xml_thin(&o, &thin).unwrap();
        assert!(text.contains(&format!("<t tx=\"{root}\" note=\"kept\"></t>")), "{text}");
        assert!(!text.contains("kid"), "{text}");
        assert_eq!(parse_leo_xml(&text).unwrap().nodes[&root].tua["note"], "kept");

        // A node that only looks like the setting is not one; under @settings it is.
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "@string stylesheet = not.xsl".into()).unwrap();
        assert!(!write_leo_xml(&o).unwrap().contains("xml-stylesheet"));
        o.insert_node(&[0], "@settings").unwrap();
        o.insert_child(&[1], "@string stylesheet = ekr_test.xsl type=\"text/xsl\"").unwrap();
        assert!(write_leo_xml(&o).unwrap().contains("<?xml-stylesheet ekr_test.xsl type=\"text/xsl\" ?>\n"));
    }

    #[test]
    fn line_ends_of_a_leo_file_are_read_as_xml_says() {
        let mut o = Outline::new_empty();
        o.set_headline(&[0], "node".into()).unwrap();
        o.set_body(&[0], "line one\n<< sec >>\n@\ndoc\n@c\nlast".into()).unwrap();
        let unix = write_leo_xml(&o).unwrap();
        assert!(!unix.contains('\r'));
        for file in [unix.replace('\n', "\r\n"), unix.replace('\n', "\r")] {
            let back = parse_leo_xml(&file).unwrap();
            assert_eq!(back.node_at(&[0]).unwrap().body, "line one\n<< sec >>\n@\ndoc\n@c\nlast");
            assert_eq!(back.node_at(&[0]).unwrap().headline, "node");
        }
        // A CR that the file writes as a character reference is the user's own, and stays.
        let kept = parse_leo_xml(&unix.replace("line one", "line&#13;one")).unwrap();
        assert_eq!(kept.node_at(&[0]).unwrap().body, "line\rone\n<< sec >>\n@\ndoc\n@c\nlast");
    }
}
