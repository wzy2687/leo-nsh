//! Persistent block index shared by the server and each local sync database.
//! Only incomplete transfers need extra data. Published blocks point at byte
//! ranges in immutable snapshots, retaining full compatibility with old readers.
use leo_sync_protocol::{
    chunks::{self, Block},
    hash,
};
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Debug)]
pub enum Error {
    Invalid(&'static str),
    Sql(rusqlite::Error),
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sql(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Invalid(s) => f.write_str(s),
            Error::Sql(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for Error {}
type Result<T> = std::result::Result<T, Error>;

pub fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_layouts (
        scope TEXT NOT NULL, digest TEXT NOT NULL, layout TEXT NOT NULL,
        PRIMARY KEY(scope,digest)
    );
    CREATE TABLE IF NOT EXISTS sync_chunks (
        scope TEXT NOT NULL, digest TEXT NOT NULL, size INTEGER NOT NULL,
        source TEXT, offset INTEGER, partial BLOB, touched INTEGER,
        PRIMARY KEY(scope,digest),
        CHECK ((source IS NULL) = (partial IS NOT NULL))
    );
    CREATE INDEX IF NOT EXISTS sync_partial ON sync_chunks(touched) WHERE source IS NULL;",
    )
}

/// Only clients discard full snapshots. Track the other byte ranges that can
/// serve each chunk so eviction never needs to parse unrelated layouts.
pub fn init_client(db: &Connection) -> rusqlite::Result<()> {
    init(db)?;
    if db.table_exists(None, "sync_chunk_refs")? {
        return Ok(());
    }
    // This runs both on first open and inside the enable transaction. Populate
    // the index once for existing clients. Triggers also cover writes by older
    // binaries sharing this database. Repeated blocks need only one offset.
    db.execute_batch(
        "SAVEPOINT client_refs;
        CREATE INDEX sync_by_source ON sync_chunks(scope,source) WHERE source IS NOT NULL;
        CREATE TABLE sync_chunk_refs (
            chunk TEXT NOT NULL, source TEXT NOT NULL, offset INTEGER NOT NULL,
            PRIMARY KEY(chunk,source)
        ) WITHOUT ROWID;
        CREATE INDEX refs_by_source ON sync_chunk_refs(source);
        INSERT OR IGNORE INTO sync_chunk_refs
            SELECT json_extract(b.value, '$.digest'), l.digest,
                   coalesce(sum(json_extract(b.value, '$.size')) OVER (
                       PARTITION BY l.digest ORDER BY b.key ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING), 0)
            FROM sync_layouts l, json_each(l.layout) b WHERE l.scope='';
        CREATE TRIGGER index_client_layout AFTER INSERT ON sync_layouts WHEN new.scope='' BEGIN
            INSERT OR IGNORE INTO sync_chunk_refs
                SELECT json_extract(b.value, '$.digest'), new.digest,
                       coalesce(sum(json_extract(b.value, '$.size')) OVER (
                           ORDER BY b.key ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING), 0)
                FROM json_each(new.layout) b;
        END;
        CREATE TRIGGER forget_client_layout AFTER DELETE ON sync_layouts WHEN old.scope='' BEGIN
            DELETE FROM sync_chunk_refs WHERE source=old.digest;
        END;
        RELEASE client_refs;",
    )
}

pub struct Cache<'a> {
    db: &'a Connection,
    scope: String,
    table: &'static str,
}

impl<'a> Cache<'a> {
    pub fn client(db: &'a Connection) -> Self {
        Self { db, scope: String::new(), table: "snapshots" }
    }
    pub fn server(db: &'a Connection, workspace: impl ToString) -> Self {
        Self { db, scope: workspace.to_string(), table: "objects" }
    }

    pub fn indexed(&self, digest: &str) -> Result<bool> {
        let mut lookup = self.db.prepare_cached("SELECT 1 FROM sync_layouts WHERE scope=?1 AND digest=?2")?;
        Ok(lookup.exists(params![self.scope, digest])?)
    }

    pub fn layout(&self, digest: &str) -> Result<Option<Vec<Block>>> {
        let json: Option<String> = self
            .db
            .query_row(
                "SELECT layout FROM sync_layouts WHERE scope=?1 AND digest=?2",
                params![self.scope, digest],
                |r| r.get(0),
            )
            .optional()?;
        json.map(|s| serde_json::from_str(&s).map_err(|_| Error::Invalid("invalid stored layout"))).transpose()
    }

    /// Called inside the transaction storing the immutable full snapshot.
    pub fn index(&self, digest: &str, bytes: &[u8]) -> Result<Vec<Block>> {
        if let Some(layout) = self.layout(digest)? {
            return Ok(layout);
        }
        let layout = chunks::layout(bytes);
        self.point(digest, &layout)?;
        let json = serde_json::to_string(&layout).map_err(|_| Error::Invalid("invalid layout"))?;
        self.db.execute("INSERT INTO sync_layouts VALUES(?1,?2,?3)", params![self.scope, digest, json])?;
        Ok(layout)
    }

    // The first snapshot to contain a block serves it. A staged copy gives way.
    fn point(&self, digest: &str, layout: &[Block]) -> Result<()> {
        let mut insert = self.db.prepare_cached(
            "INSERT INTO sync_chunks(scope,digest,size,source,offset) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(scope,digest) DO UPDATE SET source=excluded.source, offset=excluded.offset,
             size=excluded.size, partial=NULL, touched=NULL WHERE source IS NULL",
        )?;
        let mut offset = 0;
        for b in layout {
            insert.execute(params![self.scope, b.digest, b.size, digest, offset])?;
            offset += b.size;
        }
        Ok(())
    }

    /// Remove all obsolete layouts before selecting replacement sources, so a
    /// shared block changes hands at most once per cleanup transaction.
    pub fn forget(&self, unused: &[String]) -> Result<()> {
        if !self.scope.is_empty() || self.db.is_autocommit() {
            return Err(Error::Invalid("snapshot cleanup requires a client transaction"));
        }
        let mut remove = self.db.prepare_cached("DELETE FROM sync_layouts WHERE scope='' AND digest=?1")?;
        for digest in unused {
            remove.execute([digest])?;
        }
        let mut drop_unique = self.db.prepare_cached(
            "DELETE FROM sync_chunks WHERE scope='' AND source=?1
             AND NOT EXISTS(SELECT 1 FROM sync_chunk_refs WHERE chunk=sync_chunks.digest)",
        )?;
        let mut reassign = self.db.prepare_cached(
            "UPDATE sync_chunks SET (source,offset)=(
                SELECT source,offset FROM sync_chunk_refs WHERE chunk=sync_chunks.digest LIMIT 1
             ) WHERE scope='' AND source=?1",
        )?;
        for digest in unused {
            drop_unique.execute([digest])?;
            reassign.execute([digest])?;
        }
        Ok(())
    }

    pub fn missing(&self, ids: &[String]) -> Result<Vec<String>> {
        let mut lookup = self.db.prepare_cached("SELECT 1 FROM sync_chunks WHERE scope=?1 AND digest=?2 AND (source IS NOT NULL OR touched >= unixepoch()-604800)")?;
        let mut need = Vec::new();
        for id in ids {
            if !chunks::valid_id(id) {
                return Err(Error::Invalid("invalid chunk digest"));
            }
            if !lookup.exists(params![self.scope, id])? {
                need.push(id.clone());
            }
        }
        Ok(need)
    }

    /// Decode and authenticate the complete packet before acknowledging any part.
    pub fn stage(&self, packet: &[u8], expected: Option<&[String]>) -> Result<()> {
        let items = chunks::decode(packet).map_err(Error::Invalid)?;
        if let Some(ids) = expected
            && !items.iter().map(|(id, _)| id).eq(ids)
        {
            return Err(Error::Invalid("unexpected chunk response"));
        }
        let tx = self.db.unchecked_transaction()?;
        tx.execute("DELETE FROM sync_chunks WHERE source IS NULL AND touched < unixepoch()-604800", [])?;
        for (id, data) in items {
            tx.execute(
                "INSERT INTO sync_chunks(scope,digest,size,partial,touched) VALUES(?1,?2,?3,?4,unixepoch())
                ON CONFLICT(scope,digest) DO UPDATE SET touched=unixepoch() WHERE source IS NULL",
                params![self.scope, id, data.len(), data],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn read(&self, digest: &str, allow_partial: bool) -> Result<Vec<u8>> {
        let mut query = self
            .db
            .prepare_cached("SELECT source,offset,size,partial FROM sync_chunks WHERE scope=?1 AND digest=?2")?;
        let row = query
            .query_row(params![self.scope, digest], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<usize>>(1)?,
                    r.get::<_, usize>(2)?,
                    r.get::<_, Option<Vec<u8>>>(3)?,
                ))
            })
            .optional()?;
        let data = match row {
            Some((Some(source), Some(offset), size, _)) if size <= chunks::MAX => {
                let mut q = self.db.prepare_cached(&format!("SELECT rowid FROM {} WHERE digest=?1", self.table))?;
                let rowid = q.query_row([source], |r| r.get(0))?;
                let blob = self.db.blob_open("main", self.table, "content", rowid, true)?;
                let mut bytes = vec![0; size];
                blob.read_at_exact(&mut bytes, offset)?;
                bytes
            }
            Some((None, _, _, Some(data))) if allow_partial => data,
            _ => return Err(Error::Invalid("missing chunk")),
        };
        if hash(&data) != digest {
            return Err(Error::Invalid("stored chunk hash mismatch"));
        }
        Ok(data)
    }

    pub fn packet(&self, ids: &[String]) -> Result<Vec<u8>> {
        if !(1..=chunks::PACK).contains(&ids.len()) {
            return Err(Error::Invalid("invalid chunk count"));
        }
        let mut items = Vec::new();
        for id in ids {
            if !chunks::valid_id(id) {
                return Err(Error::Invalid("invalid chunk digest"));
            }
            items.push((id.clone(), self.read(id, false)?));
        }
        chunks::encode(&items).map_err(Error::Invalid)
    }

    pub fn assemble(&self, layout: &[Block], digest: &str, limit: usize) -> Result<Vec<u8>> {
        let size = chunks::size(layout, limit).map_err(Error::Invalid)?;
        let mut data = Vec::with_capacity(size);
        for block in layout {
            let bytes = self.read(&block.digest, true)?;
            if bytes.len() != block.size {
                return Err(Error::Invalid("chunk size mismatch"));
            }
            data.extend_from_slice(&bytes);
        }
        if hash(&data) != digest {
            return Err(Error::Invalid("file hash mismatch"));
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_packet_is_atomic_and_expired_blocks_can_be_replaced() {
        let db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        let cache = Cache::client(&db);
        let ids = [hash(b"one"), hash(b"two")];
        let packet = chunks::encode(&[(ids[0].clone(), b"one".to_vec()), (ids[1].clone(), b"two".to_vec())]).unwrap();
        let mut damaged = packet.clone();
        *damaged.last_mut().unwrap() ^= 1;
        assert!(cache.stage(&damaged, Some(&ids)).is_err());
        assert!(cache.stage(&packet, Some(&ids[..1])).is_err());
        assert_eq!(cache.missing(&ids).unwrap(), ids);
        cache.stage(&packet, Some(&ids)).unwrap();
        assert!(cache.missing(&ids).unwrap().is_empty());
        db.execute("UPDATE sync_chunks SET touched=0 WHERE digest=?1", [&ids[0]]).unwrap();
        assert_eq!(cache.missing(&ids).unwrap(), ids[..1]);
        cache.stage(&packet, Some(&ids)).unwrap();
        assert!(cache.missing(&ids).unwrap().is_empty());
    }

    #[test]
    fn committed_ranges_reuse_snapshots_and_verify_disk_bytes() {
        let db = Connection::open_in_memory().unwrap();
        db.execute("CREATE TABLE snapshots (digest TEXT PRIMARY KEY,content BLOB NOT NULL)", []).unwrap();
        init(&db).unwrap();
        let cache = Cache::client(&db);
        let mut bytes = vec![0; chunks::MAX];
        bytes.extend_from_slice(b"suffix");
        let digest = hash(&bytes);
        let tail = hash(b"suffix");
        let packet = chunks::encode(&[(tail.clone(), b"suffix".to_vec())]).unwrap();
        cache.stage(&packet, None).unwrap();
        db.execute("INSERT INTO snapshots VALUES (?1,?2)", params![digest, bytes]).unwrap();
        let layout = cache.index(&digest, &bytes).unwrap();
        assert_eq!(cache.assemble(&layout, &digest, bytes.len()).unwrap(), bytes);
        assert_eq!(cache.packet(&[tail]).unwrap(), packet);
        let count: usize =
            db.query_row("SELECT count(*) FROM sync_chunks WHERE partial IS NOT NULL", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 0);
        *bytes.last_mut().unwrap() ^= 1;
        db.execute("UPDATE snapshots SET content=?1", [bytes]).unwrap();
        assert!(cache.assemble(&layout, &digest, chunks::MAX + 6).is_err());
    }

    #[test]
    fn legacy_and_new_layouts_supply_shared_blocks_after_eviction() {
        let db = Connection::open_in_memory().unwrap();
        db.execute("CREATE TABLE snapshots (digest TEXT PRIMARY KEY,content BLOB NOT NULL)", []).unwrap();
        init(&db).unwrap();
        assert!(!db.table_exists(None, "sync_chunk_refs").unwrap());
        let cache = Cache::client(&db);
        let add = |bytes: &[u8]| {
            let digest = hash(bytes);
            db.execute("INSERT INTO snapshots VALUES (?1,?2)", params![digest, bytes]).unwrap();
            let layout = cache.index(&digest, bytes).unwrap();
            (digest, layout)
        };
        let shared = vec![7; chunks::MAX];
        let (first, _) = add(&shared);
        let mut old = vec![0; chunks::MAX];
        old.extend_from_slice(&shared);
        let (second, old_layout) = add(&old);
        init_client(&db).unwrap();
        init_client(&db).unwrap();
        let evict = |ids: &[String]| {
            let tx = db.unchecked_transaction().unwrap();
            Cache::client(&tx).forget(ids).unwrap();
            for id in ids {
                tx.execute("DELETE FROM snapshots WHERE digest=?1", [id]).unwrap();
            }
            tx.commit().unwrap();
        };
        evict(std::slice::from_ref(&first));
        assert!(!cache.indexed(&first).unwrap());
        assert_eq!(cache.assemble(&old_layout, &second, old.len()).unwrap(), old);

        let mut new = vec![8; chunks::MAX];
        new.extend_from_slice(&shared);
        new.extend_from_slice(&shared);
        let (third, new_layout) = add(&new);
        let (fourth, _) = add(&shared);
        evict(&[second, fourth]);
        assert_eq!(cache.assemble(&new_layout, &third, new.len()).unwrap(), new);
        assert_eq!(cache.missing(&[old_layout[0].digest.clone()]).unwrap().len(), 1);
        evict(&[third]);
        for table in ["sync_chunk_refs", "sync_chunks", "sync_layouts"] {
            let count: usize = db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
            assert_eq!(count, 0);
        }
    }

    #[test]
    fn cleanup_uses_a_source_index_and_rolls_back_with_the_snapshot() {
        let db = Connection::open_in_memory().unwrap();
        init_client(&db).unwrap();
        let plan: String = db
            .query_row(
                "EXPLAIN QUERY PLAN SELECT digest FROM sync_chunks WHERE scope='' AND source=?1",
                ["snapshot"],
                |r| r.get(3),
            )
            .unwrap();
        assert!(plan.contains("sync_by_source"), "{plan}");
        let digest = hash(b"one");
        let cache = Cache::client(&db);
        cache.index(&digest, b"one").unwrap();
        assert!(cache.forget(std::slice::from_ref(&digest)).is_err());
        let tx = db.unchecked_transaction().unwrap();
        let pending = Cache::client(&tx);
        pending.forget(std::slice::from_ref(&digest)).unwrap();
        assert!(!pending.indexed(&digest).unwrap());
        tx.rollback().unwrap();
        assert!(cache.indexed(&digest).unwrap());
        assert!(cache.missing(&[digest]).unwrap().is_empty());
    }
}
