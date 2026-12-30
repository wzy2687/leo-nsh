//! A dependency component has one durable write-ahead operation. A retry can
//! replay the exact HTTP requests or finish a partially installed snapshot.
use super::{content::Payload, *};
use crate::workspace::Workspace;
type Heads = BTreeMap<String, Revision>;
type Records = BTreeMap<String, Record>;

// Preview and synchronization must count each connected member once,
// even when multiple outlines reference the same source file.
pub(super) type Links = BTreeMap<String, Vec<String>>;

pub(super) fn link(edges: &mut Links, a: &str, b: &str) {
    edges.entry(a.to_owned()).or_default().push(b.to_owned());
    edges.entry(b.to_owned()).or_default().push(a.to_owned());
}

pub(super) fn component(edges: &mut Links, unseen: &mut BTreeSet<String>, start: String) -> Vec<String> {
    let mut todo = vec![start];
    let mut members = Vec::new();
    while let Some(p) = todo.pop() {
        if let Some(adj) = edges.remove(&p) {
            todo.extend(adj.into_iter().filter(|q| unseen.remove(q)));
        }
        members.push(p);
    }
    members
}

impl Client {
    fn store_records(&self, rows: &Records) -> Result<()> {
        let tx = self.db.unchecked_transaction()?;
        for (path, row) in rows {
            save(&tx, path, row)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(super) fn sync_groups(
        &self,
        remote: &Remote,
        names: &mut BTreeSet<String>,
        heads: &Heads,
        mut editor: Option<&mut desktop::Plan>,
    ) -> Result<()> {
        let mut edges = Links::new();
        let mut batches = BTreeMap::new();
        let mut journal = BTreeMap::new();
        let mut invalid = BTreeMap::new();
        for path in names.iter() {
            let row = load(&self.db, path)?;
            if let Some(tag) = row.batch {
                link(&mut edges, path, journal.entry(tag).or_insert(path.clone()));
            }
            for b in row.base.iter().chain(heads.get(path)).filter_map(|v| v.batch) {
                link(&mut edges, path, batches.entry(b).or_insert(path.clone()));
            }
            if self.binding.scope.extras
                && files::outline(path)
                && let Some(d) = &row.local
                && (row.base.as_ref().and_then(|h| h.digest.as_ref()) != Some(d) || row.problem.is_some())
            {
                match content::dependencies(path, &snapshot(&self.db, d)?) {
                    Ok(deps) => {
                        for target in deps {
                            if names.contains(&target) {
                                link(&mut edges, path, &target);
                            } else {
                                invalid.insert(path.clone(), format!("missing or excluded: {target}"));
                            }
                        }
                    }
                    Err(e) => {
                        invalid.insert(path.clone(), e.to_string());
                    }
                }
            }
        }
        let mut unseen = names.clone();
        while let Some(start) = unseen.pop_first() {
            if start.to_ascii_lowercase().ends_with(".leo")
                && !edges.contains_key(&start)
                && !invalid.contains_key(&start)
            {
                continue;
            }
            let mut rows = Records::new();
            for p in component(&mut edges, &mut unseen, start) {
                names.remove(&p);
                rows.insert(p.clone(), load(&self.db, &p)?);
            }
            if let Some(plan) = editor.as_deref_mut() {
                plan.cancel.check()?;
                for p in rows.keys() {
                    if let Some(h) = heads.get(p) {
                        plan.versions.insert(p.clone(), h.revision);
                    }
                }
                if rows.iter().any(|(p, r)| plan.skip(p, r, heads.get(p))) {
                    for p in rows.keys() {
                        plan.waiting.entry(p.clone()).or_insert("Waiting for group");
                    }
                    continue;
                }
            }
            let members: Vec<_> = rows.keys().cloned().collect();
            let outcome = if let Some(tag) = rows.values().find_map(|r| r.batch) {
                // Finish the original operation before planning a larger group.
                rows.retain(|_, r| r.batch == Some(tag));
                self.advance(remote, rows, editor.as_deref_mut())
            } else if let Some(error) = members.iter().find_map(|p| invalid.get(p)) {
                Err(error.clone().into())
            } else {
                self.reconcile_group(remote, heads, rows, editor.as_deref_mut(), None)
            };
            let error = outcome.err().map(|e| e.to_string());
            for p in members {
                let mut row = load(&self.db, &p)?;
                if row.problem != error {
                    row.problem = error.clone();
                    save(&self.db, &p, &row)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn reconcile_group(
        &self,
        remote: &Remote,
        heads: &Heads,
        mut rows: Records,
        editor: Option<&mut desktop::Plan>,
        resolution: Option<(&str, Option<&[u8]>)>,
    ) -> Result<()> {
        if rows.values().any(|r| r.scan_problem.is_some() || r.pending.is_some()) {
            return Err("group contains an unreadable file or unfinished operation".into());
        }
        if rows.iter().all(|(p, r)| {
            r.base.as_ref() == heads.get(p) && r.local.as_ref() == r.base.as_ref().and_then(|b| b.digest.as_ref())
        }) {
            return content::check_sizes(self.limits, rows.keys().map(|p| heads.get(p).map_or(0, |h| h.size)));
        }
        let mut checked = BTreeSet::new();
        for p in rows.keys() {
            if let Some(b) = heads.get(p).and_then(|h| h.batch)
                && checked.insert(b)
            {
                let group = remote.group(b)?;
                if group.is_empty()
                    || group.iter().any(|r| !rows.contains_key(&r.path) || heads.get(&r.path) != Some(r))
                {
                    return Err("incomplete group; check scope and exclusions".into());
                }
                // For an unchanged remote base, validate the local replacement in publish().
                if group.iter().any(|r| rows[&r.path].base.as_ref() != Some(r)) {
                    content::check_sizes(self.limits, group.iter().map(|v| v.size))?;
                }
            }
        }
        let mut proposal = Payload::new();
        let mut merged = BTreeSet::new();
        let mut total = 0;
        // Resolve source files before merging their owners' generated trees.
        let mut ordered: Vec<_> = rows.iter_mut().collect();
        ordered.sort_by_key(|(p, _)| files::outline(p));
        for (p, row) in ordered {
            let head = heads.get(p);
            if let Some(h) = head.filter(|h| Some(*h) != row.base.as_ref()) {
                files::check_size(h.size, self.limits)?;
            }
            if row.base.as_ref().is_some_and(|b| head.is_none_or(|h| h.file_id != b.file_id || h.revision < b.revision))
            {
                return Err("remote file missing or moved; review identity".into());
            }
            if let Some(h) = head
                && self.tracked_elsewhere(h, p)?
            {
                return Err("remote rename requires review".into());
            }
            let here = row.local.as_deref();
            let there = head.and_then(|h| h.digest.as_deref());
            let base = row.base.as_ref().and_then(|b| b.digest.as_deref());
            let local = || here.map(|d| snapshot(&self.db, d)).transpose();
            let fetch = || there.map(|_| remote.download(&self.db, head.unwrap())).transpose();
            let bytes = if let Some((_, data)) = resolution.filter(|(name, _)| *name == p) {
                data.map(Vec::from)
            } else if here == there {
                local()?
            } else if here == base {
                fetch()?
            } else if there == base {
                if head.is_some() && there.is_none() {
                    return Err("deleted path requires explicit restore".into());
                }
                local()?
            } else if here.is_some() && there.is_some() && files::binary(p) {
                let (stem, ext) = p.rsplit_once('.').unwrap();
                let copy = format!("{stem} (local {}).{}", Uuid::new_v4(), ext);
                path_key(&copy)?;
                row.keep_copy = Some(copy);
                fetch()?
            } else if let (Some(b), Some(l), Some(_)) = (base, here, there) {
                merged.insert(p.clone());
                Some(
                    content::merge_file(
                        p,
                        &snapshot(&self.db, b)?,
                        &snapshot(&self.db, l)?,
                        &remote.download(&self.db, head.unwrap())?,
                        &proposal,
                    )
                    .map_err(|e| format!("{p}: {e}"))?,
                )
            } else {
                return Err(format!("{p}: no common version or delete versus edit; preserve both versions").into());
            };
            total += bytes.as_ref().map_or(0, Vec::len);
            if total > self.limits.group_bytes() {
                return Err(format!("file group exceeds the {} MiB sync limit", self.limits.max_group_mib).into());
            }
            proposal.insert(p.clone(), bytes);
        }
        self.publish(remote, heads, rows, proposal, &merged, false, editor)
    }

    pub(super) fn publish(
        &self,
        remote: &Remote,
        heads: &Heads,
        mut rows: Records,
        proposal: Payload,
        merged: &BTreeSet<String>,
        force: bool,
        mut editor: Option<&mut desktop::Plan>,
    ) -> Result<()> {
        content::check(&proposal, self.limits)?;
        let send = force
            || proposal.iter().any(|(p, b)| heads.get(p).and_then(|h| h.digest.clone()) != b.as_deref().map(hash));
        let tag = Uuid::new_v4();
        for (p, row) in &mut rows {
            let data = proposal[p].as_deref();
            if let Some(bytes) = data {
                cache(&self.db, bytes)?;
            }
            let before = row.local.clone();
            if files::digest(&self.binding.root, p)? != before {
                return Err("file changed before sync; rescan".into());
            }
            let head = heads.get(p);
            row.problem = None;
            row.batch = Some(tag);
            let merged = merged.contains(p);
            row.pending = Some(if send {
                let commit = self.proposal(
                    head.map_or_else(Uuid::new_v4, |h| h.file_id),
                    p.clone(),
                    head.map_or(0, |h| h.revision),
                    data,
                )?;
                Transfer::Sending { before, commit, merged }
            } else {
                Transfer::Installing { before, revision: head.ok_or("missing remote member")?.clone(), merged }
            });
        }
        if let Some(plan) = editor.as_deref_mut() {
            plan.cancel.check()?;
        }
        drop(proposal);
        self.store_records(&rows)?;
        self.advance(remote, rows, editor)
    }

    fn advance(&self, remote: &Remote, mut rows: Records, editor: Option<&mut desktop::Plan>) -> Result<()> {
        content::check_sizes(self.limits, rows.values().filter_map(|r| r.pending.as_ref().map(Transfer::size)))?;
        let items: Vec<_> = rows
            .values()
            .filter_map(|r| match &r.pending {
                Some(Transfer::Sending { commit, .. }) => Some(commit),
                _ => None,
            })
            .collect();
        if !items.is_empty() {
            if items.len() != rows.len() {
                return Err("incomplete group journal".into());
            }
            let Some(revisions) = remote.batch(&self.db, &items, &self.binding.identity)? else {
                for r in rows.values_mut() {
                    r.pending = None;
                    r.batch = None;
                    r.keep_copy = None;
                }
                self.store_records(&rows)?;
                return Err("concurrent update; sync again".into());
            };
            for (row, revision) in rows.values_mut().zip(revisions) {
                let Some(Transfer::Sending { before, merged, .. }) = row.pending.take() else { unreachable!() };
                row.pending = Some(Transfer::Installing { before, revision, merged });
            }
            self.store_records(&rows)?;
        }
        let paths = rows.keys().cloned().collect::<Vec<_>>();
        if let Some(plan) = editor {
            for (p, row) in rows {
                if let Some(Transfer::Installing { revision, .. }) = row.pending {
                    plan.versions.insert(p, revision.revision);
                }
            }
            plan.groups.push(paths);
        } else {
            self.install_group(&paths, None)?;
        }
        Ok(())
    }

    pub(super) fn install_group(&self, paths: &[String], editor: Option<(&mut Workspace, bool)>) -> Result<Vec<u32>> {
        let root = &self.binding.root;
        let mut rows = Records::new();
        let mut payload = Payload::new();
        let mut changes = Vec::new();
        let mut edited = false;
        for path in paths {
            let row = load(&self.db, path)?;
            let Some(Transfer::Installing { before, revision, .. }) = &row.pending else {
                return Err("incomplete group installation".into());
            };
            let actual = files::digest(root, path)?;
            if actual != revision.digest {
                edited |= actual != *before;
                changes.push((path.clone(), before.clone(), revision.digest.clone()));
            }
            payload.insert(path.clone(), revision.digest.as_deref().map(|d| snapshot(&self.db, d)).transpose()?);
            rows.insert(path.clone(), row);
        }
        if edited {
            for (p, row) in &mut rows {
                // A member that already holds the new revision has it as its base.
                if let Some(Transfer::Installing { revision, .. }) = &row.pending
                    && files::digest(root, p)? == revision.digest
                {
                    row.base = Some(revision.clone());
                    row.pending = None;
                }
                row.interrupt(&self.db)?;
                row.batch = None;
            }
            self.store_records(&rows)?;
            return Err("edited during sync; rescan before continuing".into());
        }
        content::check(&payload, self.limits)?;
        let install = || -> Result<()> {
            for row in rows.values() {
                if let Some(Transfer::Installing { before, .. }) = &row.pending {
                    self.install_copy(&row.keep_copy, before)?;
                }
            }
            for (i, (path, old, _)) in changes.iter().enumerate() {
                if let Err(e) = files::install(root, path, old, payload[path].as_deref()) {
                    for (p, prior, after) in changes[..i].iter().rev() {
                        let previous = prior.as_deref().map(|d| snapshot(&self.db, d)).transpose()?;
                        files::install(root, p, after, previous.as_deref())
                            .map_err(|err| format!("{e}; recovery pending for {p}: {err}"))?;
                    }
                    return Err(e);
                }
            }
            Ok(())
        };
        let changed = match editor {
            Some((ws, busy)) if !changes.is_empty() => ws.apply_sync_group(root, &payload, busy, install)?,
            _ => {
                install()?;
                vec![]
            }
        };
        for row in rows.values_mut() {
            if let Some(Transfer::Installing { revision, .. }) = row.pending.take() {
                row.local = revision.digest.clone();
                row.base = Some(revision);
            }
            row.batch = None;
            row.keep_copy = None;
            row.problem = None;
        }
        self.store_records(&rows)?;
        Ok(changed)
    }
}
