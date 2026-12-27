//! Build a new, self-contained outline. Never load settings, visit external
//! files or run hooks. The editor keeps exclusive responsibility for updates.
use quick_xml::escape::partial_escape;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use uuid::Uuid;

// Input uses the same headline/body spelling as "apply". On output this is a
// LeoJS vnode, with the body stored separately in the GNX-indexed tnodes.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Node {
    #[serde(skip_deserializing, default = "fresh_gnx")]
    gnx: String,
    #[serde(rename(serialize = "vh"))]
    headline: String,
    #[serde(default, skip_serializing)]
    body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    children: Vec<Node>,
}

fn fresh_gnx() -> String {
    Uuid::new_v4().to_string()
}

fn parse_tree(raw: &str) -> Result<Vec<Node>, String> {
    let parsed = if raw.trim_start().starts_with('[') {
        serde_json::from_str(raw)
    } else {
        serde_json::from_str(raw).map(|node| vec![node])
    };
    let roots: Vec<Node> = parsed.map_err(|e| format!("invalid_outline: {e}"))?;
    if roots.is_empty() {
        return Err("invalid_outline: expected at least one node".into());
    }
    Ok(roots)
}

fn invalid_xml(c: char) -> bool {
    (c < ' ' && !matches!(c, '\t' | '\n' | '\r')) || matches!(c, '\u{fffe}' | '\u{ffff}')
}

impl Node {
    fn validate(&mut self) -> Result<(), String> {
        if self.headline.contains(['\n', '\r']) {
            return Err("invalid_outline: headline must be a single line".into());
        }
        if self.headline.contains(invalid_xml) || self.body.contains(invalid_xml) {
            return Err("invalid_outline: illegal XML character".into());
        }
        if self.body.contains('\r') {
            self.body = self.body.replace("\r\n", "\n").replace('\r', "\n");
        }
        for child in &mut self.children {
            child.validate()?;
        }
        Ok(())
    }

    fn collect_bodies<'a>(&'a self, bodies: &mut BTreeMap<&'a str, &'a str>) {
        bodies.insert(&self.gnx, &self.body);
        for child in &self.children {
            child.collect_bodies(bodies);
        }
    }

    fn write_vnode(&self, xml: &mut String) {
        let expanded = if self.children.is_empty() {
            ""
        } else {
            " a=\"E\""
        };
        write!(
            xml,
            "<v t=\"{}\"{expanded}><vh>{}</vh>",
            self.gnx,
            partial_escape(&self.headline)
        )
        .unwrap();
        for child in &self.children {
            child.write_vnode(xml);
        }
        xml.push_str("</v>\n");
    }
}

fn encode_xml(roots: &[Node], bodies: &BTreeMap<&str, &str>) -> Vec<u8> {
    let mut xml = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
        "<leo_file xmlns:leo=\"https://leo-editor.github.io/leo-editor/namespaces/leo-python-editor/1.1\">\n",
        "<leo_header file_format=\"2\"/>\n<globals/>\n<preferences/>\n<find_panel_settings/>\n<vnodes>\n"
    ));
    for node in roots {
        node.write_vnode(&mut xml);
    }
    xml.push_str("</vnodes>\n<tnodes>\n");
    for (gnx, body) in bodies {
        writeln!(xml, "<t tx=\"{gnx}\">{}</t>", partial_escape(*body)).unwrap();
    }
    xml.push_str("</tnodes>\n</leo_file>\n");
    xml.into_bytes()
}

pub fn run(args: &[String], input: impl Read) -> Result<Value, String> {
    let (path, stdin) = match args {
        [file] if file != "--stdin" => (Path::new(file), false),
        [file, opt] if opt == "--stdin" => (Path::new(file), true),
        _ => return Err("usage: leonsh create PATH [--stdin]".into()),
    };
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let leojs = extension.eq_ignore_ascii_case("leojs");
    if !leojs && !extension.eq_ignore_ascii_case("leo") {
        return Err("expected .leo or .leojs path".into());
    }
    #[cfg(windows)]
    if path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().contains(':'))
    {
        return Err("invalid file name".into());
    }

    let mut roots = if stdin {
        parse_tree(&super::read_input(input)?)?
    } else {
        vec![Node {
            gnx: fresh_gnx(),
            headline: path.file_stem().unwrap().to_string_lossy().into_owned(),
            body: String::new(),
            children: Vec::new(),
        }]
    };
    for node in &mut roots {
        node.validate()?;
    }
    let mut bodies = BTreeMap::new();
    for node in &roots {
        node.collect_bodies(&mut bodies);
    }
    let bytes = if leojs {
        serde_json::to_vec_pretty(&json!({
            "leoHeader": {"fileFormat": 2}, "vnodes": roots, "tnodes": bodies
        }))
        .map_err(|e| e.to_string())?
    } else {
        encode_xml(&roots, &bodies)
    };

    // Finish parsing and encoding first. Exclusive creation also protects
    // existing files if two clients pick the same name simultaneously.
    let mut file = File::create_new(path).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => "file_exists".to_owned(),
        _ => format!("create_failed: {e}"),
    })?;
    if let Err(e) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(format!("write_failed: {e}"));
    }
    Ok(json!({
        "ok": true, "created": true, "path": path, "nodeCount": bodies.len(),
        "rootGnxs": roots.iter().map(|n| &n.gnx).collect::<Vec<_>>()
    }))
}
