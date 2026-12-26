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
    let body = first["changed"][1]["html"].as_str().unwrap();
    assert!(body.contains("<table>") && body.contains("初稿"));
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
        edit["changed"][0]["html"]
            .as_str()
            .unwrap()
            .contains("<strong>定稿</strong>")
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
    let before = renderer.render(&outline.nodes, &root);
    assert_eq!(before.len(), 4);
    assert_eq!(before[0].title, "book.md");
    assert_ne!(before[1].id, before[2].id);
    assert_eq!(before[1].html, before[2].html);
    assert!(!before[1].html.contains("<script>"));
    assert!(!before[1].html.contains("href=\"javascript:"));
    outline.nodes.get_mut(&root).unwrap().children.rotate_right(1);
    let after = renderer.render(&outline.nodes, &root);
    assert_eq!(after[1].title, "B");
    assert_eq!(after[1].id, before[3].id);
    let frame = Frame {
        page: after,
        selected: None,
    };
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
