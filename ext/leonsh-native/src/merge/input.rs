//! The interactive reader repairs blank outlines and accepts legacy input.
//! A merge must reject ambiguous snapshots before those repairs can run.
use super::{HIDDEN_ROOT_GNX, MergeError, Outline, Version, structure, xml};
use quick_xml::{Reader, events::Event};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) fn read(source: &str, version: Version) -> Result<Outline, MergeError> {
    let outline = raw(source, version)?;
    check_dependencies(&outline, version)?;
    Ok(outline)
}

pub(super) fn raw(source: &str, version: Version) -> Result<Outline, MergeError> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let invalid = |message| MergeError::InvalidXml { version, message };
    check_xml(source).map_err(invalid)?;
    let outline = xml::parse_leo_xml(source).map_err(invalid)?;
    structure::validate(&outline).map_err(|e| invalid(format!("{e:?}")))?;
    Ok(outline)
}

/// Do not resolve paths, load files, run hooks or walk every clone path.
/// A shared node can still be active through a different, unignored parent.
pub(super) fn check_dependencies(o: &Outline, version: Version) -> Result<(), MergeError> {
    let mut seen = HashSet::new();
    let mut pending: Vec<_> = o.root_children.iter().collect();
    let mut headlines = Vec::new();
    while let Some(gnx) = pending.pop() {
        let node = &o.nodes[gnx];
        if !seen.insert(gnx) || node.is_ignored() {
            continue;
        }
        // Leo also has thin/import directives that LeoNSH does not yet
        // import. Do not mistake their absent children for deletions.
        let directive = node.headline.trim().split_once(char::is_whitespace).is_some_and(|(kind, _)| {
            kind.starts_with("@auto-")
                || matches!(
                    kind,
                    "@auto"
                        | "@file"
                        | "@thin"
                        | "@edit"
                        | "@clean"
                        | "@nosent"
                        | "@shadow"
                        | "@asis"
                        | "@jupytext"
                        | "@file-asis"
                        | "@file-nosent"
                        | "@file-thin"
                )
        });
        if node.at_file_directive().is_some() || directive {
            headlines.push(node.headline.clone());
        }
        pending.extend(&node.children);
    }
    if headlines.is_empty() {
        Ok(())
    } else {
        headlines.sort();
        Err(MergeError::ExternalFiles { version, headlines })
    }
}

#[derive(PartialEq, Eq, Copy, Clone)]
enum Element {
    File,
    Metadata,
    VNodes,
    NeedsHeadline,
    Node,
    Clone,
    Headline,
    TNodes,
    Body,
}

/// Validate only the format understood by our round-trip writer. In
/// particular, a reference before a definition, duplicate body or truncated
/// outline would otherwise silently change the meaning of a deletion.
fn check_xml(source: &str) -> Result<(), String> {
    use Element::*;
    let mut reader = Reader::from_str(source);
    reader.config_mut().expand_empty_elements = true;
    let mut stack = Vec::new();
    let mut file_seen = false;
    let mut vnodes_seen = false;
    let mut tnodes_seen = false;
    let mut nodes = HashMap::new();
    let mut bodies = HashSet::new();
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::Start(tag) => {
                let mut id = None;
                let mut attrs = BTreeMap::new();
                for attr in tag.attributes() {
                    let attr = attr.map_err(|e| e.to_string())?;
                    let value = attr.unescape_value().map_err(|e| e.to_string())?;
                    match (tag.name().as_ref(), attr.key.as_ref()) {
                        (b"v", b"t") | (b"t", b"tx") => id = Some(value.into_owned()),
                        (b"v", b"a") if value.chars().all(|c| matches!(c, 'E' | 'M')) => {}
                        (b"v", b"a") => return Err(format!("Unsupported vnode flags: {value}")),
                        (b"leo_file", b"xmlns:leo") => {}
                        (b"leo_header", b"file_format") if value == "2" => {}
                        (b"v", key) => {
                            attrs.insert(key.to_owned(), value.into_owned());
                        }
                        (b"t", _) => {}
                        _ => return Err(format!("Unsupported metadata: {:?}", attr.key)),
                    }
                }
                let element = match (stack.last().copied(), tag.name().as_ref()) {
                    (None, b"leo_file") if !file_seen => {
                        file_seen = true;
                        File
                    }
                    (Some(File), b"leo_header" | b"globals" | b"preferences" | b"find_panel_settings") => Metadata,
                    (Some(File), b"vnodes") if !vnodes_seen => {
                        vnodes_seen = true;
                        VNodes
                    }
                    (Some(File), b"tnodes") if !tnodes_seen => {
                        tnodes_seen = true;
                        TNodes
                    }
                    (Some(VNodes | Node), b"v") => {
                        let g = id.ok_or("Missing vnode GNX")?;
                        if g.trim().is_empty() || g == HIDDEN_ROOT_GNX {
                            return Err("Invalid or reserved vnode GNX".into());
                        }
                        if let Some(original) = nodes.get(&g) {
                            // Leo may omit shared attributes on references.
                            // LeoNSH's writer repeats them on every clone.
                            if !attrs.is_empty() && original != &attrs {
                                return Err("Conflicting attributes on clone reference".into());
                            }
                            Clone
                        } else {
                            nodes.insert(g, attrs);
                            NeedsHeadline
                        }
                    }
                    (Some(NeedsHeadline), b"vh") => {
                        *stack.last_mut().unwrap() = Node;
                        Headline
                    }
                    (Some(TNodes), b"t") => {
                        let g = id.ok_or("Missing tnode GNX")?;
                        if !bodies.insert(g) {
                            return Err("Duplicate tnode".into());
                        }
                        Body
                    }
                    _ => return Err(format!("Unexpected or duplicate element: {:?}", tag.name())),
                };
                stack.push(element);
            }
            Event::End(_) => match stack.pop() {
                Some(NeedsHeadline) => return Err("Missing vnode definition".into()),
                None => return Err("Unexpected closing tag".into()),
                _ => {}
            },
            Event::Text(text) if !matches!(stack.last(), Some(Headline | Body)) => {
                if !text.iter().all(u8::is_ascii_whitespace) {
                    return Err("Unexpected text outside node".into());
                }
            }
            Event::CData(_) if !matches!(stack.last(), Some(Headline | Body)) => {
                return Err("Unexpected CDATA outside node".into());
            }
            Event::DocType(_) => return Err("Unsupported document type".into()),
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() || !file_seen || nodes.is_empty() || !tnodes_seen {
        return Err("Empty or incomplete Leo XML snapshot".into());
    }
    if bodies.iter().any(|id| !nodes.contains_key(id)) {
        return Err("Body without a vnode".into());
    }
    Ok(())
}
