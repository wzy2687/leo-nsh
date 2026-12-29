use super::*;

fn setup() -> (Store, Identity) {
    let db = Store(Connection::open_in_memory().unwrap());
    db.0.execute_batch(include_str!("../schema.sql")).unwrap();
    let ws = db.create_workspace("pim").unwrap();
    let (_, token) = db.register(ws, "desktop").unwrap();
    let device = db.authenticate(&hash(token.as_bytes())).unwrap();
    (db, device)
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
    assert_eq!(db.manifest(id.clone()).unwrap().files, [tomb.clone()]);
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
    assert_eq!(db.0.query_row("SELECT count(*) FROM objects", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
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
    db.0.execute_batch("CREATE TRIGGER failure BEFORE INSERT ON heads BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    let request = Commit::new(Uuid::new_v4(), "a".into(), 0, Some(b"content"));
    assert!(db.commit(id.clone(), request.clone()).is_err());
    assert_eq!(db.latest(id.clone()).unwrap(), 0);
    assert!(db.manifest(id.clone()).unwrap().files.is_empty());
    assert_eq!(db.0.query_row("SELECT count(*) FROM objects", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    db.0.execute_batch("DROP TRIGGER failure").unwrap();
    db.commit(id, request).unwrap();
}
