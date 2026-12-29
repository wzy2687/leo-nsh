use super::*;

struct Folder(PathBuf);
impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("leo-sync-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn transport_rejects_insecure_or_ambiguous_endpoints() {
    let token = "a".repeat(64);
    for url in [
        "http://example.com",
        "https://device:secret@host",
        "file:///workspace",
        "https://example.com/?token=bad",
        "https://example.com/#config",
    ] {
        assert!(Remote::new(url, &token).is_err());
    }
    for url in ["http://127.0.0.1:1234", "http://[::1]:7816", "https://example.com/sync/"] {
        assert!(Remote::new(url, &token).is_ok());
    }
    assert!(Remote::new("https://example.com", "").is_err());
}

#[test]
fn no_implicit_configuration_or_state_inside_root() {
    let root = Folder::new();
    assert!(Client::open(&root.0).is_err());
    assert!(Client::enable(&root.0, &root.0, "http://127.0.0.1", Uuid::new_v4(), "").is_err());
    assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
}

#[test]
fn same_name_and_file_directory_aliases_are_rejected() {
    for names in [["x.leo", "X.leo"], ["d.leo", "D.leo/a.leo"], ["é.leo", "e\u{301}.leo"]] {
        assert!(check_names(&names.into_iter().map(str::to_owned).collect()).is_err());
    }
}

#[test]
fn a_late_edit_prevents_replacement_and_deletion() {
    let root = Folder::new();
    let target = root.0.join("x.leo");
    fs::write(&target, b"late").unwrap();
    let expected = Some(hash(b"earlier"));
    for data in [Some(b"remote".as_slice()), None] {
        assert!(files::install(&root.0, "x.leo", &expected, data).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"late");
    }
    assert_eq!(fs::read_dir(&root.0).unwrap().count(), 1);
}

#[test]
fn installation_resumes_from_either_side_of_atomic_replace() {
    let root = Folder::new();
    let state = Folder::new();
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE files(path TEXT PRIMARY KEY,state TEXT);
        CREATE TABLE snapshots(digest TEXT PRIMARY KEY,content BLOB);",
    )
    .unwrap();
    let device_id = Uuid::new_v4();
    let server = "http://127.0.0.1:1";
    let client = Client {
        binding: Binding {
            root: root.0.clone(),
            identity: Identity { device_id, workspace_id: Uuid::new_v4() },
            server: server.into(),
            enabled: true,
        },
        db,
        _lock: lock(&state.0).unwrap(),
        cursor: 0,
    };
    let remote = Remote::new(server, &"a".repeat(64)).unwrap();
    let path = "x.leo";
    let before = Some(cache(&client.db, b"old").unwrap());
    let result = Revision {
        revision: 7,
        device_id,
        path: path.into(),
        file_id: Uuid::new_v4(),
        digest: Some(cache(&client.db, b"new").unwrap()),
        size: 3,
        request_id: Uuid::new_v4(),
        created_at: 1,
    };
    for bytes in [b"old", b"new"] {
        fs::write(root.0.join(path), bytes).unwrap();
        let record = Record {
            local: before.clone(),
            pending: Some(Transfer::Installing { before: before.clone(), revision: result.clone() }),
            ..Default::default()
        };
        save(&client.db, path, &record).unwrap();
        let mut restored = load(&client.db, path).unwrap();
        let mut heads = BTreeMap::from([(path.into(), result.clone())]);
        client.reconcile(path, &mut restored, &remote, &mut heads).unwrap();
        assert_eq!(fs::read(root.0.join(path)).unwrap(), b"new");
        assert_eq!(restored.base.as_ref(), Some(&result));
        assert!(restored.pending.is_none());
    }
}
