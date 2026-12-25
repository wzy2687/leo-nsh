//! Settings-window writes only touch the requested settings. Never run hooks, read
//! external trees or save unrelated edits from an open personal outline here.
mod xml_patch;
use super::{
    FileStamp, Outline, PersonalSettings, Workspace, atfile, canonical_setting_name, default_user_id, leojs,
    parse_outline, xml,
};
use crate::model::parse_setting_headline;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

const DATA: [(&str, &str); 3] = [
    ("shortcuts", "@data leonsh-shortcuts"),
    ("themeOverrides", "@data leonsh-theme-overrides"),
    ("customThemes", "@data leonsh-custom-themes"),
];

impl PersonalSettings {
    pub(super) fn matches(&self, candidate: &str) -> bool {
        let Some(path) = &self.path else { return false };
        let other = Path::new(candidate);
        other == path
            || (!candidate.is_empty()
                && path
                    .canonicalize()
                    .is_ok_and(|p| other.canonicalize().is_ok_and(|q| p == q)))
    }

    pub(super) fn read_values(&mut self, outline: &Outline) {
        self.values = outline
            .own_settings()
            .values
            .into_iter()
            .map(|(key, setting)| (key, setting.value))
            .collect();
        self.data.clear();
        outline.visit_settings(|node| {
            if let Some((key, _)) = DATA.iter().find(|(_, h)| node.headline.trim() == *h) {
                self.data
                    .insert(key.to_string(), serde_json::from_str(&node.body).unwrap_or(Value::Null));
            }
        });
        self.revision = self.revision.wrapping_add(1);
    }
}

#[derive(Deserialize)]
struct Edit {
    name: String,
    kind: String,
    value: String,
}

#[derive(Default)]
struct Index {
    root: Option<String>,
    scalars: BTreeMap<String, String>,
    data: BTreeMap<String, String>,
}

impl Index {
    fn new(outline: &Outline) -> Self {
        let mut index = Self::default();
        outline.visit_settings(|node| {
            let h = node.headline.trim();
            if h == "@settings" {
                index.root.get_or_insert_with(|| node.gnx.clone());
            } else if let Some((_, name, _)) = parse_setting_headline(h) {
                index.scalars.insert(canonical_setting_name(&name), node.gnx.clone());
            } else if let Some((key, _)) = DATA.iter().find(|(_, title)| h == *title) {
                index.data.insert(key.to_string(), node.gnx.clone());
            }
        });
        index
    }

    fn find(&self, edit: &Edit) -> Option<&String> {
        if edit.kind == "data" {
            self.data.get(&edit.name)
        } else {
            self.scalars.get(&canonical_setting_name(&edit.name))
        }
    }
}

impl Edit {
    fn fields(&self, existing: Option<&crate::model::VNode>) -> Result<(String, String), String> {
        if self.kind == "data" {
            let (_, title) = DATA
                .iter()
                .find(|(key, _)| *key == self.name)
                .ok_or("Unknown settings data")?;
            if let Some(n) = existing {
                if !n.body.trim().is_empty() && serde_json::from_str::<Value>(&n.body).is_err() {
                    return Err(format!("Invalid JSON in {title}. Fix the node first."));
                }
            }
            let json: Value = serde_json::from_str(&self.value).map_err(|e| e.to_string())?;
            return Ok((title.to_string(), serde_json::to_string_pretty(&json).unwrap() + "\n"));
        }
        if !matches!(self.kind.as_str(), "bool" | "int" | "string" | "float" | "color")
            || self.name.is_empty()
            || !self.name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
            || self.value.contains(['\n', '\r', '\0'])
        {
            return Err("Invalid setting or multiline value".into());
        }
        let lhs = existing
            .and_then(|n| n.headline.split_once('='))
            .map(|(lhs, _)| lhs.trim_end().to_owned())
            .unwrap_or_else(|| format!("@{} {}", self.kind, self.name));
        Ok((format!("{lhs} = {}", self.value), String::new()))
    }
}

fn apply(outline: &mut Outline, edits: &[Edit], index: &Index) -> Result<(), String> {
    let root = index.root.clone().unwrap_or_else(|| {
        let g = outline.alloc_node("@settings", "");
        outline.root_children.push(g.clone());
        g
    });
    for e in edits {
        if let Some(id) = index.find(e) {
            let n = outline.nodes.get_mut(id).unwrap();
            let (headline, body) = e.fields(Some(n))?;
            if e.kind == "data" {
                n.body = body;
            } else {
                n.headline = headline;
            }
        } else {
            let (headline, body) = e.fields(None)?;
            let g = outline.alloc_node(headline, body);
            outline.nodes.get_mut(&root).unwrap().children.push(g);
        }
    }
    Ok(())
}

// Merge just the fields we wrote. In particular, don't replace the tab's
// dirty bodies, selection, expanded nodes or trees loaded from external files.
fn merge_tab(
    tab: &Outline,
    disk: &Outline,
    changed: &Outline,
    before: &Index,
    edits: &[Edit],
) -> Result<Outline, String> {
    let conflict = "Save edits in the personal settings file before changing this setting.";
    let current = Index::new(tab);
    if before.root != current.root {
        return Err(conflict.into());
    }
    let after = Index::new(changed);
    let root = after.root.as_ref().ok_or(conflict)?;
    let mut merged = tab.clone();
    if before.root.is_none() {
        let mut node = changed.nodes[root].clone();
        node.children.clear();
        if merged.nodes.insert(root.clone(), node).is_some() {
            return Err(conflict.into());
        }
        merged.root_children.push(root.clone());
    }
    for e in edits {
        if current.find(e) != before.find(e) {
            return Err(conflict.into());
        }
        let g = after.find(e).ok_or(conflict)?;
        let new = &changed.nodes[g];
        if before.find(e).is_none() {
            if merged.nodes.insert(g.clone(), new.clone()).is_some() {
                return Err(conflict.into());
            }
            merged.nodes.get_mut(root).unwrap().children.push(g.clone());
        } else {
            let old = &disk.nodes[g];
            let node = merged.nodes.get_mut(g).ok_or(conflict)?;
            if e.kind == "data" {
                if node.body != old.body {
                    return Err(conflict.into());
                }
                node.body.clone_from(&new.body);
            } else {
                if node.headline != old.headline {
                    return Err(conflict.into());
                }
                node.headline.clone_from(&new.headline);
            }
        }
    }
    Ok(merged)
}

impl Workspace {
    fn new_personal_outline(&self) -> Outline {
        let mut outline =
            Outline::new_empty_with_settings(self.leo_id().unwrap_or_else(default_user_id), self.defaults.clone());
        outline.nodes.get_mut(&outline.root_children[0]).unwrap().headline = "@settings".into();
        outline
    }

    pub(super) fn read_or_create_personal_outline(&self, path: &Path) -> Result<Outline, String> {
        let name = path.to_string_lossy();
        if !path.try_exists().map_err(|e| e.to_string())? {
            let outline = self.new_personal_outline();
            let text = if leojs::is_json_name(&name) {
                leojs::write_leojs(&outline)?
            } else {
                xml::write_leo_xml(&outline)?
            };
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            // A second process may have initialized the same file in the meantime.
            match fs::File::create_new(path) {
                Ok(mut file) => {
                    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                    return Ok(outline);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        let text = atfile::read_text(path).map_err(|e| e.to_string())?;
        parse_outline(&text, &name).map(|(outline, _, _)| outline)
    }

    pub fn personal_settings_json(&self) -> String {
        let mut json = serde_json::json!(self.personal.data);
        json["path"] = serde_json::json!(self.personal.path.as_ref().map(|p| p.to_string_lossy()));
        json["values"] = serde_json::json!(self.personal.values);
        json.to_string()
    }

    pub fn update_personal_settings(&mut self, json: &str) -> Result<(), String> {
        let edits: Vec<Edit> = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if edits.is_empty() {
            return Ok(());
        }
        let path = self.personal.path.clone().ok_or("Personal settings file disabled")?;
        let path = path.canonicalize().unwrap_or(path);
        let name = path.to_string_lossy();
        let stamp = FileStamp::of(&path);
        let source = match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{name}: {e}")),
        };
        let (mut outline, later, as_json) = if let Some(text) = &source {
            parse_outline(text.trim_start_matches('\u{feff}'), &name)?
        } else {
            (
                self.new_personal_outline(),
                leojs::LaterUas::new(),
                leojs::is_json_name(&name),
            )
        };
        outline.gnx_gen.user_id = self.leo_id().unwrap_or_else(default_user_id);
        let before = Index::new(&outline);
        let original = outline.clone();
        apply(&mut outline, &edits, &before)?;
        let mut tabs = Vec::new();
        for (i, doc) in self.docs.iter().enumerate() {
            let Some(file) = &doc.outline.file_path else { continue };
            if !self.personal.matches(file) {
                continue;
            }
            if doc.file_stamps.get(Path::new(file)) != stamp.as_ref() {
                return Err(format!("{name} changed on disk. Reload the file first."));
            }
            tabs.push((i, merge_tab(&doc.outline, &original, &outline, &before, &edits)?));
        }
        let text = if as_json {
            leojs::write_leojs_with(&outline, &Default::default(), &later)?
        } else if let Some(text) = source {
            let patched = xml_patch::patch(&text, &original, &outline)?;
            let check = xml::parse_leo_xml(patched.trim_start_matches('\u{feff}'))?;
            if outline.nodes.iter().any(|(g, n)| {
                check
                    .nodes
                    .get(g)
                    .is_none_or(|v| v.headline != n.headline || v.body != n.body || v.children != n.children)
            }) {
                return Err(format!("Could not safely update {name}"));
            }
            patched
        } else {
            xml::write_leo_xml(&outline)?
        };
        replace(&path, &text, stamp).map_err(|e| format!("Could not save {name}: {e}"))?;
        self.personal.read_values(&outline);
        for (i, o) in tabs {
            let doc = &mut self.docs[i];
            doc.undo.record(&doc.outline, "Settings", None);
            doc.outline = o;
            if let Some(stamp) = FileStamp::of(&path) {
                doc.file_stamps
                    .insert(doc.outline.file_path.as_ref().unwrap().into(), stamp);
            }
        }
        Ok(())
    }
}

fn replace(path: &Path, text: &str, expected: Option<FileStamp>) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    let result = (|| {
        if let Ok(meta) = fs::metadata(path) {
            if meta.permissions().readonly() {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            file.set_permissions(meta.permissions())?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        if FileStamp::of(path) != expected {
            return Err(std::io::Error::other("file changed on disk"));
        }
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
