use super::*;
use std::io::Read;

#[test]
fn setup_guide_follows_the_application_when_moved() {
    let root = std::env::temp_dir().join("编辑器 with spaces");
    for name in ["LeoNSH.exe", "leonsh"] {
        assert_eq!(guide_in_bundle(&root.join(name)), Some(root.join("ai-read.md")));
    }
    let app = root.join("LeoNSH.app/Contents");
    assert_eq!(
        guide_in_bundle(&app.join("MacOS/LeoNSH")),
        Some(app.join("Resources/ai-read.md"))
    );
}

#[test]
fn changing_outlines_invalidates_old_revisions_even_when_switching_back() {
    let dir = std::env::temp_dir().join(format!("leonsh-bridge-{}", random_hex::<8>().unwrap()));
    let mut ws = Workspace::new();
    let first = ws.active_id.unwrap();
    let mut old = Bridge::bind(first, &dir).unwrap();
    let revision = old.session.execute(&mut ws, Request::Context).unwrap()["revision"]
        .as_str().unwrap().to_owned();
    let live = old.live.clone();
    drop(old);
    assert!(!live.exists());
    let second = ws.new_outline();
    for id in [second, first] {
        ws.switch_file(id);
        let mut bridge = Bridge::bind(id, &dir).unwrap();
        let select = Request::Select { pos: "0".into(), revision: revision.clone() };
        assert_eq!(bridge.session.execute(&mut ws, select).unwrap_err(), "stale_revision");
        assert!(bridge.session.execute(&mut ws, Request::Context).is_ok());
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn loopback_authentication_busy_editor_cancelled_request_and_disconnect() {
    let dir = std::env::temp_dir().join(format!("leonsh-bridge-{}", random_hex::<8>().unwrap()));
    let mut ws = Workspace::new();
    let mut bridge = Bridge::bind(ws.active_id.unwrap(), &dir).unwrap();
    let path = bridge.live.clone();
    let info: Live = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    }
    let connect = || {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", info.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut hello = [0; 32];
        stream.read_exact(&mut hello).unwrap();
        assert_eq!(hello, info.session.as_bytes());
        stream
    };
    let mut denied = connect();
    denied.write_all(&[0; 64]).unwrap();
    assert!(denied.read_exact(&mut [0]).is_err());
    for busy in [true, false] {
        let mut stream = connect();
        stream.write_all(info.token.as_bytes()).unwrap();
        let bytes = serde_json::to_vec(&Request::Context).unwrap();
        stream.write_all(&(bytes.len() as u32).to_be_bytes()).unwrap();
        stream.write_all(&bytes).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let job = runtime.block_on(async {
            timeout(Duration::from_secs(2), bridge.inbox.lock().await.recv())
                .await
                .unwrap()
        });
        bridge.pending = job;
        assert!(!bridge.process(&mut ws, busy));
        let mut len = [0; 4];
        stream.read_exact(&mut len).unwrap();
        let mut buf = vec![0; u32::from_be_bytes(len) as usize];
        stream.read_exact(&mut buf).unwrap();
        let reply: Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(reply["ok"], !busy);
        if busy {
            assert_eq!(reply["error"], "user_busy");
        } else {
            assert_eq!(reply["file"], "demo.leo");
        }
    }
    let (reply, receiver) = oneshot::channel();
    drop(receiver);
    let revision = bridge.session.execute(&mut ws, Request::Context).unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    bridge.pending = Some(Job {
        request: Request::Select {
            pos: "1".into(),
            revision,
        },
        reply,
    });
    assert!(!bridge.process(&mut ws, false));
    assert_eq!(ws.active_doc().unwrap().outline.selected, vec![0]);
    drop(bridge);
    assert!(!path.exists());
    fs::remove_dir(dir).unwrap();
}
