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

    /// Call in the transaction that deletes a snapshot. Returns the blocks it
    /// served, for `restore` to find in the snapshots that remain.
    pub fn forget(&self, digest: &str) -> Result<Vec<String>> {
        let mut served = self.db.prepare_cached("SELECT digest FROM sync_chunks WHERE scope=?1 AND source=?2")?;
        let lost = served.query_map(params![self.scope, digest], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        self.db.execute("DELETE FROM sync_chunks WHERE scope=?1 AND source=?2", params![self.scope, digest])?;
        self.db.execute("DELETE FROM sync_layouts WHERE scope=?1 AND digest=?2", params![self.scope, digest])?;
        Ok(lost)
    }

    /// Serve from a remaining snapshot the blocks that `forget` dropped.
    pub fn restore(&self, digest: &str, lost: &std::collections::BTreeSet<String>) -> Result<()> {
        match self.layout(digest)? {
            Some(layout) if layout.iter().any(|b| lost.contains(&b.digest)) => self.point(digest, &layout),
            _ => Ok(()),
        }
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
    fn a_remaining_snapshot_serves_the_blocks_of_a_deleted_one() {
        let db = Connection::open_in_memory().unwrap();
        db.execute("CREATE TABLE snapshots (digest TEXT PRIMARY KEY,content BLOB NOT NULL)", []).unwrap();
        init(&db).unwrap();
        let cache = Cache::client(&db);
        let old = vec![7; chunks::MAX];
        let mut new = old.clone();
        new.extend_from_slice(b"appended");
        let (first, second) = (hash(&old), hash(&new));
        for (digest, bytes) in [(&first, &old), (&second, &new)] {
            db.execute("INSERT INTO snapshots VALUES (?1,?2)", params![digest, bytes]).unwrap();
            cache.index(digest, bytes).unwrap();
        }
        let layout = cache.layout(&second).unwrap().unwrap();
        let shared = layout[0].digest.clone();
        let lost = cache.forget(&first).unwrap();
        db.execute("DELETE FROM snapshots WHERE digest=?1", [&first]).unwrap();
        assert_eq!(lost, [shared.clone()]);
        assert!(!cache.indexed(&first).unwrap());
        assert_eq!(cache.missing(&[shared.clone()]).unwrap(), [shared.clone()]);
        cache.restore(&second, &lost.into_iter().collect()).unwrap();
        assert!(cache.missing(&[shared]).unwrap().is_empty());
        assert_eq!(cache.assemble(&layout, &second, new.len()).unwrap(), new);
    }
}
