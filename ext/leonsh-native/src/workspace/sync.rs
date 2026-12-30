//! Apply validated content without taking any of the open/save paths that
//! expand external files, run hooks or change the active document.
use super::*;

pub(crate) fn absolute(path: &Path) -> PathBuf {
    path.canonicalize().or_else(|_| std::path::absolute(path)).unwrap_or_else(|_| path.to_owned())
}

impl Workspace {
    pub(crate) fn sync_blocked(&self, busy: bool) -> HashSet<PathBuf> {
        self.docs
            .iter()
            .filter(|d| d.outline.changed || d.is_personal || (busy && self.active_id == Some(d.id)))
            .filter_map(|d| d.outline.file_path.as_deref().map(|p| absolute(Path::new(p))))
            .chain(self.personal.path.as_deref().map(absolute))
            .collect()
    }

    /// Called on the UI thread immediately before replacing the disk file.
    /// A tab may have opened, become dirty, or switched during the download.
    pub(crate) fn apply_sync(
        &mut self,
        path: &Path,
        bytes: Option<&[u8]>,
        busy: bool,
        install: impl FnOnce() -> crate::sync::Result<()>,
    ) -> crate::sync::Result<Vec<u32>> {
        let name = path.file_name().and_then(|s| s.to_str()).ok_or("invalid file name")?;
        self.apply_sync_group(
            path.parent().ok_or("missing parent")?,
            &[(name.to_owned(), bytes.map(Vec::from))].into(),
            busy,
            install,
        )
    }

    pub(crate) fn apply_sync_group(
        &mut self,
        root: &Path,
        group: &crate::sync::content::Payload,
        busy: bool,
        install: impl FnOnce() -> crate::sync::Result<()>,
    ) -> crate::sync::Result<Vec<u32>> {
        let targets: HashMap<_, _> = group.keys().map(|p| (absolute(&root.join(p)), p)).collect();
        if self.sync_blocked(busy).iter().any(|p| targets.contains_key(p)) {
            return Err("waiting for local edits to be saved".into());
        }
        let mut updates = Vec::new();
        for doc in &self.docs {
            let Some(file) = doc.outline.file_path.as_deref().map(Path::new) else { continue };
            let Some(&name) = targets.get(&absolute(file)) else {
                if doc.file_stamps.keys().any(|f| targets.contains_key(&absolute(f))) {
                    return Err("source belongs to another open outline".into());
                }
                continue;
            };
            if doc.file_stamps.get(file).copied() != FileStamp::of(file)
                || doc
                    .file_stamps
                    .iter()
                    .any(|(p, s)| targets.contains_key(&absolute(p)) && FileStamp::of(p).as_ref() != Some(s))
            {
                return Err("open file changed on disk; review it first".into());
            }
            let next = if let Some(bytes) = &group[name] {
                let (mut outline, later, json) = crate::sync::content::hydrate(name, bytes, group)?;
                self.dress(&mut outline);
                outline.file_path.clone_from(&doc.outline.file_path);
                outline.restore_sync_view(&doc.outline);
                outline.changed = false;
                crate::model::update_nodes(&mut outline.nodes, |n| n.dirty, |n| n.dirty = false);
                let mut clean = OpenDoc::new(doc.id, doc.display_name.clone(), outline);
                clean.later_uas = later;
                clean.read_as_json = json;
                // Approval names the exact scripts and destination. It still covers hooks the
                // remote revision left as they were, and no longer matches any that it changed.
                clean.trusted_hooks.clone_from(&doc.trusted_hooks);
                clean.missing_hooks.clone_from(&doc.missing_hooks);
                clean.pinned_buttons =
                    doc.pinned_buttons.iter().filter(|(_, g)| clean.outline.nodes.contains_key(g)).cloned().collect();
                Some(clean)
            } else {
                None
            };
            updates.push((doc.id, next));
        }
        install()?;
        let mut changed = Vec::new();
        for (id, next) in updates {
            if let Some(mut doc) = next {
                let file = PathBuf::from(doc.outline.file_path.as_ref().unwrap());
                if let Some(stamp) = FileStamp::of(&file) {
                    doc.file_stamps.insert(file, stamp);
                }
                for (_, source) in atfile::external_file_targets(&doc.outline) {
                    if let Some(stamp) = FileStamp::of(&source) {
                        doc.file_stamps.insert(source, stamp);
                    }
                }
                doc.remember_file_texts(None);
                *self.docs.iter_mut().find(|d| d.id == id).unwrap() = doc;
            } else {
                self.close_file(id);
            }
            changed.push(id);
        }
        Ok(changed)
    }
}
