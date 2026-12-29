use super::*;
use crate::LeoEngine;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;

fn request_page(url: &str, suffix: &str, host: Option<&str>) -> BufReader<TcpStream> {
    let (addr, token) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        stream,
        "GET /{token}{suffix} HTTP/1.1\r\nHost: {}\r\n\r\n",
        host.unwrap_or(addr)
    )
    .unwrap();
    BufReader::new(stream)
}

fn event(reader: &mut BufReader<TcpStream>) -> Value {
    for line in reader.lines() {
        if let Some(data) = line.unwrap().strip_prefix("data: ") {
            return serde_json::from_str(data).unwrap();
        }
    }
    panic!("Stream ended early")
}

#[cfg(feature = "sync")]
#[test]
fn sync_refresh_updates_both_pinned_views_when_the_root_moves() {
    let path = std::env::temp_dir().join(format!("leo-preview-{}.leo", uuid::Uuid::new_v4()));
    let before = r#"<leo_file><vnodes><v t="book"><vh>Book</vh></v></vnodes><tnodes><t tx="book">old</t></tnodes></leo_file>"#;
    let after = before.replace("<vnodes>", r#"<vnodes><v t="other"><vh>Other</vh></v>"#).replace(">old<", ">new text<");
    for mindmap in [false, true] {
        std::fs::write(&path, before).unwrap();
        let mut engine = LeoEngine::new();
        assert!(engine.open_file(path.to_string_lossy().into_owned()).is_empty());
        let url = if mindmap { engine.start_mind_map_preview() } else { engine.start_browser_preview() };
        let mut stream = request_page(&url, "events", None);
        assert_eq!(event(&mut stream)["changed"][0]["markdown"], "old\n");
        engine.ws.apply_sync(&path, Some(after.as_bytes()), false, || Ok(std::fs::write(&path, &after)?)).unwrap();
        assert!(engine.sync_browser_preview());
        assert_eq!(event(&mut stream)["changed"][0]["markdown"], "new text\n");
    }
    std::fs::remove_file(path).unwrap();
}

fn post_click(url: &str, id: usize, origin: Option<&str>) -> String {
    let (addr, token) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let local = format!("http://{addr}");
    write!(stream, "POST /{token}select/{id} HTTP/1.1\r\nHost: {addr}\r\nOrigin: {}\r\nX-LeoNSH-Preview: select\r\nContent-Length: 0\r\n\r\n",
        origin.unwrap_or(&local)).unwrap();
    BufReader::new(stream).lines().next().unwrap().unwrap()
}

#[test]
fn both_preview_pages_serve_the_app_icon_without_an_example_outline() {
    use std::io::Read;
    let mut engine = LeoEngine::new();
    engine.new_outline();
    for kind in [PreviewKind::Markdown, PreviewKind::MindMap] {
        let url = engine.start_preview(kind);
        let mut html = String::new();
        request_page(&url, "", None).read_to_string(&mut html).unwrap();
        assert!(html.contains(r#"<link rel="icon" type="image/png" href="app-icon.png">"#));
        let mut response = Vec::new();
        request_page(&url, "app-icon.png", None).read_to_end(&mut response).unwrap();
        assert!(response.starts_with(b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n"));
        assert!(response.ends_with(include_bytes!("../../../../assets/app-icon.png")));
    }
}

#[test]
fn preview_click_reveals_the_exact_clone_in_the_pinned_file() {
    check_clone_click(PreviewKind::MindMap, "<< Topic >>");
    check_clone_click(PreviewKind::Markdown, "Topic");
}

fn check_clone_click(kind: PreviewKind, headline: &str) {
    let mut engine = LeoEngine::new();
    let file = engine.new_outline();
    let root = engine.insert_child_at("0".into(), "Map".into());
    let branch = engine.insert_child_at(root.clone(), "Branch".into());
    engine.insert_child_at(branch, headline.into());
    let outline = &mut engine.ws.active_doc_mut().unwrap().outline;
    outline.clone_node(&[0, 0, 0]).unwrap();
    outline.set_expanded(&[0, 0, 1], false);
    outline.hoist(&[0, 0]).unwrap();
    engine.select(root);
    let url = engine.start_preview(kind);
    let mut stream = request_page(&url, "events", None);
    let first = event(&mut stream);
    assert_eq!(first["order"], serde_json::json!([1, 2, 3, 4, 5]));
    engine
        .ws
        .active_doc_mut()
        .unwrap()
        .outline
        .hoist(&[0, 0, 0])
        .unwrap();
    engine.new_outline();
    assert!(post_click(&url, 3, None).contains("204"));
    assert!(post_click(&url, 5, None).contains("204"));
    assert!(engine.follow_preview_click());
    assert!(!engine.follow_preview_click());
    assert_eq!(engine.ws.active_id, Some(file));
    let outline = &engine.ws.active_doc().unwrap().outline;
    assert_eq!(outline.selected, [0, 0, 1, 0]);
    assert!(outline.is_expanded(&[0, 0, 1]));
    assert_eq!(outline.hoist_stack, [vec![0, 0]]);
    assert!(engine.sync_browser_preview());
    assert_eq!(event(&mut stream)["selected"], 5);
}

#[test]
fn selection_accepts_only_current_preview_targets_and_ignores_stale_clicks() {
    let mut engine = LeoEngine::new();
    engine.new_outline();
    engine.insert_child_at("0".into(), "A".into());
    engine.insert_child_at("0".into(), "B".into());
    engine.select("0".into());
    let url = engine.start_mind_map_preview();
    assert!(post_click(&url, 2, Some("http://example.org")).contains("404"));
    assert!(post_click(&url, 4, None).contains("404"));
    assert!(
        request_page(&url, "select/2", None)
            .lines()
            .next()
            .unwrap()
            .unwrap()
            .contains("404")
    );
    assert!(!engine.follow_preview_click());
    assert!(post_click(&url, 2, None).contains("204"));
    let outline = &mut engine.ws.active_doc_mut().unwrap().outline;
    outline.delete_node(&[0, 0]).unwrap();
    outline.selected = vec![0];
    assert!(!engine.follow_preview_click());
    assert_eq!(engine.ws.active_doc().unwrap().outline.selected, [0]);
    let url = engine.start_browser_preview();
    assert!(post_click(&url, 2, Some("http://example.org")).contains("404"));
    assert!(post_click(&url, 3, None).contains("404"));
    assert!(!engine.follow_preview_click());
    assert!(post_click(&url, 2, None).contains("204"));
    assert!(engine.follow_preview_click());
    assert_eq!(engine.ws.active_doc().unwrap().outline.selected, [0, 0]);
}

#[test]
fn mind_map_links_to_the_first_visible_definition_under_each_clone() {
    let mut outline = crate::model::Outline::new_empty();
    let root = outline.root_children[0].clone();
    let chapter = outline.insert_child(&[0], "Chapter").unwrap();
    outline
        .set_body(
            &chapter,
            concat!(
                "@language md\n@on-save1 hidden()\n    << Topic >>\n",
                "\n```md\n<< Topic >>\n@language md\n```\n",
                "@verbatim\n<< Topic >>\n<< Missing >>\n"
            )
            .into(),
        )
        .unwrap();
    let ignored = outline.insert_child(&chapter, "@ignore").unwrap();
    outline.insert_child(&ignored, "<< Topic >>").unwrap();
    let group = outline.insert_child(&chapter, "Group").unwrap();
    let target = outline.insert_child(&group, ".<<topic>> details").unwrap();
    outline.set_body(&target, "**Note**".into()).unwrap();
    outline.insert_child(&chapter, "<< Topic >>").unwrap();
    outline.clone_node(&chapter).unwrap();
    outline.insert_child(&[0], "<< Missing >>").unwrap();

    let mut renderer = Renderer {
        kind: PreviewKind::MindMap,
        ..Default::default()
    };
    let page = renderer.render(&outline.nodes, &root, Path::new(""));
    assert_eq!(page.len(), 10);
    for index in [1, 5] {
        let note = &page[index].markdown;
        let definition = &page[index + 2];
        assert_eq!(definition.markdown, "**Note**\n");
        assert!(note.contains(&format!("](#leo-section-{})", definition.id)));
        assert_eq!(note.matches("#leo-section-").count(), 1);
        assert!(!note.contains("hidden()") && !note.contains("**Note**"));
        assert!(note.ends_with("```md\n<< Topic >>\n@language md\n```\n<< Topic >>\n<< Missing >>\n"));
    }
    assert_ne!(page[3].id, page[7].id);
    outline.set_headline(&target, "Renamed".into()).unwrap();
    let updated = renderer.render(&outline.nodes, &root, Path::new(""));
    assert!(
        updated[1]
            .markdown
            .contains(&format!("](#leo-section-{})", page[4].id))
    );
}

#[test]
fn mind_map_follows_definition_edits_and_can_switch_to_the_document_view() {
    let mut engine = LeoEngine::new();
    engine.new_outline();
    engine.set_body("<< 专题 >>".into());
    let definition = engine.insert_child_at("0".into(), "<<专题>>".into());
    engine.select("0".into());
    let url = engine.start_mind_map_preview();
    assert_eq!(url, engine.start_mind_map_preview());
    let html = request_page(&url, "", None)
        .lines()
        .map(Result::unwrap)
        .collect::<String>();
    assert!(html.contains("mindmap.js"));
    let mut stream = request_page(&url, "events", None);
    let first = event(&mut stream);
    assert_eq!(first["order"], serde_json::json!([1, 2]));
    engine.select(definition);
    engine.set_body("**Updated**".into());
    assert!(engine.sync_browser_preview());
    let update = event(&mut stream);
    assert_eq!(update["selected"], 2);
    assert_eq!(update["changed"].as_array().unwrap().len(), 1);
    assert_eq!(update["changed"][0]["markdown"], "**Updated**\n");
    engine.select("0".into());
    let other = engine.start_browser_preview();
    assert_ne!(url, other);
    let document = event(&mut request_page(&other, "events", None));
    assert_eq!(document["order"], serde_json::json!([1]));
    assert_eq!(document["changed"][0]["markdown"], "**Updated**\n");
}

#[test]
fn markdown_examples_preview_the_whole_outline_with_a_bundled_image() {
    use std::io::Read;
    let mut engine = LeoEngine::new();
    assert_eq!(engine.run_command("open-md-examples".into()), "");
    let doc = engine.ws.active_doc().unwrap();
    assert_eq!(doc.display_name, "md-ex.leo");
    assert!(doc.outline.file_path.is_none());
    let url = engine.start_browser_preview();
    let frame = event(&mut request_page(&url, "events", None));
    let sections = frame["changed"].as_array().unwrap();
    assert_eq!(sections[0]["title"], "Markdown 与图表示例");
    assert_eq!(
        sections
            .iter()
            .filter(|s| s["title"] == "同一段话，两处引用")
            .count(),
        2
    );
    assert!(sections.iter().all(|s| {
        let title = s["title"].as_str().unwrap();
        !title.starts_with("@ignore") && !title.starts_with("<<")
    }));
    let expanded = sections
        .iter()
        .find(|s| s["title"] == "在正文中展开专题")
        .unwrap();
    let body = expanded["markdown"].as_str().unwrap();
    assert!(body.contains("观察方法") && body.contains("    def mean(values):"));
    let picture = sections
        .iter()
        .find(|s| s["images"][0] == "app-icon.png")
        .unwrap();
    let mut bytes = Vec::new();
    request_page(&url, &format!("image/{}/0", picture["id"]), None)
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes.ends_with(include_bytes!("../../../../assets/app-icon.png")));
}

#[test]
fn images_follow_inherited_path_changes_and_can_only_be_requested_by_index() {
    use std::io::Read;
    let mut token = [0; 8];
    getrandom::fill(&mut token).unwrap();
    let dir = std::env::temp_dir().join(format!("leonsh-preview-{}", u64::from_ne_bytes(token)));
    for name in ["first", "second"] {
        let path = dir.join(name).join("art");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("图 1.svg"), format!("<svg>{name}</svg>")).unwrap();
    }
    let mut engine = LeoEngine::new();
    engine.new_outline();
    engine.ws.active_doc_mut().unwrap().outline.file_path =
        Some(dir.join("test.leo").to_string_lossy().into_owned());
    engine.set_body("@path first\n@path ignored".into());
    let chapter = engine.insert_child_at("0".into(), "Chapter".into());
    engine.set_body_at(
        chapter.clone(),
        "@path \"art\"\n![alt][ref]\n\n[ref]: 图%201.svg".into(),
    );
    engine.select(chapter);
    let url = engine.start_browser_preview();
    let mut stream = request_page(&url, "events", None);
    for name in ["first", "second"] {
        if name == "second" {
            engine.set_headline("0".into(), "@path second".into());
            assert!(engine.sync_browser_preview());
        }
        let update = event(&mut stream);
        let section = &update["changed"][0];
        assert_eq!(section["images"], serde_json::json!(["图%201.svg"]));
        assert!(section.get("base").is_none());
        assert!(!section["markdown"].as_str().unwrap().contains("@path"));
        let mut response = String::new();
        request_page(&url, "image/1/0", None)
            .read_to_string(&mut response)
            .unwrap();
        assert!(response.contains("Content-Type: image/svg+xml"));
        assert!(response.ends_with(&format!("<svg>{name}</svg>")));
    }
    for path in ["image/1/1", "image/1/test.leo", "image/23/0"] {
        assert!(
            request_page(&url, path, None)
                .lines()
                .next()
                .unwrap()
                .unwrap()
                .contains("404")
        );
    }
    assert!(images::read(&dir.join("first"), "%2E%2E/second/art/图%201.svg").is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn image_references_exclude_remote_urls_code_links_and_unused_definitions() {
    let body = r#"![a](a.png) ![b](https://example.org/b.jpg) ![c](%2Fc.jpg)

![d](file:///d.png) ![e](C:/e.gif) [f](f.jpg)

[unused]: g.png

~~~md
![sample](sample.jpg)
~~~"#;
    assert_eq!(images::references(body), ["a.png"]);
}

#[test]
fn streams_unsaved_changes_only_under_the_original_root() {
    let mut engine = LeoEngine::new();
    let file = engine.new_outline();
    engine.set_body("@language md\n@on-save1 do_not_run()\nIntroduction".into());
    let chapter = engine.insert_child_at("0".into(), "Chapter".into());
    engine.set_body_at(chapter.clone(), "A | B\n--- | ---\n1 | 2\n\n<< 专题 >>".into());
    let reference = engine.insert_child_at(chapter.clone(), "<< 专题 >>".into());
    engine.set_body_at(reference.clone(), "初稿".into());
    engine.insert_after_at("0".into(), "Outside".into());
    engine.select("0".into());
    let url = engine.start_browser_preview();
    assert!(url.starts_with("http://127.0.0.1:"));
    assert_eq!(url, engine.start_browser_preview());
    for (path, host) in [("unknown", None), ("", Some("untrusted.example"))] {
        assert!(
            request_page(&url, path, host)
                .lines()
                .next()
                .unwrap()
                .unwrap()
                .contains("404")
        );
    }
    let mut stream = request_page(&url, "events", None);
    let first = event(&mut stream);
    assert_eq!(first["selected"], 1);
    assert_eq!(first["order"], serde_json::json!([1, 2]));
    let body = first["changed"][1]["markdown"].as_str().unwrap();
    assert!(body.contains("A | B") && body.contains("初稿"));
    assert!(!first.to_string().contains("do_not_run"));
    engine.select(reference);
    engine.set_body("**定稿**".into());
    assert!(engine.sync_browser_preview());
    let edit = event(&mut stream);
    assert_eq!(edit["selected"], 2);
    assert!(edit.get("order").is_none());
    assert_eq!(edit["changed"].as_array().unwrap().len(), 1);
    assert_eq!(edit["changed"][0]["title"], "Chapter");
    assert!(
        edit["changed"][0]["markdown"]
            .as_str()
            .unwrap()
            .contains("**定稿**")
    );
    engine.set_headline(chapter.clone(), "Renamed".into());
    engine.new_outline();
    assert!(engine.sync_browser_preview());
    assert_eq!(event(&mut stream)["changed"][0]["title"], "Renamed");
    assert!(engine.switch_file(file));
    engine
        .ws
        .active_doc_mut()
        .unwrap()
        .outline
        .delete_node(&[0, 0])
        .unwrap();
    assert!(engine.sync_browser_preview());
    assert_eq!(event(&mut stream)["order"], serde_json::json!([1]));
    assert!(engine.close_file(file));
    assert!(!engine.sync_browser_preview());
    assert_eq!(stream.lines().count(), 1); // Blank line ending the last event.
}

#[test]
fn preserves_clones_and_reorders_nodes_without_resending_unchanged_bodies() {
    let mut outline = crate::model::Outline::new_empty();
    let root = outline.root_children[0].clone();
    outline.set_headline(&[0], "@auto-md book.md".into()).unwrap();
    let a = outline.insert_child(&[0], "A").unwrap();
    outline
        .set_body(&a, "<script>alert(1)</script>\n\n[bad](javascript:alert)".into())
        .unwrap();
    outline.clone_node(&a).unwrap();
    outline.insert_child(&[0], "@ignore secret").unwrap();
    outline.insert_child(&[0], "B").unwrap();
    let mut renderer = Renderer::default();
    let before = renderer.render(&outline.nodes, &root, Path::new(""));
    assert_eq!(before.len(), 4);
    assert_eq!(before[0].title, "book.md");
    assert_ne!(before[1].id, before[2].id);
    assert_eq!(before[1].markdown, before[2].markdown);
    outline.nodes.get_mut(&root).unwrap().children.rotate_right(1);
    let after = renderer.render(&outline.nodes, &root, Path::new(""));
    assert_eq!(after[1].title, "B");
    assert_eq!(after[1].id, before[3].id);
    let frame = Frame {
        page: after,
        selected: None,
        targets: renderer.targets.clone(),
    };
    assert_eq!(frame.targets[&before[3].id].relative, [0]);
    assert_eq!(frame.targets[&before[2].id].relative, [2]);
    assert!(updates(&before, &frame).contains("\"changed\":[]"));
}

#[test]
fn selection_alone_follows_the_exact_occurrence_inside_the_pinned_subtree() {
    let mut engine = LeoEngine::new();
    engine.new_outline();
    let root = engine.insert_child_at("0".into(), "abook".into());
    let c4 = engine.insert_child_at(root.clone(), "c4".into());
    let clone = engine
        .ws
        .active_doc_mut()
        .unwrap()
        .outline
        .clone_node(&[0, 0, 0])
        .unwrap();
    engine.select(root);
    let mut stream = request_page(&engine.start_browser_preview(), "events", None);
    let first = event(&mut stream);
    assert_eq!(first["order"], serde_json::json!([1, 2, 3]));
    for (position, selected) in [
        (c4, Some(2)),
        (crate::model::encode_pos(&clone), Some(3)),
        ("0".into(), None),
    ] {
        engine.select(position);
        assert!(engine.sync_browser_preview());
        let change = event(&mut stream);
        assert_eq!(change["selected"], serde_json::json!(selected));
        assert_eq!(change["changed"], serde_json::json!([]));
        assert!(change.get("order").is_none());
    }
}
