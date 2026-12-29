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
fn editor_rechecks_input_and_follows_the_same_clone_when_its_path_shifts() {
    use crate::workspace::Workspace;
    let root = Folder::new();
    let file = root.0.join("book.leo");
    let old = r#"<leo_file><vnodes><v t="a"><vh>A</vh><v t="c"><vh>C</vh></v></v><v t="a"/></vnodes><tnodes><t tx="c">old</t></tnodes></leo_file>"#;
    let next = old.replace("<vnodes>", r#"<vnodes><v t="x"><vh>X</vh></v>"#).replace(">old<", ">new<");
    fs::write(&file, old).unwrap();
    let mut ws = Workspace::new();
    let id = ws.open_file(file.to_str().unwrap()).unwrap();
    ws.reveal_and_select("1/0");
    let doc = ws.active_doc_mut().unwrap();
    doc.outline.selected = vec![1, 0];
    doc.outline.set_expanded(&[0], false);
    doc.outline.set_expanded(&[1], true);
    let data = Some(next.as_bytes());
    assert!(ws.apply_sync(&file, data, true, || panic!("headline draft overwritten")).is_err());
    ws.active_doc_mut().unwrap().outline.changed = true;
    assert!(ws.apply_sync(&file, data, false, || panic!("dirty file overwritten")).is_err());
    ws.active_doc_mut().unwrap().outline.changed = false;
    assert!(ws.apply_sync(&file, data, false, || Err("disk busy".into())).is_err());
    assert_eq!(ws.active_doc().unwrap().outline.nodes["c"].body, "old");
    let changed = ws
        .apply_sync(&file, data, false, || files::install(&root.0, "book.leo", &Some(hash(old.as_bytes())), data))
        .unwrap();
    assert_eq!(changed, [id]);
    let doc = ws.active_doc().unwrap();
    assert_eq!(doc.outline.nodes["c"].body, "new");
    assert_eq!(doc.outline.selected, [2, 0]);
    assert!(!doc.outline.is_expanded(&[1]));
    assert!(doc.outline.is_expanded(&[2]));
    assert!(!doc.outline.changed);
    assert!(!ws.check_external_changes().leo_changed);
    assert!(ws.apply_sync(&file, None, true, || panic!("deleted with draft")).is_err());
    ws.apply_sync(&file, None, false, || Ok(fs::remove_file(&file)?)).unwrap();
    assert!(!ws.docs.iter().any(|d| d.id == id));
}

#[test]
fn remote_apply_neither_runs_nor_trusts_a_save_hook() {
    let dir = Folder::new();
    let file = dir.0.join("hook.leo");
    let path = file.to_str().unwrap();
    let input =
        r#"<leo_file><vnodes><v t="id"><vh>Book</vh></v></vnodes><tnodes><t tx="id">text</t></tnodes></leo_file>"#;
    fs::write(&file, input).unwrap();
    let mut ws = crate::workspace::Workspace::new();
    let id = ws.open_file(path).unwrap();
    let with_hook = input.replace(">text<", r#">@on-save1 @command to_md("./should-not-exist.md")<"#);
    let bytes = Some(with_hook.as_bytes());
    ws.apply_sync(&file, bytes, false, || files::install(&dir.0, "hook.leo", &Some(hash(input.as_bytes())), bytes))
        .unwrap();
    assert!(!dir.0.join("should-not-exist.md").exists());
    assert!(!ws.pending_save_hooks(id, path).is_empty());
    assert!(!ws.active_doc().unwrap().outline.changed);
}

#[test]
fn desktop_credentials_are_bound_to_the_original_server_and_directory() {
    let dir = Folder::new();
    let mut binding = Binding {
        root: dir.0.join("workspace"),
        identity: Identity { device_id: Uuid::new_v4(), workspace_id: Uuid::new_v4() },
        server: "https://sync.example.com".into(),
        enabled: true,
    };
    let token = "a".repeat(64);
    credentials::store(&dir.0, &binding, &token).unwrap();
    assert_eq!(credentials::read(&dir.0, &binding).unwrap(), token);
    #[cfg(windows)]
    assert!(!fs::read(dir.0.join("device.key")).unwrap().windows(64).any(|w| w == token.as_bytes()));
    binding.server.push_str(".invalid");
    assert!(credentials::read(&dir.0, &binding).is_err());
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
        client.reconcile(path, &mut restored, &remote, &mut heads, None).unwrap();
        assert_eq!(fs::read(root.0.join(path)).unwrap(), b"new");
        assert_eq!(restored.base.as_ref(), Some(&result));
        assert!(restored.pending.is_none());
    }
}
