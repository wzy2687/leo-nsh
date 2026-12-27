use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use uuid::Uuid;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("leonsh-create-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        // Discovery would fail if the offline command tried to enumerate this file.
        fs::write(dir.join("not-a-directory"), "").unwrap();
        Self(dir)
    }

    fn create(&self, name: &str, input: Option<&[u8]>) -> Value {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_leonsh"));
        cmd.current_dir(&self.0)
            .env("LEONSH_AI_DIR", self.0.join("not-a-directory"))
            .args(["create", name])
            .stdout(Stdio::piped());
        if input.is_some() {
            cmd.arg("--stdin").stdin(Stdio::piped());
        }
        let mut child = cmd.spawn().unwrap();
        if let Some(bytes) = input {
            child.stdin.take().unwrap().write_all(bytes).unwrap();
        }
        let output = child.wait_with_output().unwrap();
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["ok"], output.status.success());
        result
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn guide_examples_create_and_target_the_same_outline() {
    let dir = Sandbox::new();
    let output = Command::new(env!("CARGO_BIN_EXE_leonsh"))
        .current_dir(&dir.0)
        .env("LEONSH_AI_DIR", dir.0.join("not-a-directory"))
        .arg("guide")
        .output()
        .unwrap();
    assert!(output.status.success());
    let guide = String::from_utf8(output.stdout).unwrap();
    let mut examples = guide
        .split("```json")
        .skip(1)
        .map(|block| block.split_once("```").unwrap().0.trim());
    let tree = examples.next().unwrap();
    let result = dir.create("abook.leojs", Some(tree.as_bytes()));
    assert_eq!(result["nodeCount"], 5, "{result}");
    let outline: Value =
        serde_json::from_slice(&fs::read(dir.0.join("abook.leojs")).unwrap()).unwrap();
    let chapter = &outline["vnodes"][0]["children"][1];
    assert_eq!(chapter["vh"], "c2");
    let edits = examples
        .next()
        .unwrap()
        .replace("GNX_FROM_READ", chapter["gnx"].as_str().unwrap());
    let batch: leonsh_ai::Batch = serde_json::from_str(&edits).unwrap();
    assert_eq!(batch.edits.len(), 2);
    for edit in batch.edits {
        assert_eq!(edit.pos, "0/1");
        assert_eq!(edit.gnx, chapter["gnx"]);
    }
}

#[test]
fn offline_xml_preserves_the_tree_and_never_runs_directives() {
    let dir = Sandbox::new();
    let name = "读书 笔记.leo";
    let tree = "\u{feff}".to_owned()
        + r#"{"headline":"书 & <笔记>","body":"@language md\r\n<&> 📚",
        "children":[{"headline":"@file external.txt","children":[{"headline":"<< 专题 >>"}]}]}"#;
    let result = dir.create(name, Some(tree.as_bytes()));
    assert_eq!(result["created"], true, "{result}");
    assert_eq!(result["nodeCount"], 3);
    let root = result["rootGnxs"][0].as_str().unwrap();
    assert_eq!(Uuid::parse_str(root).unwrap().get_version_num(), 4);
    let xml = fs::read_to_string(dir.0.join(name)).unwrap();
    assert!(xml.contains(&format!(
        r#"<v t="{root}" a="E"><vh>书 &amp; &lt;笔记&gt;</vh>"#
    )));
    assert!(xml.contains(&format!(
        "<t tx=\"{root}\">@language md\n&lt;&amp;&gt; 📚</t>"
    )));
    assert!(xml.contains("<vh>&lt;&lt; 专题 &gt;&gt;</vh>"));
    assert!(!dir.0.join("external.txt").exists());
    assert_eq!(dir.create(name, None)["error"], "file_exists");
    assert_eq!(fs::read_to_string(dir.0.join(name)).unwrap(), xml);
}

#[test]
fn offline_leojs_supports_multiple_roots_and_an_empty_starter() {
    let dir = Sandbox::new();
    let name = "book.leojs";
    let payload =
        br#"[{"headline":"A","children":[{"headline":"B","body":"text"}]},{"headline":"A"}]"#;
    let result = dir.create(name, Some(payload));
    assert_eq!(result["nodeCount"], 3, "{result}");
    let js: Value = serde_json::from_slice(&fs::read(dir.0.join(name)).unwrap()).unwrap();
    assert_eq!(js["leoHeader"]["fileFormat"], 2);
    let v = &js["vnodes"];
    assert_eq!(result["rootGnxs"][0], v[0]["gnx"]);
    assert_eq!(result["rootGnxs"][1], v[1]["gnx"]);
    assert_ne!(v[0]["gnx"], v[1]["gnx"]);
    let child = &v[0]["children"][0];
    assert_eq!(child["vh"], "B");
    assert_eq!(js["tnodes"][child["gnx"].as_str().unwrap()], "text");

    assert_eq!(dir.create("草稿.leo", None)["nodeCount"], 1);
    assert!(
        fs::read_to_string(dir.0.join("草稿.leo"))
            .unwrap()
            .contains("<vh>草稿</vh>")
    );
}

#[test]
fn invalid_input_leaves_no_file() {
    let dir = Sandbox::new();
    let bad: &[&[u8]] = &[
        b"",
        b"\xff",
        b"[]",
        b"{}",
        br#"{"headline":"x","gnx":"user-supplied"}"#,
        br#"{"headline":"x","children":[{"headline":"y","typo":true}]}"#,
        br#"{"headline":"x\ny"}"#,
        br#"{"headline":"x","body":"\u0000"}"#,
    ];
    for input in bad {
        let result = dir.create("bad.leo", Some(input));
        assert_eq!(result["ok"], false, "{result}");
        assert!(!dir.0.join("bad.leo").exists());
    }
    assert_eq!(dir.create("bad.txt", None)["ok"], false);
    assert!(!dir.0.join("bad.txt").exists());
    assert_eq!(
        dir.create("bad.leo", Some(&vec![b' '; leonsh_ai::MAX_REQUEST + 1]))["error"],
        "request_too_large"
    );
}
