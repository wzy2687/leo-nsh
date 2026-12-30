use super::*;

fn setup() -> (Store, Identity) {
    let db = Store { db: Connection::open_in_memory().unwrap(), limits: Limits::default() };
    db.db.execute_batch(include_str!("../schema.sql")).unwrap();
    leo_sync_blocks::init(&db.db).unwrap();
    let ws = db.create_workspace("pim").unwrap();
    let (_, token) = db.register(ws, "desktop").unwrap();
    let device = db.authenticate(&hash(token.as_bytes())).unwrap();
    (db, device)
}

#[test]
fn groups_are_atomic_replayable_and_cannot_be_split() {
    let (mut db, id) = setup();
    let a = Commit::new(Uuid::new_v4(), "a.leo".into(), 0, Some(b"v1"));
    let b = Commit::new(Uuid::new_v4(), "b.md".into(), 0, Some(b"markdown"));
    let mut invalid = b.clone();
    invalid.expected = 9;
    assert!(db.batch(id.clone(), vec![a.clone(), invalid]).is_err());
    assert!(db.manifest(id.clone()).unwrap().files.is_empty());
    let group = vec![a.clone(), b.clone()];
    let r = db.batch(id.clone(), group.clone()).unwrap();
    assert_eq!(db.batch(id.clone(), group).unwrap(), r);
    assert_eq!(db.group(id.clone(), r[1].revision).unwrap(), r);
    assert!(db.batch(id.clone(), vec![a.clone()]).is_err());
    assert!(db.commit(id.clone(), Commit::new(a.file_id, a.path, r[0].revision, Some(b"split"))).is_err());
    let deleted = db
        .batch(
            id.clone(),
            vec![
                Commit::new(a.file_id, "a.leo".into(), r[0].revision, None),
                Commit::new(b.file_id, "b.md".into(), r[1].revision, Some(b"markdown")),
            ],
        )
        .unwrap();
    // Further source edits retain a tombstone until an explicit restore.
    let next = db
        .batch(
            id.clone(),
            vec![
                Commit::new(a.file_id, "a.leo".into(), deleted[0].revision, None),
                Commit::new(b.file_id, "b.md".into(), deleted[1].revision, Some(b"changed")),
            ],
        )
        .unwrap();
    assert!(next[0].digest.is_none());
    assert_eq!(db.group(id.clone(), r[0].revision).unwrap(), r);
    let ws = db.create_workspace("other").unwrap();
    let (_, token) = db.register(ws, "d").unwrap();
    let other = db.authenticate(&hash(token.as_bytes())).unwrap();
    assert!(db.group(other, r[0].revision).is_err());
}

#[test]
fn optimistic_concurrency_is_per_file_and_retries_are_idempotent() {
    let (mut db, id) = setup();
    let file = Uuid::new_v4();
    let first = Commit::new(file, "a".into(), 0, Some(b"A"));
    let receipt = db.commit(id.clone(), first.clone()).unwrap();
    let next = Commit::new(file, "a".into(), receipt.revision, Some(b"B"));
    let winner = db.commit(id.clone(), next).unwrap();
    let stale = Commit::new(file, "a".into(), receipt.revision, Some(b"C"));
    assert!(matches!(db.commit(id.clone(),stale),Err(Error::Conflict("stale_revision",n)) if n==winner.revision));
    assert_eq!(db.commit(id.clone(), first.clone()).unwrap(), receipt);
    assert_eq!(db.history(id.clone(), file).unwrap(), [winner, receipt.clone()]);
    assert_eq!(db.download(id.clone(), receipt.revision).unwrap(), b"A");
    let mut changed = first;
    changed.path = "new".into();
    assert!(matches!(db.commit(id.clone(), changed), Err(Error::Conflict("request_id_reused", _))));
    db.commit(id, Commit::new(Uuid::new_v4(), "z".into(), 0, Some(b"C"))).unwrap();
}

#[test]
fn rename_tombstone_and_explicit_restore_preserve_identity() {
    let (mut db, id) = setup();
    let file = Uuid::new_v4();
    let first = db.commit(id.clone(), Commit::new(file, "a".into(), 0, Some(b""))).unwrap();
    let moved = db.commit(id.clone(), Commit::new(file, "dir/b".into(), first.revision, Some(b""))).unwrap();
    let tomb = db.commit(id.clone(), Commit::new(file, "dir/b".into(), moved.revision, None)).unwrap();
    assert_eq!(db.manifest(id.clone()).unwrap().files.as_slice(), std::slice::from_ref(&tomb));
    assert!(db.download(id.clone(), tomb.revision).is_err());
    assert_eq!(db.download(id.clone(), moved.revision).unwrap(), b"");
    for p in ["DIR/B", "dir", "dir/b/sub"] {
        assert!(matches!(
            db.commit(id.clone(), Commit::new(Uuid::new_v4(), p.into(), 0, Some(b""))),
            Err(Error::Conflict("path_taken", _))
        ));
    }
    db.commit(id.clone(), Commit::new(file, "dir/b".into(), tomb.revision, Some(b""))).unwrap();
    assert_eq!(db.history(id, file).unwrap().len(), 4);
    assert_eq!(db.db.query_row("SELECT count(*) FROM objects", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
}

#[test]
fn workspace_scoped_history_and_revocation() {
    let (mut db, id) = setup();
    let ws = db.create_workspace("private").unwrap();
    let (dev, token) = db.register(ws, "b").unwrap();
    let outsider = db.authenticate(&hash(token.as_bytes())).unwrap();
    let file = Uuid::new_v4();
    let head = db.commit(id.clone(), Commit::new(file, "same".into(), 0, Some(b"secret"))).unwrap();
    assert_eq!(db.latest(outsider.clone()).unwrap(), 0);
    assert!(db.history(outsider.clone(), file).unwrap().is_empty());
    assert!(db.download(outsider.clone(), head.revision).is_err());
    db.commit(outsider, Commit::new(file, "same".into(), 0, Some(b"different"))).unwrap();
    db.revoke(dev).unwrap();
    assert!(db.authenticate(&hash(token.as_bytes())).is_err());
    assert_eq!(db.download(id, head.revision).unwrap(), b"secret");
}

#[test]
fn storage_failure_cannot_publish_a_partial_version() {
    let (mut db, id) = setup();
    db.db
        .execute_batch("CREATE TRIGGER failure BEFORE INSERT ON heads BEGIN SELECT RAISE(ABORT,'test'); END;")
        .unwrap();
    let request = Commit::new(Uuid::new_v4(), "a".into(), 0, Some(b"content"));
    assert!(db.commit(id.clone(), request.clone()).is_err());
    assert_eq!(db.latest(id.clone()).unwrap(), 0);
    assert!(db.manifest(id.clone()).unwrap().files.is_empty());
    assert_eq!(db.db.query_row("SELECT count(*) FROM objects", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    db.db.execute_batch("DROP TRIGGER failure").unwrap();
    db.commit(id, request).unwrap();
}

fn staged(db: &Store, id: &Identity, name: &str, bytes: &[u8]) -> Commit {
    let mut c = Commit::new(Uuid::new_v4(), name.into(), 0, Some(bytes));
    c.content = None;
    c.chunks = Some(chunks::layout(bytes));
    if !bytes.is_empty() {
        let packet = chunks::encode(&[(hash(bytes), bytes.to_vec())]).unwrap();
        db.stage(id.clone(), &packet).unwrap();
    }
    c
}

#[test]
fn verified_blocks_stay_scoped_and_do_not_publish_before_commit() {
    let (mut db, id) = setup();
    let ws = db.create_workspace("other").unwrap();
    let (device_id, _) = db.register(ws, "other").unwrap();
    let other = Identity { workspace_id: ws, device_id };
    let a = staged(&db, &id, "a", b"abc");
    let ids = vec![hash(b"abc")];
    assert!(db.missing(id.clone(), &ids, &[]).unwrap().is_empty());
    assert_eq!(db.missing(other.clone(), &ids, &[]).unwrap(), ids);
    assert!(db.fetch(id.clone(), &ids).is_err());
    assert!(db.commit(other.clone(), a.clone()).is_err());
    let mut b = staged(&db, &id, "b", b"second");
    b.digest = Some(hash(b"fake"));
    assert!(db.batch(id.clone(), vec![a.clone(), b]).is_err());
    assert!(db.manifest(id.clone()).unwrap().files.is_empty());
    assert!(db.fetch(id.clone(), &ids).is_err());
    let receipt = db.commit(id.clone(), a.clone()).unwrap();
    assert_eq!(db.commit(id.clone(), a).unwrap(), receipt);
    assert!(db.fetch(other.clone(), &ids).is_err());
    assert!(db.layout(other, receipt.revision).is_err());
    let packet = db.fetch(id.clone(), &ids).unwrap();
    assert_eq!(chunks::decode(&packet).unwrap()[0].1, b"abc");
    assert_eq!(db.download(id.clone(), receipt.revision).unwrap(), b"abc");
    let empty = staged(&db, &id, "empty", b"");
    let empty = db.commit(id.clone(), empty).unwrap();
    assert_eq!(empty.digest, Some(hash(&[])));
    assert!(db.layout(id, empty.revision).unwrap().is_empty());
}

#[test]
fn legacy_layout_migration_and_bad_chunk_references() {
    let (mut db, id) = setup();
    let old = db.commit(id.clone(), Commit::new(Uuid::new_v4(), "a".into(), 0, Some(b"old"))).unwrap();
    db.db.execute_batch("DELETE FROM sync_chunks; DELETE FROM sync_layouts;").unwrap();
    assert_eq!(db.layout(id.clone(), old.revision).unwrap(), chunks::layout(b"old"));
    assert_eq!(db.latest(id.clone()).unwrap(), old.revision);
    let mut c = staged(&db, &id, "b", b"hello");
    let mut bad = c.clone();
    bad.content = Some(String::new());
    assert!(db.commit(id.clone(), bad).is_err());
    c.chunks.as_mut().unwrap()[0].size += 1;
    assert!(db.commit(id.clone(), c).is_err());
    let repeated = vec![b'x'; chunks::MAX];
    let mut large = staged(&db, &id, "large", &repeated);
    db.limits = Limits { max_file_mib: 1, max_group_mib: 1 };
    large.chunks = Some(vec![chunks::layout(&repeated)[0].clone(); 5]);
    large.digest = Some(hash(&repeated.repeat(5)));
    assert!(matches!(db.commit(id, large), Err(Error::Invalid("file too large"))));
}
