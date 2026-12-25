//! For existing .leo files leave every unrelated byte (including comments,
//! metadata and script bodies) in place. The standard writer handles new files.
use super::{Index, Outline};
use quick_xml::{
    Reader,
    escape::escape,
    events::{BytesStart, Event},
};
use std::collections::BTreeMap;

fn attr(e: &BytesStart, key: &str) -> Result<String, String> {
    let value = e
        .try_get_attribute(key)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Missing {key}"))?;
    Ok(value.unescape_value().map_err(|e| e.to_string())?.into_owned())
}

pub(super) fn patch(text: &str, old: &Outline, new: &Outline) -> Result<String, String> {
    let invalid = "Invalid personal settings XML";
    let root = Index::new(new).root.ok_or(invalid)?;
    let is_new = !old.nodes.contains_key(&root);
    let mut children = String::new();
    let mut bodies = BTreeMap::new();
    for g in &new.nodes[&root].children {
        if !old.nodes.contains_key(g) {
            children.push_str(&format!(
                "<v t=\"{}\"><vh>{}</vh></v>\n",
                escape(g),
                escape(&new.nodes[g].headline)
            ));
        }
    }
    if is_new {
        children = format!("<v t=\"{}\"><vh>@settings</vh>\n{children}</v>\n", escape(&root));
    }
    for (g, n) in &new.nodes {
        if old.nodes.get(g).is_none_or(|before| before.body != n.body) {
            bodies.insert(g.clone(), escape(&n.body));
        }
    }

    // The reader reports offsets in the original UTF-8, including CRLFs.
    // quick-xml skips the UTF-8 BOM without counting it in buffer_position.
    let xml = text.trim_start_matches('\u{feff}');
    let offset = text.len() - xml.len();
    let mut reader = Reader::from_str(xml);
    let mut parents = Vec::new();
    let mut ranges = Vec::new();
    let mut field = None;
    let mut seen_root = false;
    let mut seen_vnodes = false;
    let mut depth = 0;
    let mut insert_bodies = None;
    loop {
        let start = offset + reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| e.to_string())?;
        let end = offset + reader.buffer_position() as usize;
        match event {
            Event::Start(e) => {
                if depth == 0 {
                    if seen_root || e.name().as_ref() != b"leo_file" {
                        return Err(invalid.into());
                    }
                    seen_root = true;
                }
                depth += 1;
                match e.name().as_ref() {
                    b"vnodes" => seen_vnodes = true,
                    b"v" => parents.push(attr(&e, "t")?),
                    b"vh" => {
                        let g = parents.last().ok_or(invalid)?;
                        if let Some(n) = new.nodes.get(g) {
                            if old.nodes.get(g).is_some_and(|o| o.headline != n.headline) {
                                field = Some((end, escape(&n.headline)));
                            }
                        }
                    }
                    b"t" => field = bodies.remove(&attr(&e, "tx")?).map(|body| (end, body)),
                    _ => {}
                }
            }
            Event::Empty(e) => match e.name().as_ref() {
                b"vnodes" if is_new => {
                    seen_vnodes = true;
                    ranges.push((
                        start,
                        end,
                        format!("<vnodes>{}</vnodes>", std::mem::take(&mut children)),
                    ));
                }
                b"tnodes" => insert_bodies = Some((start, end, true)),
                b"t" => {
                    if let Some(body) = bodies.remove(&attr(&e, "tx")?) {
                        ranges.push((end - 2, end, format!(">{body}</t>")));
                    }
                }
                _ => {}
            },
            Event::End(e) => {
                depth -= 1;
                match e.name().as_ref() {
                    b"vh" | b"t" => {
                        if let Some((from, value)) = field.take() {
                            ranges.push((from, start, value.into_owned()));
                        }
                    }
                    b"v" => {
                        if parents.pop().as_ref() == Some(&root) && !children.is_empty() {
                            ranges.push((start, start, std::mem::take(&mut children)));
                        }
                    }
                    b"vnodes" if is_new => ranges.push((start, start, std::mem::take(&mut children))),
                    b"tnodes" => insert_bodies = Some((start, start, false)),
                    b"leo_file" if insert_bodies.is_none() => insert_bodies = Some((start, start, true)),
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !seen_root || !seen_vnodes || depth != 0 || !children.is_empty() {
        return Err(invalid.into());
    }
    if !bodies.is_empty() {
        let (start, end, wrap) = insert_bodies.ok_or(invalid)?;
        let mut added = String::new();
        if wrap {
            added.push_str("<tnodes>\n");
        }
        for (g, body) in bodies {
            added.push_str(&format!("<t tx=\"{}\">{body}</t>\n", escape(&g)));
        }
        if wrap {
            added.push_str("</tnodes>\n");
        }
        ranges.push((start, end, added));
        ranges.sort_by_key(|r| r.0);
    }
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (start, end, value) in ranges {
        out.push_str(text.get(from..start).ok_or(invalid)?);
        out.push_str(&value);
        from = end;
    }
    out.push_str(&text[from..]);
    Ok(out)
}
