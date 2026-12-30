//! File synchronization for outlines, external sources and attachments. The CLI runs blocking
//! passes on closed files. The desktop adapter stages changes on a worker
//! and hands the final installation back to the editor.
pub(crate) mod content;
mod credentials;
pub(crate) mod desktop;
mod files;
mod groups;
mod history;
mod remote;
mod review;
#[cfg(test)]
mod tests;

use crate::merge::{LeoMerge, MergeBase, Version};
use leo_sync_blocks::Cache;
use leo_sync_protocol::{Commit, Identity, Limits, Manifest, Revision, hash, path_key};
use remote::Remote;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Digest = Option<String>;

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scope {
    pub extras: bool,
    pub exclude: String,
}

impl Scope {
    fn excluded(&self, path: &str) -> bool {
        let Ok(key) = path_key(path) else { return false };
        self.exclude
            .split([',', '\n'])
            .filter_map(|s| path_key(s.trim().trim_end_matches('/')).ok())
            .any(|p| key == p || key.starts_with(&format!("{p}/")))
    }
    fn allows(&self, path: &str) -> bool {
        files::supported(path) && (self.extras || path.to_ascii_lowercase().ends_with(".leo")) && !self.excluded(path)
    }
    fn check(&self) -> Result<()> {
        for s in self.exclude.split([',', '\n']).map(str::trim).filter(|s| !s.is_empty()) {
            path_key(s.trim_end_matches('/'))?;
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Binding {
    #[serde(default)]
    scope: Scope,
    root: PathBuf,
    server: String,
    identity: Identity,
    enabled: bool,
}

// The last advertised policy also governs offline scans. It can change
// independently of the immutable device identity stored with credentials.
#[derive(Serialize, Deserialize)]
struct SavedConfig {
    #[serde(flatten)]
    binding: Binding,
    #[serde(default = "Limits::legacy")]
    limits: Limits,
}

#[derive(Default, Serialize, Deserialize)]
struct Record {
    batch: Option<Uuid>,
    base: Option<Revision>,
    local: Digest,
    pending: Option<Transfer>,
    keep_copy: Option<String>,
    scan_problem: Option<String>,
    problem: Option<String>,
}

// Write-ahead states. A lost HTTP response reuses exactly the same payload
// and request ID. A crash during installation retries the checked disk step.
//
// `merged` marks a commit that an automatic merge derived from `before`.
// Journals written before this flag existed read as false.
#[derive(Serialize, Deserialize)]
enum Transfer {
    Sending {
        before: Digest,
        commit: Commit,
        #[serde(default)]
        merged: bool,
    },
    Installing {
        before: Digest,
        revision: Revision,
        #[serde(default)]
        merged: bool,
    },
}

impl Record {
    /// The file changed again before a staged revision could replace it. Keep
    /// the edit and choose the base of its next merge. An acknowledged upload
    /// is that base as it is. After a merge, the snapshot that went into it
    /// is an ancestor of both the new edit and the committed revision. The
    /// older base would report this device's own accepted changes as conflicts.
    fn interrupt(&mut self, db: &Connection) -> Result<()> {
        if let Some(Transfer::Installing { before, revision, merged }) = self.pending.take() {
            if revision.digest == before {
                self.base = Some(revision);
            } else if let Some(digest) = before.filter(|_| merged) {
                let size =
                    db.query_row("SELECT length(content) FROM snapshots WHERE digest=?1", [&digest], |r| r.get(0))?;
                self.base = Some(Revision { digest: Some(digest), size, ..revision });
            }
        }
        self.keep_copy = None;
        Ok(())
    }
}

impl Transfer {
    // A server restart can lower the limits while a transfer is journaled.
    // For locally encoded Base64, count the unpadded symbols without decoding a second copy.
    fn size(&self) -> u64 {
        match self {
            Self::Sending { commit, .. } => match &commit.chunks {
                Some(blocks) => blocks.iter().map(|b| b.size as u64).sum(),
                None => commit.content.as_deref().map_or(0, |s| s.trim_end_matches('=').len() as u64 * 3 / 4),
            },
            Self::Installing { revision, .. } => revision.size,
        }
    }
}

#[derive(Serialize, Debug)]
pub struct Status {
    pub enabled: bool,
    pub limits: Limits,
    pub pending: Vec<String>,
    pub problems: BTreeMap<String, String>,
}

pub struct Client {
    binding: Binding,
    limits: Limits,
    db: Connection,
    _lock: fs::File,
    cursor: i64,
}

fn validate(bytes: &[u8], version: Version) -> Result<()> {
    LeoMerge::validate(std::str::from_utf8(bytes)?, version).map_err(|e| format!("{e:?}").into())
}

fn cache(db: &Connection, data: &[u8]) -> Result<String> {
    let digest = hash(data);
    let tx = db.unchecked_transaction()?;
    tx.execute("INSERT OR IGNORE INTO snapshots(digest,content) VALUES (?1,?2)", params![digest, data])?;
    Cache::client(&tx).index(&digest, data)?;
    tx.commit()?;
    Ok(digest)
}

fn snapshot(db: &Connection, digest: &str) -> Result<Vec<u8>> {
    let bytes: Vec<u8> = db.query_row("SELECT content FROM snapshots WHERE digest=?1", [digest], |r| r.get(0))?;
    if hash(&bytes) != digest {
        return Err("local snapshot is corrupt".into());
    }
    Ok(bytes)
}

fn save(db: &Connection, path: &str, record: &Record) -> Result<()> {
    db.execute(
        "INSERT INTO files(path,state) VALUES (?1,?2)
        ON CONFLICT(path) DO UPDATE SET state=excluded.state WHERE state<>excluded.state",
        params![path, serde_json::to_string(record)?],
    )?;
    Ok(())
}
fn load(db: &Connection, path: &str) -> Result<Record> {
    let row: Option<String> = db.query_row("SELECT state FROM files WHERE path=?1", [path], |r| r.get(0)).optional()?;
    Ok(match row {
        Some(json) => serde_json::from_str(&json)?,
        None => Record::default(),
    })
}
fn paths(db: &Connection) -> Result<BTreeSet<String>> {
    let mut q = db.prepare("SELECT path FROM files")?;
    Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// Snapshots are a local cache. Keep the ones a record still names: its merge
/// base, the scanned file and both sides of a journaled transfer. Every save
/// otherwise leaves one more full copy of the file in the state directory.
fn unused_snapshots(db: &Connection) -> Result<Vec<String>> {
    let mut keep = BTreeSet::new();
    let mut records = db.prepare("SELECT state FROM files")?;
    for json in records.query_map([], |row| row.get::<_, String>(0))? {
        let record: Record = serde_json::from_str(&json?)?;
        keep.extend(record.base.and_then(|b| b.digest));
        keep.extend(record.local);
        match record.pending {
            Some(Transfer::Sending { before, commit, .. }) => keep.extend(before.into_iter().chain(commit.digest)),
            Some(Transfer::Installing { before, revision, .. }) => {
                keep.extend(before.into_iter().chain(revision.digest))
            }
            None => {}
        }
    }
    // Only scan the keys. Don't load snapshot contents or retained block layouts.
    let mut unused = Vec::new();
    let mut keys = db.prepare("SELECT digest FROM snapshots")?;
    for key in keys.query_map([], |row| row.get::<_, String>(0))? {
        let digest = key?;
        if !keep.contains(&digest) {
            unused.push(digest);
        }
    }
    Ok(unused)
}

fn prune(db: &Connection) -> Result<()> {
    let unused = unused_snapshots(db)?;
    if unused.is_empty() {
        return Ok(());
    }
    let tx = db.unchecked_transaction()?;
    Cache::client(&tx).forget(&unused)?;
    {
        let mut delete = tx.prepare("DELETE FROM snapshots WHERE digest=?1")?;
        for digest in unused {
            delete.execute([digest])?;
        }
    }
    tx.commit()?;
    // SQLite reuses freed pages but does not return them. Compact once most of
    // a large file is free, as after the first cleanup of an older directory.
    let pragma = |name: &str| db.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0));
    let (free, pages, size) = (pragma("freelist_count")?, pragma("page_count")?, pragma("page_size")?);
    if free * 2 > pages && free * size > 32 * 1024 * 1024 {
        db.execute_batch("VACUUM")?;
    }
    Ok(())
}

fn lock(state: &Path) -> Result<fs::File> {
    let file = fs::OpenOptions::new().write(true).create(true).truncate(false).open(state.join("client.lock"))?;
    file.try_lock().map_err(|_| "another client owns this state directory")?;
    Ok(file)
}

impl Client {
    // Journal a small recipe referencing the already durable snapshot. A retry
    // must never reconstruct an in-flight upload from the live workspace file.
    fn proposal(&self, file_id: Uuid, path: String, expected: i64, data: Option<&[u8]>) -> Result<Commit> {
        let Some(bytes) = data else {
            return Ok(Commit::new(file_id, path, expected, None));
        };
        let digest = hash(bytes);
        let cache = Cache::client(&self.db);
        let blocks = match cache.layout(&digest)? {
            Some(layout) => layout,
            None => {
                // An existing journal/snapshot may predate chunk support.
                let tx = self.db.unchecked_transaction()?;
                let blocks = Cache::client(&tx).index(&digest, bytes)?;
                tx.commit()?;
                blocks
            }
        };
        Ok(Commit {
            file_id,
            path,
            expected,
            request_id: Uuid::new_v4(),
            delete: false,
            digest: Some(digest),
            chunks: Some(blocks),
            content: None,
        })
    }

    /// First-contact dry run. Only metadata is fetched. No local path or
    /// local content is sent to the service.
    pub fn preview(root: &Path, server: &str, workspace: Uuid, token: &str) -> Result<BTreeMap<String, String>> {
        Self::preview_with(root, server, workspace, token, &Scope::default())
    }
    pub fn preview_with(
        root: &Path,
        server: &str,
        workspace: Uuid,
        token: &str,
        scope: &Scope,
    ) -> Result<BTreeMap<String, String>> {
        scope.check()?;
        let root = root.canonicalize()?;
        let mut names = files::list(&root, scope)?;
        let remote = Remote::new(server, token)?;
        let identity = remote.info()?.identity;
        if identity.workspace_id != workspace {
            return Err("wrong workspace".into());
        }
        let manifest = remote.manifest(&identity)?;
        let limits = manifest.limits;
        let heads = index(manifest, scope)?;
        let local = names.clone();
        names.extend(heads.keys().cloned());
        check_names(&names)?;
        let mut result = BTreeMap::new();
        let mut edges = groups::Links::new();
        let mut sizes = BTreeMap::new();
        let mut batches = BTreeMap::new();
        for path in names {
            if let Some(batch) = heads.get(&path).and_then(|h| h.batch) {
                groups::link(&mut edges, &path, batches.entry(batch).or_insert_with(|| path.clone()));
            }
            if let Some(head) = heads.get(&path)
                && let Err(err) = files::check_size(head.size, limits)
            {
                result.insert(path, err.to_string());
                continue;
            }
            let data = match files::read(&root, &path, limits) {
                Err(e) if files::oversized(&*e) => {
                    result.insert(path, e.to_string());
                    continue;
                }
                other => other?,
            };
            let size = data.as_ref().map_or_else(|| heads.get(&path).map_or(0, |h| h.size), |b| b.len() as u64);
            sizes.insert(path.clone(), size);
            let action = match (data, heads.get(&path)) {
                (None, Some(r)) if r.digest.is_some() => "download".into(),
                (None, _) => "absent".into(),
                (Some(bytes), head) => match content::preview(scope, &path, &bytes, &local) {
                    Err(e) => e.to_string(),
                    Ok(deps) => {
                        for dep in deps {
                            groups::link(&mut edges, &path, &dep);
                        }
                        match head {
                            None => "upload".into(),
                            Some(h) if h.digest == Some(hash(&bytes)) => "identical".into(),
                            _ => "no common version; preserve both copies".into(),
                        }
                    }
                },
            };
            result.insert(path, action);
        }
        let mut unseen = edges.keys().cloned().collect::<BTreeSet<_>>();
        while let Some(start) = unseen.pop_first() {
            let members = groups::component(&mut edges, &mut unseen, start);
            // A missing size means read() already reported a file over the limit.
            let bytes = members.iter().map(|p| sizes.get(p).copied().unwrap_or(u64::MAX));
            if let Err(e) = content::check_sizes(limits, bytes) {
                for p in members {
                    result.insert(p, e.to_string());
                }
            }
        }
        Ok(result)
    }
    /// No implicit discovery. A different URL, root or workspace needs its own
    /// binding. Credentials are supplied per call and are not persisted here.
    pub fn enable(state: &Path, root: &Path, server: &str, workspace: Uuid, token: &str) -> Result<Self> {
        Self::enable_with(state, root, server, workspace, token, Scope::default())
    }
    pub fn enable_with(
        state: &Path,
        root: &Path,
        server: &str,
        workspace: Uuid,
        token: &str,
        scope: Scope,
    ) -> Result<Self> {
        scope.check()?;
        let root = root.canonicalize()?;
        if !root.is_dir() || !state.is_dir() || state.canonicalize()?.starts_with(&root) {
            return Err("choose an existing state directory outside the workspace".into());
        }
        let guard = lock(state)?;
        let path = state.join("client.db");
        if path.try_exists()? {
            return Err("already configured; use a separate state directory".into());
        }
        let info = Remote::new(server, token)?.info()?;
        let identity = info.identity;
        let limits = info.limits;
        if identity.workspace_id != workspace {
            return Err("token belongs to a different workspace".into());
        }
        let binding = Binding { scope, root, server: server.into(), identity, enabled: true };
        let db = Connection::open(path)?;
        db.execute_batch(
            "BEGIN;
            CREATE TABLE binding (id INTEGER PRIMARY KEY CHECK(id=1), config TEXT NOT NULL);
            CREATE TABLE snapshots (digest TEXT PRIMARY KEY, content BLOB NOT NULL);
            CREATE TABLE files (path TEXT PRIMARY KEY, state TEXT NOT NULL);
            CREATE INDEX by_identity ON files(json_extract(state,'$.base.file_id'));",
        )?;
        leo_sync_blocks::init_client(&db)?;
        let config = SavedConfig { binding: binding.clone(), limits };
        db.execute("INSERT INTO binding VALUES(1,?1)", [serde_json::to_string(&config)?])?;
        db.execute_batch("COMMIT;")?;
        Ok(Self { binding, limits, db, _lock: guard, cursor: 0 })
    }

    pub fn open(state: &Path) -> Result<Self> {
        let path = state.join("client.db");
        if !path.is_file() {
            return Err("sync is not configured".into());
        }
        let guard = lock(state)?;
        let db = Connection::open(path)?;
        leo_sync_blocks::init_client(&db)?;
        let json: String = db.query_row("SELECT config FROM binding WHERE id=1", [], |r| r.get(0))?;
        let SavedConfig { binding, limits } = serde_json::from_str(&json)?;
        limits.validate()?;
        if state.canonicalize()?.starts_with(&binding.root) {
            return Err("state inside workspace".into());
        }
        Ok(Self { binding, limits, db, _lock: guard, cursor: 0 })
    }

    pub fn set_enabled(&mut self, enabled: bool) -> Result<()> {
        self.binding.enabled = enabled;
        self.save_config()
    }

    fn save_config(&self) -> Result<()> {
        let config = SavedConfig { binding: self.binding.clone(), limits: self.limits };
        self.db.execute("UPDATE binding SET config=?1 WHERE id=1", [serde_json::to_string(&config)?])?;
        Ok(())
    }

    pub fn status(&self) -> Result<Status> {
        let mut status =
            Status { enabled: self.binding.enabled, limits: self.limits, pending: vec![], problems: BTreeMap::new() };
        for path in paths(&self.db)? {
            let record = load(&self.db, &path)?;
            if record.pending.is_some() || record.local.as_ref() != record.base.as_ref().and_then(|b| b.digest.as_ref())
            {
                status.pending.push(path.clone());
            }
            if let Some(error) = record.scan_problem.or(record.problem) {
                status.problems.insert(path, error);
            }
        }
        Ok(status)
    }

    /// No HTTP here. Commit the entire directory scan or none of it.
    pub fn scan(&mut self) -> Result<()> {
        self.scan_disk()?;
        let _ = prune(&self.db);
        Ok(())
    }

    fn scan_disk(&mut self) -> Result<()> {
        if !self.binding.enabled {
            return Err("sync disabled".into());
        }
        let root = &self.binding.root;
        let disk = files::list(root, &self.binding.scope)?;
        let tx = self.db.transaction()?;
        let known = paths(&tx)?;
        for path in disk.union(&known) {
            let mut record = load(&tx, path)?;
            let bytes = match files::read(root, path, self.limits) {
                // Keep the last known snapshot. Treating a skipped file as
                // absent would turn a size limit into a remote deletion.
                Err(e) if files::oversized(&*e) => {
                    record.scan_problem = Some(e.to_string());
                    save(&tx, path, &record)?;
                    continue;
                }
                other => other?,
            };
            if disk.contains(path) != bytes.is_some() {
                return Err("workspace changed during scan".into());
            }
            let digest = bytes.as_deref().map(hash);
            if let (Some(d), Some(data)) = (&digest, bytes) {
                let cache = Cache::client(&tx);
                if !cache.indexed(d)? {
                    tx.execute("INSERT OR IGNORE INTO snapshots(digest,content) VALUES (?1,?2)", params![d, data])?;
                    cache.index(d, &data)?;
                }
            }
            if record.scan_problem.take().is_some() || record.local != digest {
                record.local = digest;
                record.problem = None;
                save(&tx, path, &record)?;
            }
        }
        if files::list(root, &self.binding.scope)? != disk {
            return Err("workspace changed during scan".into());
        }
        tx.commit()?;
        Ok(())
    }

    /// One explicit sync pass. A conflict never prevents unrelated files
    /// from advancing. Failed transfers remain journaled for the next pass.
    pub fn sync(&mut self, token: &str) -> Result<Status> {
        self.synchronize(token, None)
    }

    fn synchronize(&mut self, token: &str, editor: Option<&mut desktop::Plan>) -> Result<Status> {
        self.scan_disk()?;
        let result = self.transfer(token, editor);
        // A committed scan creates snapshots even if fetching the manifest fails.
        // Cleanup must neither mask the original error nor invalidate the journal.
        let _ = prune(&self.db);
        result?;
        self.status()
    }

    fn transfer(&mut self, token: &str, mut editor: Option<&mut desktop::Plan>) -> Result<()> {
        if let Some(plan) = &editor {
            plan.cancel.check()?;
        }
        let mut remote = Remote::new(&self.binding.server, token)?;
        if let Some(plan) = &editor {
            remote.cancel = plan.cancel.clone();
        }
        let manifest = remote.manifest(&self.binding.identity)?;
        if manifest.limits != self.limits {
            self.limits = manifest.limits;
            self.save_config()?;
            self.scan_disk()?;
        }
        self.cursor = manifest.files.iter().map(|r| r.revision).max().unwrap_or(0);
        let mut heads = index(manifest, &self.binding.scope)?;
        let mut names = paths(&self.db)?;
        names.extend(heads.keys().cloned());
        check_names(&names)?;
        self.sync_groups(&remote, &mut names, &heads, editor.as_deref_mut())?;
        for name in names {
            if let Some(plan) = &editor {
                plan.cancel.check()?;
            }
            let mut record = load(&self.db, &name)?;
            if record.scan_problem.is_some() {
                continue;
            }
            if let Some(plan) = editor.as_deref_mut()
                && plan.skip(&name, &record, heads.get(&name))
            {
                continue;
            }
            let result = self.reconcile(&name, &mut record, &remote, &mut heads, editor.as_deref_mut());
            if let Some(plan) = editor.as_deref_mut() {
                if result.is_ok() && matches!(record.pending, Some(Transfer::Installing { .. })) {
                    plan.ready.push(name.clone());
                }
                if let Some(head) = heads.get(&name) {
                    plan.versions.insert(name.clone(), head.revision);
                }
            }
            record.problem = result.err().map(|e| e.to_string());
            save(&self.db, &name, &record)?;
        }
        Ok(())
    }

    /// Foreground development mode, opt-in only. Release the state lock
    /// between passes so status and disable are available while waiting.
    pub fn watch(state: &Path, token: &str, mut report: impl FnMut(Result<Status>)) -> Result<()> {
        use std::time::Duration;
        let mut bound = None;
        loop {
            let mut client = Self::open(state)?;
            if !client.binding.enabled {
                return Ok(());
            }
            if bound.get_or_insert_with(|| client.binding.clone()) != &client.binding {
                return Err("binding changed".into());
            }
            let result = client.sync(token);
            let success = result.is_ok();
            report(result);
            let cursor = client.cursor;
            let server = client.binding.server.clone();
            drop(client);
            if success && Remote::new(&server, token)?.wait(cursor).is_ok() {
                continue;
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }

    // Never apply an old review or replay a stale manifest after a policy change.
    fn current_heads(&self, remote: &Remote) -> Result<BTreeMap<String, Revision>> {
        let manifest = remote.manifest(&self.binding.identity)?;
        if manifest.limits != self.limits {
            return Err("server limits changed; sync again".into());
        }
        index(manifest, &self.binding.scope)
    }

    fn reconcile(
        &self,
        path: &str,
        record: &mut Record,
        remote: &Remote,
        heads: &mut BTreeMap<String, Revision>,
        mut editor: Option<&mut desktop::Plan>,
    ) -> Result<()> {
        let mut stale_retries = 0;
        loop {
            if let Some(plan) = &editor {
                plan.cancel.check()?;
            }
            if let Some(transfer) = &record.pending {
                files::check_size(transfer.size(), self.limits)?;
            }
            if let Some(Transfer::Sending { before, commit, merged }) = &record.pending {
                match remote.commit(&self.db, commit, &self.binding.identity)? {
                    Some(revision) => {
                        if heads.get(path).is_none_or(|head| head.revision < revision.revision) {
                            heads.insert(path.into(), revision.clone());
                        }
                        record.pending =
                            Some(Transfer::Installing { before: before.clone(), revision, merged: *merged });
                    }
                    None => {
                        record.pending = None;
                        save(&self.db, path, record)?;
                        stale_retries += 1;
                        if stale_retries >= 8 {
                            return Err("concurrent changes; retry on next pass".into());
                        }
                        *heads = self.current_heads(remote)?;
                        if let Some(plan) = editor.as_deref_mut()
                            && plan.skip(path, record, heads.get(path))
                        {
                            return Ok(());
                        }
                        let mut names = paths(&self.db)?;
                        names.extend(heads.keys().cloned());
                        check_names(&names)?;
                    }
                }
                save(&self.db, path, record)?;
                continue;
            }
            if let Some(Transfer::Installing { before, revision, .. }) = &record.pending {
                let actual = files::digest(&self.binding.root, path)?;
                if actual != revision.digest {
                    if actual != *before {
                        // A new local edit arrived. Keep the scanned snapshot
                        // until the next scan persists the newer bytes and
                        // their hash together.
                        record.interrupt(&self.db)?;
                        save(&self.db, path, record)?;
                        return Err("edited during sync; rescan before continuing".into());
                    }
                    // Only the editor thread can confirm that this document
                    // is still clean and no headline/IME draft is active.
                    if editor.is_some() {
                        return Ok(());
                    }
                    let data = revision.digest.as_deref().map(|d| snapshot(&self.db, d)).transpose()?;
                    self.install_copy(&record.keep_copy, before)?;
                    files::install(&self.binding.root, path, before, data.as_deref())?;
                }
                if files::digest(&self.binding.root, path)? != revision.digest {
                    return Err("edited while applying revision".into());
                }
                record.local = revision.digest.clone();
                record.base = Some(revision.clone());
                record.keep_copy = None;
                record.pending = None;
                save(&self.db, path, record)?;
                continue;
            }

            let head = heads.get(path);
            let base = record.base.as_ref();
            // A smaller local replacement can supersede an unchanged, formerly legal head.
            if let Some(h) = head.filter(|h| Some(*h) != base) {
                files::check_size(h.size, self.limits)?;
            }
            if let Some(old) = base {
                if head.is_none_or(|h| h.file_id != old.file_id || h.revision < old.revision) {
                    return Err("remote file moved, missing or replaced; review identity".into());
                }
            }
            if let Some(h) = head
                && self.tracked_elsewhere(h, path)?
            {
                return Err("remote rename requires review".into());
            }
            let here = record.local.as_ref();
            let there = head.and_then(|h| h.digest.as_ref());
            let ancestor = base.and_then(|b| b.digest.as_ref());
            if let Some(d) = here.filter(|_| here != ancestor) {
                validate(&snapshot(&self.db, d)?, Version::Local)?;
            }
            if here == there {
                record.base = head.cloned();
                return Ok(());
            }
            if head.is_some() && base.is_none() && here.is_some() {
                return Err("no common version; preserve both copies".into());
            }
            if here == ancestor {
                let h = head.ok_or("missing remote head")?;
                if there.is_some() {
                    let bytes = remote.download(&self.db, h)?;
                    validate(&bytes, Version::Remote)?;
                    cache(&self.db, &bytes)?;
                }
                record.pending =
                    Some(Transfer::Installing { before: record.local.clone(), revision: h.clone(), merged: false });
            } else {
                let merged = there != ancestor;
                let data = if !merged {
                    if head.is_some() && there.is_none() {
                        return Err("deleted path requires explicit restore".into());
                    }
                    here.map(|d| snapshot(&self.db, d)).transpose()?
                } else {
                    let (Some(b), Some(l), Some(_)) = (ancestor, here, there) else {
                        return Err("delete versus edit; preserve both versions".into());
                    };
                    let base_bytes = snapshot(&self.db, b)?;
                    let local_bytes = snapshot(&self.db, l)?;
                    let remote_bytes = remote.download(&self.db, head.unwrap())?;
                    let xml = LeoMerge::merge(
                        MergeBase::Xml(std::str::from_utf8(&base_bytes)?),
                        std::str::from_utf8(&local_bytes)?,
                        std::str::from_utf8(&remote_bytes)?,
                    )
                    .map_err(|e| serde_json::to_string(&e).unwrap())?;
                    files::check_size(xml.len() as u64, self.limits)?;
                    cache(&self.db, xml.as_bytes())?;
                    Some(xml.into_bytes())
                };
                if files::digest(&self.binding.root, path)? != record.local {
                    return Err("edited before upload; rescan before continuing".into());
                }
                let id = head.map_or_else(Uuid::new_v4, |h| h.file_id);
                let commit = self.proposal(id, path.into(), head.map_or(0, |h| h.revision), data.as_deref())?;
                record.pending = Some(Transfer::Sending { before: record.local.clone(), commit, merged });
            }
            save(&self.db, path, record)?;
        }
    }

    fn install_copy(&self, copy: &Option<String>, before: &Digest) -> Result<()> {
        if let Some(copy) = copy {
            let digest = before.as_deref().ok_or("missing local copy")?;
            if &files::digest(&self.binding.root, copy)? != before {
                files::install(&self.binding.root, copy, &None, Some(&snapshot(&self.db, digest)?))?;
            }
        }
        Ok(())
    }

    fn tracked_elsewhere(&self, head: &Revision, path: &str) -> Result<bool> {
        Ok(self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM files WHERE path<>?1
            AND json_extract(state,'$.base.file_id')=?2)",
            params![path, head.file_id.to_string()],
            |r| r.get(0),
        )?)
    }
}

fn index(m: Manifest, scope: &Scope) -> Result<BTreeMap<String, Revision>> {
    let mut map = BTreeMap::new();
    for entry in m.files {
        path_key(&entry.path)?;
        if !scope.allows(&entry.path) {
            continue;
        }
        if entry.revision <= 0 || map.insert(entry.path.clone(), entry).is_some() {
            return Err("invalid manifest".into());
        }
    }
    Ok(map)
}

fn check_names(names: &BTreeSet<String>) -> Result<()> {
    let mut keys = BTreeSet::new();
    for path in names {
        let key = path_key(path)?;
        if !keys.insert(key) {
            return Err("non-portable case or Unicode collision".into());
        }
    }
    for key in &keys {
        if key.match_indices('/').any(|(i, _)| keys.contains(&key[..i])) {
            return Err("file/directory collision".into());
        }
    }
    Ok(())
}
