//! Lossless `.leo` XML (file_format="2", Leo v5) parser and serializer.

use crate::model::{Outline, VNode};
use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

/// Parses a `.leo` XML string into an [`Outline`].
pub fn parse_leo_xml(xml: &str) -> Result<Outline, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut nodes: HashMap<String, VNode> = HashMap::new();
    let mut root_children: Vec<String> = Vec::new();
    let mut expanded_gnxs: HashSet<String> = HashSet::new();
    let mut tnodes: HashMap<String, String> = HashMap::new();

    // Stack of open `<v>` elements: (gnx, is_first_definition)
    let mut v_stack: Vec<(String, bool)> = Vec::new();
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
                        let (gnx, is_first) =
                            handle_v_open(&e, &mut nodes, &mut root_children, &mut expanded_gnxs, &v_stack)?;
                        v_stack.push((gnx, is_first));
                    }
                    b"vh" if in_vnodes => {
                        in_vh = true;
                        current_vh.clear();
                    }
                    b"t" if in_tnodes => {
                        let mut tx = None;
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"tx" {
                                tx = Some(attr.unescape_value().map_err(|err| err.to_string())?.into_owned());
                            }
                        }
                        current_t_gnx = tx;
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
                            &mut expanded_gnxs,
                            &v_stack,
                        )?;
                    }
                    b"t" if in_tnodes => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"tx" {
                                let tx = attr
                                    .unescape_value()
                                    .map_err(|err| err.to_string())?
                                    .into_owned();
                                tnodes.entry(tx).or_default();
                            }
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
                        if let Some((gnx, _)) = v_stack.last() {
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

    let mut outline = Outline::new_empty();
    outline.nodes = nodes;
    outline.root_children = root_children;
    outline.expanded_gnxs = expanded_gnxs;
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
    expanded_gnxs: &mut HashSet<String>,
    v_stack: &[(String, bool)],
) -> Result<(String, bool), String> {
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

    if a_attr.contains('E') {
        expanded_gnxs.insert(gnx.clone());
    }
    if a_attr.contains('M') {
        if let Some(n) = nodes.get_mut(&gnx) {
            n.marked = true;
        }
    }

    // Link into parent only if parent is the first definition of that parent VNode
    // (clones in .leo XML don't duplicate children, and even if a legacy file does,
    // we avoid duplicating children on an already-populated parent).
    if let Some((parent_gnx, parent_is_first)) = v_stack.last() {
        if *parent_is_first {
            if let Some(parent) = nodes.get_mut(parent_gnx) {
                parent.children.push(gnx.clone());
            }
        }
    } else {
        root_children.push(gnx.clone());
    }

    Ok((gnx, is_first))
}

/// Serializes an [`Outline`] to standard Leo v5 `.leo` XML (`file_format="2"`).
pub fn write_leo_xml(outline: &Outline) -> Result<String, String> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));

    writer
        .write_event(Event::Decl(BytesDecl::new("1.0", Some("utf-8"), None)))
        .map_err(|e| e.to_string())?;
    write_newline(&mut writer)?;

    let mut leo_file = BytesStart::new("leo_file");
    leo_file.push_attribute((
        "xmlns:leo",
        "https://leo-editor.github.io/leo-editor/namespaces/leo-python-editor/1.1",
    ));
    writer.write_event(Event::Start(leo_file)).map_err(|e| e.to_string())?;
    write_newline(&mut writer)?;

    let mut header = BytesStart::new("leo_header");
    header.push_attribute(("file_format", "2"));
    writer.write_event(Event::Empty(header)).map_err(|e| e.to_string())?;
    write_newline(&mut writer)?;

    for empty_tag in ["globals", "preferences", "find_panel_settings"] {
        writer
            .write_event(Event::Empty(BytesStart::new(empty_tag)))
            .map_err(|e| e.to_string())?;
        write_newline(&mut writer)?;
    }

    // <vnodes>
    writer
        .write_event(Event::Start(BytesStart::new("vnodes")))
        .map_err(|e| e.to_string())?;
    write_newline(&mut writer)?;

    let mut written_gnxs: HashSet<String> = HashSet::new();
    let mut tnode_order: Vec<String> = Vec::new();

    for root_gnx in &outline.root_children {
        write_vnode(
            &mut writer,
            outline,
            root_gnx,
            &mut written_gnxs,
            &mut tnode_order,
        )?;
    }

    writer
        .write_event(Event::End(BytesEnd::new("vnodes")))
        .map_err(|e| e.to_string())?;
    write_newline(&mut writer)?;

    // <tnodes>
    writer
        .write_event(Event::Start(BytesStart::new("tnodes")))
        .map_err(|e| e.to_string())?;
    write_newline(&mut writer)?;

    for gnx in &tnode_order {
        if let Some(node) = outline.nodes.get(gnx) {
            let mut t_elem = BytesStart::new("t");
            t_elem.push_attribute(("tx", node.gnx.as_str()));
            writer.write_event(Event::Start(t_elem)).map_err(|e| e.to_string())?;
            if !node.body.is_empty() {
                writer
                    .write_event(Event::Text(BytesText::new(&node.body)))
                    .map_err(|e| e.to_string())?;
            }
            writer
                .write_event(Event::End(BytesEnd::new("t")))
                .map_err(|e| e.to_string())?;
            write_newline(&mut writer)?;
        }
    }

    writer
        .write_event(Event::End(BytesEnd::new("tnodes")))
        .map_err(|e| e.to_string())?;
    write_newline(&mut writer)?;

    writer
        .write_event(Event::End(BytesEnd::new("leo_file")))
        .map_err(|e| e.to_string())?;
    write_newline(&mut writer)?;

    let bytes = writer.into_inner().into_inner();
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn write_newline(writer: &mut Writer<Cursor<Vec<u8>>>) -> Result<(), String> {
    writer
        .write_event(Event::Text(BytesText::from_escaped("\n")))
        .map_err(|e| e.to_string())
}

fn write_vnode(
    writer: &mut Writer<Cursor<Vec<u8>>>,
    outline: &Outline,
    gnx: &str,
    written_gnxs: &mut HashSet<String>,
    tnode_order: &mut Vec<String>,
) -> Result<(), String> {
    let Some(node) = outline.nodes.get(gnx) else {
        return Ok(());
    };

    let mut v_elem = BytesStart::new("v");
    v_elem.push_attribute(("t", node.gnx.as_str()));

    let mut a_flags = String::new();
    if outline.expanded_gnxs.contains(gnx) && !node.children.is_empty() {
        a_flags.push('E');
    }
    if node.marked {
        a_flags.push('M');
    }
    if !a_flags.is_empty() {
        v_elem.push_attribute(("a", a_flags.as_str()));
    }
    for (k, v) in &node.ua {
        v_elem.push_attribute((k.as_str(), v.as_str()));
    }

    let first_time = written_gnxs.insert(gnx.to_string());
    if !first_time {
        // Clone occurrence: emit compact <v t="..."></v> without repeating <vh> or children
        writer.write_event(Event::Start(v_elem)).map_err(|e| e.to_string())?;
        writer
            .write_event(Event::End(BytesEnd::new("v")))
            .map_err(|e| e.to_string())?;
        write_newline(writer)?;
        return Ok(());
    }

    tnode_order.push(gnx.to_string());

    writer.write_event(Event::Start(v_elem)).map_err(|e| e.to_string())?;

    // <vh>headline</vh>
    writer
        .write_event(Event::Start(BytesStart::new("vh")))
        .map_err(|e| e.to_string())?;
    writer
        .write_event(Event::Text(BytesText::new(&node.headline)))
        .map_err(|e| e.to_string())?;
    writer
        .write_event(Event::End(BytesEnd::new("vh")))
        .map_err(|e| e.to_string())?;

    if !node.children.is_empty() {
        write_newline(writer)?;
        for child_gnx in &node.children {
            write_vnode(writer, outline, child_gnx, written_gnxs, tnode_order)?;
        }
    }

    writer
        .write_event(Event::End(BytesEnd::new("v")))
        .map_err(|e| e.to_string())?;
    write_newline(writer)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
