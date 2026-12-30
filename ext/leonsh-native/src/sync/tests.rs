use super::*;

#[test]
fn file_and_group_limits_use_exact_decoded_sizes() {
    let limits = Limits::default();
    let file = 128 * 1024 * 1024;
    assert_eq!(limits.file_bytes() as u64, file);
    assert_eq!(limits.group_bytes() as u64, 4 * file);
    assert!(content::check_sizes(limits, [file; 4]).is_ok());
    assert!(content::check_sizes(limits, [file + 1]).is_err());
    assert!(content::check_sizes(limits, [file, file, file, file, 1]).is_err());
    assert!(content::check_sizes(limits, [0; 256]).is_ok());
    assert!(content::check_sizes(limits, [0; 257]).is_err());
    for n in 0..=6 {
        let commit = Commit::new(Uuid::new_v4(), "x".into(), 0, Some(&vec![0; n]));
        let pending = Transfer::Sending { before: None, commit };
        assert_eq!(pending.size(), n as u64);
    }
}

#[test]
fn old_bindings_and_servers_keep_their_original_limits() {
    let identity = Identity { workspace_id: Uuid::new_v4(), device_id: Uuid::new_v4() };
    let info: leo_sync_protocol::ServerInfo = serde_json::from_value(serde_json::json!(identity)).unwrap();
    let manifest: Manifest = serde_json::from_value(serde_json::json!({"identity":identity,"files":[]})).unwrap();
    let config: SavedConfig = serde_json::from_value(serde_json::json!({
        "identity":identity,"root":"root","enabled":true,"server":"http://127.0.0.1"
    }))
    .unwrap();
    let expected = Limits { max_file_mib: 16, max_group_mib: 64 };
    assert_eq!(info.limits, expected);
    assert_eq!(manifest.limits, expected);
    assert_eq!(config.limits, expected);
    assert_eq!(config.binding.identity, identity);
}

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
        "http://100.63.255.255:7816",
        "http://100.128.0.0:7816",
        "http://100.64.1",
        "http://0x64400001:7816",
        "http://100.64.0.1:0",
        "http://[::ffff:100.64.0.1]:7816",
        "http://100.64.0.1.example.com",
        "http://10.0.0.1:7816",
        "http://192.168.1.2:7816",
        "http://100.64.0.1:7816/?token=bad",
        "http://user@100.64.0.1:7816",
        "https://device:secret@host",
        "file:///workspace",
        "https://example.com/?token=bad",
        "https://example.com/#config",
    ] {
        assert!(Remote::new(url, &token).is_err());
    }
    for url in [
        "http://127.0.0.1:1234",
        "http://[::1]:7816",
        "https://example.com/sync/",
        "http://100.64.0.1:7816",
        "http://100.127.255.254:7816",
    ] {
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
fn auto_markdown_is_reimported_from_the_selected_group_without_saving() {
    let folder = Folder::new();
    let xml = br#"<leo_file><vnodes><v t="a"><vh>@auto-md book.md</vh></v></vnodes><tnodes/></leo_file>"#;
    let file = folder.0.join("book.leo");
    let source = folder.0.join("book.md");
    fs::write(&file, xml).unwrap();
    fs::write(&source, "# Earlier\nold\n").unwrap();
    let mut ws = crate::workspace::Workspace::new();
    let id = ws.open_file(file.to_str().unwrap()).unwrap();
    let old = ws.active_doc().unwrap().outline.gnx_at(&[0, 0]).unwrap().to_owned();
    let new = b"# Later\nmerged\n";
    let group =
        content::Payload::from([("book.leo".into(), Some(xml.to_vec())), ("book.md".into(), Some(new.to_vec()))]);
    assert!(ws.apply_sync_group(&folder.0, &group, true, || panic!("active input")).is_err());
    let ids = ws.apply_sync_group(&folder.0, &group, false, || Ok(fs::write(&source, new)?)).unwrap();
    assert_eq!(ids, [id]);
    let doc = ws.active_doc().unwrap();
    let imported = doc.outline.node_at(&[0, 0]).unwrap();
    assert_eq!(imported.headline, "Later");
    assert!(imported.body.contains("merged"));
    assert!(!doc.outline.nodes.contains_key(&old));
    assert!(!doc.outline.changed);
    assert_eq!(fs::read(file).unwrap(), xml);
}

#[test]
fn generated_heading_trails_follow_unique_sections_but_never_guess_between_duplicates() {
    let outline = |body: &[u8]| {
        let group = content::Payload::from([("x.md".into(), Some(body.to_vec()))]);
        let xml = br#"<leo_file><vnodes><v t="a"><vh>@auto-md x.md</vh></v></vnodes><tnodes/></leo_file>"#;
        content::hydrate("x.leo", xml, &group).unwrap().0
    };
    let mut old = outline(b"# Chapter\n## Part\nold\n");
    old.selected = vec![0, 0, 0];
    let mut updated = outline(b"# Intro\n# Chapter\n## Part\nnew\n");
    updated.restore_sync_view(&old);
    assert_eq!(updated.selected, [0, 1, 0]);
    let mut duplicate = outline(b"# Chapter\n## Part\none\n## Part\ntwo\n");
    duplicate.restore_sync_view(&old);
    assert_eq!(duplicate.selected, [0]);
}

#[test]
fn external_sources_use_staged_data_and_require_complete_matching_paths() {
    for kind in ["@file", "@thin", "@clean", "@edit"] {
        let xml = format!(r#"<leo_file><vnodes><v t="a.1"><vh>{kind} x.py</vh></v></vnodes><tnodes/></leo_file>"#);
        let text = if matches!(kind, "@file" | "@thin") {
            format!("#@+leo-ver=5-thin\n#@+node:a.1: * {kind} x.py\nx = 42\n#@-leo\n")
        } else {
            "x = 42\n".to_owned()
        };
        let group = content::Payload::from([("x.py".into(), Some(text.into_bytes()))]);
        let (doc, _, _) = content::hydrate("x.leo", xml.as_bytes(), &group).unwrap();
        assert!(doc.nodes["a.1"].body.contains("x = 42"));
        assert!(content::hydrate("x.leo", xml.as_bytes(), &Default::default()).is_err());
        for bad in ["../x.py", "/x.py", "~/x.py", "D:/x.py", ".hidden/x.py"] {
            assert!(content::dependencies("x.leo", xml.replace("x.py", bad).as_bytes()).is_err());
        }
    }
}

#[test]
fn merge_markdown_before_rebuilding_auto_nodes_and_keep_other_edits() {
    let xml = |title: &str, gnx: &str, body: &str| {
        format!(
            r#"<leo_file><vnodes><v t="r"><vh>{title}</vh><v t="a"><vh>@auto-md x.md</vh><v t="{gnx}"><vh>Generated</vh></v></v></v></vnodes><tnodes><t tx="r">{body}</t></tnodes></leo_file>"#
        )
    };
    let group = content::Payload::from([("x.md".into(), Some(b"# Final\nmerged\n".to_vec()))]);
    let merged = content::merge_file(
        "x.leo",
        xml("Root", "old", "base").as_bytes(),
        xml("Local", "left", "base").as_bytes(),
        xml("Root", "right", "edited").as_bytes(),
        &group,
    )
    .unwrap();
    assert!(std::str::from_utf8(&merged).unwrap().contains("<vh>Final</vh>"));
    let (doc, _, _) = content::hydrate("x.leo", &merged, &group).unwrap();
    assert_eq!(doc.nodes["r"].headline, "Local");
    assert_eq!(doc.nodes["r"].body, "edited");
    assert_eq!(doc.node_at(&[0, 0, 0]).unwrap().headline, "Final");
    assert_eq!(doc.nodes.len(), 3);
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
        scope: Scope::default(),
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
    leo_sync_blocks::init(&db).unwrap();
    let device_id = Uuid::new_v4();
    let server = "http://127.0.0.1:1";
    let client = Client {
        limits: Limits::default(),
        binding: Binding {
            scope: Scope::default(),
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
        batch: None,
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
    // A group can also be interrupted between two distinct replacements.
    let files = vec!["first.md".to_string(), "last.txt".to_string()];
    for (last, can_finish) in [(b"old".as_slice(), true), (b"user edit".as_slice(), false)] {
        let batch = Uuid::new_v4();
        for (i, name) in files.iter().enumerate() {
            let revision = Revision { path: name.clone(), revision: 7 + i as i64, batch: Some(7), ..result.clone() };
            fs::write(root.0.join(name), if i == 0 { b"new" } else { last }).unwrap();
            save(
                &client.db,
                name,
                &Record {
                    local: before.clone(),
                    batch: Some(batch),
                    pending: Some(Transfer::Installing { before: before.clone(), revision }),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        assert_eq!(client.install_group(&files, None).is_ok(), can_finish);
        assert_eq!(fs::read(root.0.join("first.md")).unwrap(), b"new");
        assert_eq!(fs::read(root.0.join("last.txt")).unwrap(), if can_finish { b"new" } else { last });
        for name in &files {
            let row = load(&client.db, name).unwrap();
            assert!(row.batch.is_none() && row.pending.is_none());
        }
    }
}
