use super::*;
use std::fs;

fn request(session: &mut Session, ws: &mut Workspace, value: Value) -> Result<Value, String> {
    session.execute(ws, serde_json::from_value(value).unwrap())
}

#[test]
fn clone_positions_share_text_and_batch_undo_but_select_independently() {
    let mut ws = Workspace::new();
    let mut s = Session::new(ws.active_id.unwrap(), "one".into());
    let ctx = request(&mut s, &mut ws, json!({"cmd":"read","pos":"1/1"})).unwrap();
    assert_eq!(ctx["node"]["clone"], true);
    let gnx = &ctx["node"]["gnx"];
    let rev = &ctx["revision"];
    let result = request(
        &mut s,
        &mut ws,
        json!({"cmd":"apply","revision":rev,"edits":[
            {"op":"rename","pos":"1/1","gnx":gnx,"headline":"专题"},
            {"op":"set-body","pos":"2/0","gnx":gnx,"body":"中文\n<< 专题 >>\n"}
        ]}),
    )
    .unwrap();
    assert_eq!(ws.get_body_at("1/1"), "中文\n<< 专题 >>\n");
    assert_ne!(result["revision"], *rev);
    let rows = request(
        &mut s,
        &mut ws,
        json!({"cmd":"search","query":"中文","limit":1,"offset":0}),
    )
    .unwrap();
    assert_eq!(rows["nextOffset"], 1);
    assert_eq!(rows["nodes"][0]["headline"], "专题");
    let rows = request(
        &mut s,
        &mut ws,
        json!({"cmd":"tree","pos":"2","limit":5,"offset":0}),
    )
    .unwrap();
    assert_eq!(rows["nodes"][1]["gnx"], *gnx);
    assert_eq!(rows["nodes"][1]["pos"], "2/0");
    let out = request(
        &mut s,
        &mut ws,
        json!({"cmd":"select","pos":"2/0","revision":result["revision"]}),
    )
    .unwrap();
    assert_eq!(out["selected"]["pos"], "2/0");
    ws.run_command("undo").unwrap();
    assert!(!ws.get_body_at("2/0").contains("中文"));
    assert!(!ws.state_dto().can_undo);
    ws.run_command("redo").unwrap();
    assert!(ws.get_body_at("2/0").contains("中文"));
}

#[test]
fn wrong_target_or_partial_failure_leaves_everything_including_undo_untouched() {
    let mut ws = Workspace::new();
    let mut s = Session::new(ws.new_outline(), "one".into());
    let ctx = s.execute(&mut ws, Request::Context).unwrap();
    let rev = &ctx["revision"];
    let gnx = &ctx["selected"]["gnx"];
    let apply = json!({"cmd":"apply","revision":rev,"edits":[
        {"op":"insert","pos":"0","gnx":gnx,"headline":"staged"},
        {"op":"set-body","pos":"0","gnx":"wrong","body":"bad"}
    ]});
    assert_eq!(request(&mut s, &mut ws, apply.clone()).unwrap_err(), "wrong_node");
    assert_eq!(s.execute(&mut ws, Request::Context).unwrap(), ctx);
    assert_eq!(ws.active_doc().unwrap().outline.nodes.len(), 1);
    assert!(!ws.state_dto().can_undo);
    ws.set_body_at("0", "local typing".into());
    assert_eq!(
        request(&mut s, &mut ws, apply.clone()).unwrap_err(),
        "stale_revision"
    );
    assert_eq!(ws.get_body_at("0"), "local typing");
    ws.new_outline();
    assert_eq!(request(&mut s, &mut ws, apply).unwrap_err(), "wrong_outline");
}

#[test]
fn a_move_cannot_use_a_view_the_user_has_since_collapsed() {
    let mut ws = Workspace::new();
    let mut s = Session::new(ws.active_id.unwrap(), "one".into());
    let ctx = s.execute(&mut ws, Request::Context).unwrap();
    let doc = ws.active_doc_mut().unwrap();
    doc.outline.set_expanded(&[1], false);
    let change = json!({"cmd":"apply","revision":ctx["revision"],"edits":[
        {"op":"move","pos":"0","gnx":ctx["selected"]["gnx"],"direction":"down"}
    ]});
    assert_eq!(request(&mut s, &mut ws, change).unwrap_err(), "stale_revision");
    assert_eq!(ws.state_dto().selected_id.as_deref(), Some("0"));
    assert!(!ws.state_dto().can_undo);
}

#[test]
fn structural_edits_require_current_paths_and_cannot_delete_the_only_root() {
    let mut ws = Workspace::new();
    let mut s = Session::new(ws.new_outline(), "one".into());
    let mut edit = |op: &str, pos: &str, fields: Value| {
        let ctx = request(&mut s, &mut ws, json!({"cmd":"read","pos":pos})).unwrap();
        let mut change = json!({"op":op,"pos":pos,"gnx":ctx["node"]["gnx"]});
        change
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        request(
            &mut s,
            &mut ws,
            json!({"cmd":"apply","revision":ctx["revision"],"edits":[change]}),
        )
    };
    assert!(edit("delete", "0", json!({})).is_err());
    assert!(edit("rename", "0", json!({"headline":"two\nlines"})).is_err());
    let child = edit("insert", "0", json!({"headline":"child","body":"text"})).unwrap();
    assert_eq!(child["selected"]["pos"], "0/0");
    let moved = edit("move", "0/0", json!({"direction":"left"})).unwrap();
    assert_eq!(moved["selected"]["pos"], "1");
    let clone = edit("clone", "1", json!({})).unwrap();
    assert_eq!(clone["selected"]["pos"], "2");
    assert_eq!(clone["selected"]["gnx"], child["selected"]["gnx"]);
    edit("delete", "1", json!({})).unwrap();
    assert_eq!(ws.get_body_at("1"), "text");
}

#[test]
fn applying_edits_allows_the_editor_to_auto_save_and_invalidates_the_old_revision() {
    let mut ws = Workspace::new();
    let id = ws.new_outline();
    let file = std::env::temp_dir().join(format!("leonsh-ai-auto-{}.leojs", uuid::Uuid::new_v4()));
    ws.save_active(Some(file.to_str().unwrap())).unwrap();
    let mut session = Session::new(id, "auto".into());
    let ctx = session.execute(&mut ws, Request::Context).unwrap();
    let batch = json!({"cmd":"apply","revision":ctx["revision"],"edits":[
        {"op":"set-body","pos":"0","gnx":ctx["selected"]["gnx"],"body":"AI edit"}
    ]});
    let edited = request(&mut session, &mut ws, batch).unwrap();
    assert_eq!(edited["changed"], true);
    ws.auto_save_doc(id).unwrap();
    let saved = session.execute(&mut ws, Request::Context).unwrap();
    assert_eq!(saved["changed"], false);
    assert_ne!(edited["revision"], saved["revision"]);
    let mut check = Workspace::new();
    check.open_file(file.to_str().unwrap()).unwrap();
    assert_eq!(check.get_body_at("0"), "AI edit");
    fs::remove_file(file).unwrap();
}

#[test]
fn save_checks_disk_and_never_runs_hooks_or_writes_external_files() {
    let mut ws = Workspace::new();
    let mut s = Session::new(ws.new_outline(), "one".into());
    let save = |s: &mut Session, ws: &mut Workspace| {
        let ctx = s.execute(ws, Request::Context).unwrap();
        request(s, ws, json!({"cmd":"save","revision":ctx["revision"]}))
    };
    assert_eq!(save(&mut s, &mut ws).unwrap_err(), "save_in_app");
    let dir = std::env::temp_dir().join(format!("leonsh-ai-save-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("book.leo");
    ws.save_active(Some(file.to_str().unwrap())).unwrap();
    ws.set_body_at("0", "正文".into());
    assert_eq!(save(&mut s, &mut ws).unwrap()["saved"], true);
    let mut check = Workspace::new();
    check.open_file(file.to_str().unwrap()).unwrap();
    assert_eq!(check.get_body_at("0"), "正文");
    ws.set_body_at("0", "@on-save1 g.es('should not run')".into());
    assert_eq!(save(&mut s, &mut ws).unwrap_err(), "save_in_app");
    ws.set_body_at("0", "edited again".into());
    let o = &mut ws.active_doc_mut().unwrap().outline;
    o.set_headline(&[0], "@edit other.txt".into()).unwrap();
    assert_eq!(save(&mut s, &mut ws).unwrap_err(), "save_in_app");
    assert!(!dir.join("other.txt").exists());
    ws.active_doc_mut()
        .unwrap()
        .outline
        .set_headline(&[0], "book".into())
        .unwrap();
    fs::write(&file, "external edit").unwrap();
    assert_eq!(save(&mut s, &mut ws).unwrap_err(), "disk_changed");
    assert_eq!(fs::read_to_string(&file).unwrap(), "external edit");
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}
