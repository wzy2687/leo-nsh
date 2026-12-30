//! A successful commit publishes an immutable revision, content and its new
//! head together. No client-supplied path is ever used as a server filename.
use leo_sync_blocks::Cache;
use leo_sync_protocol::{Commit, Identity, Limits, Manifest, Revision, chunks, hash, path_key};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{path::Path, time::Duration};
use uuid::Uuid;

#[derive(Debug)]
pub enum Error {
    Invalid(&'static str),
    Unauthorized,
    NotFound,
    Conflict(&'static str, i64),
    Database(rusqlite::Error),
    Unavailable,
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}
impl From<leo_sync_blocks::Error> for Error {
    fn from(e: leo_sync_blocks::Error) -> Self {
        match e {
            leo_sync_blocks::Error::Invalid(s) => Error::Invalid(s),
            leo_sync_blocks::Error::Sql(e) => Error::Database(e),
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;
pub struct Store {
    db: Connection,
    pub limits: Limits,
}

#[cfg(test)]
mod tests;

const COLUMNS: &str = "v.rev,v.file,v.path,v.digest,v.size,v.device,v.request,v.created,
    (SELECT batch FROM batches WHERE rev=v.rev)";
fn revision(row: &rusqlite::Row) -> rusqlite::Result<Revision> {
    Ok(Revision {
        batch: row.get(8)?,
        revision: row.get(0)?,
        file_id: row.get(1)?,
        path: row.get(2)?,
        digest: row.get(3)?,
        size: row.get(4)?,
        device_id: row.get(5)?,
        request_id: row.get(6)?,
        created_at: row.get(7)?,
    })
}

impl Store {
    pub fn open(dir: &Path, init: bool) -> Result<Self> {
        let path = dir.join("sync.db");
        if !init && !path.is_file() {
            return Err(Error::Invalid("initialize the data directory first"));
        }
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;")?;
        if init || !db.table_exists(None, "batches")? {
            db.execute_batch(include_str!("schema.sql"))?;
        }
        leo_sync_blocks::init(&db)?;
        Ok(Self { db, limits: Limits::default() })
    }

    pub fn create_workspace(&self, name: &str) -> Result<Uuid> {
        let id = Uuid::new_v4();
        self.db.execute("INSERT INTO workspaces(id,name) VALUES (?1,?2)", params![id, name])?;
        Ok(id)
    }

    pub fn register(&self, workspace: Uuid, name: &str) -> Result<(Uuid, String)> {
        let id = Uuid::new_v4();
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        self.db.execute(
            "INSERT INTO devices(id, workspace, name, token_hash) VALUES (?1,?2,?3,?4)",
            params![id, workspace, name, hash(token.as_bytes())],
        )?;
        Ok((id, token))
    }

    pub fn revoke(&self, device: Uuid) -> Result<()> {
        let n = self.db.execute("UPDATE devices SET token_hash=NULL WHERE id=?1", [device])?;
        if n == 0 {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    pub fn inventory(&self) -> Result<Vec<serde_json::Value>> {
        let mut stmt = self.db.prepare(
            "SELECT w.id,w.name,d.id,d.name,d.token_hash IS NOT NULL
            FROM workspaces w LEFT JOIN devices d ON w.id=d.workspace ORDER BY w.name,d.name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(serde_json::json!({
                "workspace_id":r.get::<_,Uuid>(0)?, "workspace":r.get::<_,String>(1)?,
                "device_id":r.get::<_,Option<Uuid>>(2)?, "device":r.get::<_,Option<String>>(3)?,
                "active":r.get::<_,bool>(4)?
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn authenticate(&self, digest: &str) -> Result<Identity> {
        self.db
            .query_row("SELECT workspace,id FROM devices WHERE token_hash=?1", [digest], |r| {
                Ok(Identity { workspace_id: r.get(0)?, device_id: r.get(1)? })
            })
            .optional()?
            .ok_or(Error::Unauthorized)
    }

    pub fn manifest(&self, identity: Identity) -> Result<Manifest> {
        let mut stmt = self.db.prepare(&format!(
            "SELECT {COLUMNS} FROM heads h
            JOIN versions v ON v.rev=h.rev WHERE h.workspace=?1 ORDER BY h.path_key"
        ))?;
        let files = stmt.query_map([identity.workspace_id], revision)?.collect::<rusqlite::Result<_>>()?;
        Ok(Manifest { identity, files, limits: self.limits, chunk_protocol: chunks::VERSION })
    }

    pub fn latest(&self, identity: Identity) -> Result<i64> {
        Ok(self.db.query_row(
            "SELECT coalesce(max(rev),0) FROM versions WHERE workspace=?1",
            [identity.workspace_id],
            |r| r.get(0),
        )?)
    }

    pub fn history(&self, identity: Identity, file: Uuid) -> Result<Vec<Revision>> {
        let mut stmt = self.db.prepare(&format!(
            "SELECT {COLUMNS} FROM versions v
            WHERE workspace=?1 AND file=?2 ORDER BY rev DESC"
        ))?;
        let rows = stmt.query_map(params![identity.workspace_id, file], revision)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn download(&self, identity: Identity, rev: i64) -> Result<Vec<u8>> {
        self.db
            .query_row(
                "SELECT o.content FROM versions v JOIN objects o ON o.digest=v.digest
             WHERE v.workspace=?1 AND v.rev=?2",
                params![identity.workspace_id, rev],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound)
    }

    pub fn layout(&self, id: Identity, rev: i64) -> Result<Vec<chunks::Block>> {
        let digest: String = self
            .db
            .query_row(
                "SELECT digest FROM versions WHERE workspace=?1 AND rev=?2 AND digest IS NOT NULL",
                params![id.workspace_id, rev],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound)?;
        if let Some(layout) = Cache::server(&self.db, id.workspace_id).layout(&digest)? {
            return Ok(layout);
        }
        // A pre-upgrade revision is indexed lazily, without rewriting history.
        let bytes = self.download(id.clone(), rev)?;
        if hash(&bytes) != digest {
            return Err(Error::Invalid("stored file hash mismatch"));
        }
        let tx = self.db.unchecked_transaction()?;
        let layout = Cache::server(&tx, id.workspace_id).index(&digest, &bytes)?;
        tx.commit()?;
        Ok(layout)
    }

    pub fn missing(&self, id: Identity, ids: &[String], bases: &[i64]) -> Result<Vec<String>> {
        if ids.len() > chunks::QUERY || bases.len() > leo_sync_protocol::MAX_MEMBERS {
            return Err(Error::Invalid("too many chunk IDs or bases"));
        }
        // Build the previous version's index on demand after an upgrade, so
        // even the first post-upgrade edit can reuse its unchanged blocks.
        let cache = Cache::server(&self.db, id.workspace_id);
        let mut q = self
            .db
            .prepare_cached("SELECT digest FROM versions WHERE workspace=?1 AND rev=?2 AND digest IS NOT NULL")?;
        for &rev in bases {
            let digest: Option<String> = q.query_row(params![id.workspace_id, rev], |r| r.get(0)).optional()?;
            if let Some(digest) = digest
                && !cache.indexed(&digest)?
            {
                self.layout(id.clone(), rev)?;
            }
        }
        Ok(cache.missing(ids)?)
    }

    pub fn stage(&self, id: Identity, packet: &[u8]) -> Result<()> {
        Ok(Cache::server(&self.db, id.workspace_id).stage(packet, None)?)
    }

    pub fn fetch(&self, id: Identity, ids: &[String]) -> Result<Vec<u8>> {
        Ok(Cache::server(&self.db, id.workspace_id).packet(ids)?)
    }

    pub fn commit(&mut self, identity: Identity, c: Commit) -> Result<Revision> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (rev, fresh) = Self::append(&tx, &identity, self.limits, c, None)?;
        if !fresh && rev.batch.is_some() {
            return Err(Error::Conflict("group_required", rev.revision));
        }
        tx.commit()?;
        Ok(rev)
    }

    pub fn group(&self, identity: Identity, rev: i64) -> Result<Vec<Revision>> {
        let mut stmt = self.db.prepare(&format!(
            "SELECT {COLUMNS} FROM versions v WHERE v.workspace=?1 AND
            (v.rev=?2 OR v.rev IN (SELECT rev FROM batches WHERE batch=(SELECT batch FROM batches WHERE rev=?2)))
            ORDER BY v.rev"
        ))?;
        let rows =
            stmt.query_map(params![identity.workspace_id, rev], revision)?.collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.is_empty() {
            return Err(Error::NotFound);
        }
        Ok(rows)
    }

    pub fn batch(&mut self, identity: Identity, items: Vec<Commit>) -> Result<Vec<Revision>> {
        use leo_sync_protocol::MAX_MEMBERS;
        use std::collections::HashSet;
        let ids: HashSet<_> = items.iter().map(|c| c.file_id).collect();
        if items.is_empty() || items.len() > MAX_MEMBERS || items.len() != ids.len() {
            return Err(Error::Invalid("invalid group membership"));
        }
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut results = Vec::with_capacity(items.len());
        let mut fresh = None;
        let mut size = 0;
        for c in items {
            let (mut r, new) = Self::append(&tx, &identity, self.limits, c, Some(&ids))?;
            if *fresh.get_or_insert(new) != new {
                return Err(Error::Conflict("mixed_replay", r.revision));
            }
            size += r.size;
            if size > self.limits.group_bytes() as u64 {
                return Err(Error::Invalid("group too large"));
            }
            let first = results.first().map_or(r.revision, |v: &Revision| v.revision);
            if new && ids.len() > 1 {
                tx.execute("INSERT INTO batches(rev,batch) VALUES(?1,?2)", params![r.revision, first])?;
                r.batch = Some(first);
            } else if !new && r.batch != (ids.len() > 1).then_some(first) {
                return Err(Error::Conflict("mixed_replay", r.revision));
            }
            results.push(r);
        }
        if fresh == Some(false) && results[0].batch.is_some() {
            let count: usize =
                tx.query_row("SELECT count(*) FROM batches WHERE batch=?1", [results[0].revision], |r| r.get(0))?;
            if count != results.len() {
                return Err(Error::Conflict("incomplete_replay", results[0].revision));
            }
        }
        tx.commit()?;
        Ok(results)
    }

    fn append(
        tx: &Connection,
        identity: &Identity,
        limits: Limits,
        c: Commit,
        members: Option<&std::collections::HashSet<Uuid>>,
    ) -> Result<(Revision, bool)> {
        let blocks = Cache::server(tx, identity.workspace_id);
        let (size, content) = if let Some(layout) = &c.chunks {
            c.validate_header().map_err(Error::Invalid)?;
            let digest =
                c.digest.as_deref().filter(|s| chunks::valid_id(s)).ok_or(Error::Invalid("missing file digest"))?;
            if c.delete || c.content.is_some() {
                return Err(Error::Invalid("ambiguous chunk commit"));
            }
            let size = chunks::size(layout, limits.file_bytes()).map_err(Error::Invalid)?;
            // A previously verified, immutable member in this workspace can
            // be reused without rebuilding it during a group edit or retry.
            let content = if blocks.layout(digest)?.as_ref() == Some(layout) {
                None
            } else {
                Some(blocks.assemble(layout, digest, limits.file_bytes())?)
            };
            (size, content)
        } else {
            let content = c.verify(limits).map_err(Error::Invalid)?;
            (content.as_ref().map_or(0, Vec::len), content)
        };
        let key = path_key(&c.path).map_err(Error::Invalid)?;
        let ws = identity.workspace_id;
        // Check receipts before the version comparison: the original reply
        // may have been lost and other devices may have committed since.
        let receipt = tx
            .query_row(
                &format!(
                    "SELECT {COLUMNS},v.expected FROM versions v
            WHERE workspace=?1 AND device=?2 AND request=?3"
                ),
                params![ws, identity.device_id, c.request_id],
                |r| Ok((revision(r)?, r.get::<_, i64>(9)?)),
            )
            .optional()?;
        if let Some((prev, expected)) = receipt {
            if prev.file_id != c.file_id || prev.path != c.path || prev.digest != c.digest || expected != c.expected {
                return Err(Error::Conflict("request_id_reused", prev.revision));
            }
            return Ok((prev, false));
        }
        let current = tx
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM heads h JOIN versions v ON h.rev=v.rev
            WHERE h.workspace=?1 AND h.file=?2"
                ),
                params![ws, c.file_id],
                revision,
            )
            .optional()?;
        let actual = current.as_ref().map_or(0, |v| v.revision);
        if actual != c.expected {
            return Err(Error::Conflict("stale_revision", actual));
        }
        if let Some(head) = current.as_ref() {
            if let Some(batch) = head.batch {
                let mut q =
                    tx.prepare("SELECT file FROM versions JOIN batches USING(rev) WHERE batch=?1 AND workspace=?2")?;
                for id in q.query_map(params![batch, ws], |r| r.get::<_, Uuid>(0))? {
                    let id = id?;
                    if !members.is_some_and(|set| set.contains(&id)) {
                        return Err(Error::Conflict("group_required", actual));
                    }
                }
            }
            if c.delete && (head.path != c.path || (head.digest.is_none() && head.batch.is_none())) {
                return Err(Error::Conflict("invalid_delete", actual));
            }
        }

        // Reserve tombstone names too. Only a participant with the exact
        // deletion revision and original file ID can restore a deleted path.
        let occupied = tx
            .query_row(
                "SELECT rev FROM heads WHERE workspace=?1 AND file<>?2 AND
            (path_key=?3 OR instr(path_key,?3||'/')=1 OR instr(?3,path_key||'/')=1) LIMIT 1",
                params![ws, c.file_id, key],
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        if let Some(rev) = occupied {
            return Err(Error::Conflict("path_taken", rev));
        }

        if let Some(data) = content {
            tx.execute(
                "INSERT INTO objects(digest,content) VALUES (?1,?2) ON CONFLICT DO NOTHING",
                params![c.digest, data],
            )?;
            blocks.index(c.digest.as_deref().ok_or(Error::Invalid("missing digest"))?, &data)?;
        }
        tx.execute(
            "INSERT INTO versions(workspace,file,path,digest,size,device,request,expected)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![ws, c.file_id, c.path, c.digest, size, identity.device_id, c.request_id, c.expected],
        )?;
        let rev = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO heads(workspace,file,path_key,rev) VALUES(?1,?2,?3,?4)
            ON CONFLICT(workspace,file) DO UPDATE SET path_key=excluded.path_key,rev=excluded.rev",
            params![ws, c.file_id, key, rev],
        )?;
        let result = tx.query_row(&format!("SELECT {COLUMNS} FROM versions v WHERE rev=?1"), [rev], revision)?;
        Ok((result, true))
    }
}
