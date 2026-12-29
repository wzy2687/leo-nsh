use super::*;
use crate::xml::{parse_leo_xml, write_leo_xml};

/// Space-separated GNXs represent ordered occurrences, including duplicates.
fn tree(roots: &str, edges: &[(&str, &str)]) -> Outline {
    fn ids(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }
    let mut doc = Outline::new_empty();
    doc.nodes.clear();
    doc.root_children = ids(roots);
    for id in roots.split_whitespace().chain(edges.iter().flat_map(|(_, kids)| kids.split_whitespace())) {
        doc.nodes.insert(id.to_owned(), VNode::new(id, id, ""));
    }
    for &(parent, kids) in edges {
        doc.nodes.get_mut(parent).unwrap().children = ids(kids);
    }
    doc
}

fn run(b: &Outline, l: &Outline, r: &Outline) -> Result<Outline, MergeError> {
    let xml = LeoMerge::merge(
        MergeBase::Xml(&write_leo_xml(b).unwrap()),
        &write_leo_xml(l).unwrap(),
        &write_leo_xml(r).unwrap(),
    )?;
    Ok(parse_leo_xml(&xml).unwrap())
}

fn conflicts(b: &Outline, l: &Outline, r: &Outline) -> Vec<Conflict> {
    match run(b, l, r) {
        Err(MergeError::Conflicts { conflicts }) => conflicts,
        other => panic!("expected conflicts, got {other:?}"),
    }
}

#[cfg(feature = "sync")]
#[test]
fn manual_body_choice_keeps_the_other_edits_and_rejects_incomplete_choices() {
    let base = tree("root", &[("root", "a b a")]);
    let mut local = base.clone();
    let mut remote = base.clone();
    local.nodes.get_mut("a").unwrap().body = "office".into();
    remote.nodes.get_mut("a").unwrap().body = "home".into();
    local.nodes.get_mut("b").unwrap().headline = "local heading".into();
    remote.nodes.get_mut("b").unwrap().body = "remote body".into();
    let b = write_leo_xml(&base).unwrap();
    let l = write_leo_xml(&local).unwrap();
    let r = write_leo_xml(&remote).unwrap();
    assert!(LeoMerge::resolve_fields(&b, &l, &r, &[]).is_err());
    let choice = |id: &str| (id.into(), "Body".into(), "edited together".into());
    assert!(LeoMerge::resolve_fields(&b, &l, &r, &[choice("b")]).is_err());
    let xml = LeoMerge::resolve_fields(&b, &l, &r, &[choice("a")]).unwrap();
    let doc = parse_leo_xml(&xml).unwrap();
    assert_eq!(doc.nodes["root"].children, ["a", "b", "a"]);
    assert_eq!(doc.nodes["a"].body, "edited together");
    assert_eq!(doc.nodes["b"].headline, "local heading");
    assert_eq!(doc.nodes["b"].body, "remote body");
}

#[test]
fn explicit_empty_base_preserves_both_roots_even_with_identical_titles() {
    let mut x = Outline::new_empty();
    let mut y = Outline::new_empty();
    let gx = x.root_children[0].clone();
    let gy = y.root_children[0].clone();
    assert_ne!(gx, gy);
    x.set_headline(&[0], "X".into()).unwrap();
    y.set_headline(&[0], "Y".into()).unwrap();
    for same_name in [false, true] {
        if same_name {
            y.set_headline(&[0], "X".into()).unwrap();
        }
        let (a, b) = (write_leo_xml(&x).unwrap(), write_leo_xml(&y).unwrap());
        for (l, r, expected) in [(&b, &a, [&gx, &gy]), (&a, &b, [&gy, &gx])] {
            let merged = LeoMerge::merge(MergeBase::Empty, l, r).unwrap();
            let out = parse_leo_xml(&merged).unwrap();
            assert_eq!(out.root_children.iter().collect::<Vec<_>>(), expected);
            assert_eq!(out.nodes.len(), 2);
            assert_eq!(out.nodes[&gx].headline, "X");
            assert_eq!(out.nodes[&gy].headline, if same_name { "X" } else { "Y" });
            assert_eq!(LeoMerge::merge(MergeBase::Empty, l, &merged).unwrap(), merged);
        }
    }
}

#[test]
fn missing_invalid_and_explicit_empty_are_different() {
    let x = write_leo_xml(&Outline::new_empty()).unwrap();
    assert_eq!(LeoMerge::merge(MergeBase::Missing, &x, &x), Err(MergeError::MissingBase));
    for bad in ["", "not xml", "<leo_file><vnodes/><tnodes/></leo_file>", &x[..x.len() - 4]] {
        assert!(matches!(
            LeoMerge::merge(MergeBase::Xml(bad), &x, &x),
            Err(MergeError::InvalidXml { version: Version::Base, .. })
        ));
    }
}

#[test]
fn default_node_renames_conflict_but_insertions_do_not() {
    let base = Outline::new_empty();
    let g = &base.root_children[0];
    let (mut a, mut b) = (base.clone(), base.clone());
    a.set_headline(&[0], "X".into()).unwrap();
    b.set_headline(&[0], "Y".into()).unwrap();
    assert_eq!(conflicts(&base, &a, &b), [Conflict::Field { gnx: g.clone(), field: Field::Headline }]);
    assert_eq!(run(&base, &a, &a).unwrap().nodes[g].headline, "X");

    b = base.clone();
    b.insert_node(&[0], "Y").unwrap();
    let y = b.root_children[1].clone();
    let mixed = run(&base, &b, &a).unwrap();
    assert_eq!(mixed.root_children, [g.clone(), y.clone()]);
    assert_eq!(mixed.nodes[g].headline, "X");
    a = base.clone();
    a.insert_node(&[0], "X").unwrap();
    let added = run(&base, &b, &a).unwrap();
    assert_eq!(added.root_children, [g.clone(), a.root_children[1].clone(), y]);
    assert_eq!(added.nodes[g].headline, "New Outline");
}

#[test]
fn independent_edits_merge_per_field_and_attribute_key() {
    let mut base = tree("A B", &[]);
    let n = base.nodes.get_mut("A").unwrap();
    n.ua.insert("removed".into(), "before".into());
    n.tua.insert("str_empty".into(), "before".into());
    let (mut local, mut remote) = (base.clone(), base.clone());
    let a = local.nodes.get_mut("A").unwrap();
    a.headline = "Title <&>".into();
    a.ua.remove("removed");
    a.tua.insert("str_left".into(), "L".into());
    local.nodes.get_mut("B").unwrap().body = "Second".into();
    let a = remote.nodes.get_mut("A").unwrap();
    a.body = "正文 & <code>\n".into();
    a.marked = true;
    a.ua.insert("right".into(), "R".into());
    a.tua.insert("str_empty".into(), String::new());
    let out = run(&base, &local, &remote).unwrap();
    let a = &out.nodes["A"];
    assert_eq!(a.headline, "Title <&>");
    assert_eq!(a.body, "正文 & <code>\n");
    assert!(a.marked && !a.ua.contains_key("removed"));
    assert_eq!(a.ua["right"], "R");
    assert_eq!(a.tua["str_empty"], "");
    assert_eq!(a.tua["str_left"], "L");
    assert_eq!(out.nodes["B"].body, "Second");
}

#[test]
fn reports_each_shared_field_once_and_distinguishes_missing_from_empty() {
    let mut base = tree("X X X", &[]);
    base.nodes.get_mut("X").unwrap().tua.insert("k".into(), "old".into());
    let (mut a, mut b) = (base.clone(), base.clone());
    a.nodes.get_mut("X").unwrap().tua.remove("k");
    b.nodes.get_mut("X").unwrap().tua.insert("k".into(), String::new());
    a.set_body(&[0], "L".into()).unwrap();
    b.set_body(&[2], "R".into()).unwrap();
    assert_eq!(
        conflicts(&base, &a, &b),
        [
            Conflict::Field { gnx: "X".into(), field: Field::Body },
            Conflict::Field { gnx: "X".into(), field: Field::TAttribute("k".into()) },
        ]
    );
}

#[test]
fn real_md_ex_reopens_with_both_edits_and_shared_identity() {
    let raw = include_str!("../../../../docs/md-ex.leo");
    let base = parse_leo_xml(raw).unwrap();
    let (mut a, mut b) = (base.clone(), base.clone());
    let id = "mdex.20261227090000.25";
    a.nodes.get_mut(id).unwrap().headline = "改过的标题".into();
    b.nodes.get_mut(id).unwrap().body = "另一台机器上的正文".into();
    let merged =
        LeoMerge::merge(MergeBase::Xml(raw), &write_leo_xml(&a).unwrap(), &write_leo_xml(&b).unwrap()).unwrap();
    let out = parse_leo_xml(&merged).unwrap();
    assert_eq!(out.nodes.len(), base.nodes.len());
    assert_eq!(out.ref_counts(), base.ref_counts());
    assert_eq!(out.ref_counts()[id], 2);
    for parent in ["mdex.20261227090000.16", "mdex.20261227090000.17"] {
        let n = &out.nodes[&out.nodes[parent].children[0]];
        assert_eq!(n.gnx, id);
        assert_eq!(n.headline, "改过的标题");
        assert_eq!(n.body, "另一台机器上的正文");
    }
}

#[test]
fn append_order_and_replay_preserve_multiplicity_across_three_devices() {
    let base = tree("p", &[("p", "x x")]);
    let a = tree("p", &[("p", "x x a1 a2")]);
    let b = tree("p", &[("p", "x x b")]);
    let c = tree("p", &[("p", "x x c")]);
    let ab = run(&base, &b, &a).unwrap();
    let abc = run(&base, &c, &ab).unwrap();
    assert_eq!(abc.nodes["p"].children, ["x", "x", "a1", "a2", "b", "c"]);
    for retry in [&a, &b, &c, &abc] {
        assert_eq!(run(&base, retry, &abc).unwrap().nodes, abc.nodes);
    }
}

#[test]
fn distinct_gaps_compose_but_competing_middle_order_and_reorders_conflict() {
    let base = tree("A B C", &[]);
    let a = tree("A X B C", &[]);
    let b = tree("A B Y C", &[]);
    assert_eq!(run(&base, &a, &b).unwrap().root_children, ["A", "X", "B", "Y", "C"]);
    for other in [tree("A Y B C", &[]), tree("C B A", &[])] {
        assert_eq!(conflicts(&base, &a, &other), [Conflict::Children { parent: HIDDEN_ROOT_GNX.into() }]);
    }
    assert_eq!(run(&base, &tree("C B A", &[]), &base).unwrap().root_children, ["C", "B", "A"]);
}

#[test]
fn legacy_collision_and_competing_new_node_placements_are_not_clones() {
    let base = tree("p q", &[]);
    let a = tree("p q", &[("p", "wzy.20260101010101.1")]);
    let mut b = a.clone();
    b.set_body(&[0, 0], "different".into()).unwrap();
    for other in [b, tree("p q", &[("q", "wzy.20260101010101.1")])] {
        assert_eq!(conflicts(&base, &a, &other), [Conflict::Identity { gnx: "wzy.20260101010101.1".into() }]);
    }
}

#[test]
fn move_and_new_siblings_merge_only_at_intact_gaps() {
    let b = tree("A B C D", &[]);
    let l = tree("B A C D", &[]);
    let r = tree("A B C X D Y", &[]);
    for o in [run(&b, &l, &r).unwrap(), run(&b, &r, &l).unwrap()] {
        assert_eq!(o.root_children, ["B", "A", "C", "X", "D", "Y"]);
    }
    for other in ["A X B C D", "X A B C D", "A B D C"] {
        assert!(run(&b, &l, &tree(other, &[])).is_err());
    }
}

#[test]
fn simultaneous_moves_conflict_while_clones_keep_both_new_references() {
    let base = tree("x p q", &[]);
    let a = tree("p q", &[("p", "x")]);
    let b = tree("p q", &[("q", "x")]);
    assert_eq!(conflicts(&base, &a, &b), [Conflict::Placement { gnx: "x".into() }]);
    let a = tree("x p q", &[("p", "x")]);
    let b = tree("x p q", &[("q", "x")]);
    let result = run(&base, &a, &b).unwrap();
    assert_eq!(result.ref_counts()["x"], 3);
    assert_eq!(result.nodes["p"].children, ["x"]);
    assert_eq!(result.nodes["q"].children, ["x"]);
}

#[test]
fn moves_clone_creation_and_clone_removal_combine_with_body_changes() {
    for (base, edited, count) in [
        (tree("x p", &[]), tree("p", &[("p", "x")]), 1),
        (tree("x p", &[]), tree("x p", &[("p", "x")]), 2),
        (tree("x p", &[("p", "x")]), tree("p", &[("p", "x")]), 1),
    ] {
        let mut body = base.clone();
        body.nodes.get_mut("x").unwrap().body = "edited".into();
        let out = run(&base, &edited, &body).unwrap();
        assert_eq!(out.ref_counts()["x"], count);
        assert_eq!(out.nodes["x"].body, "edited");
        assert_eq!(out.nodes["p"].children, ["x"]);
    }
}

#[test]
fn deletion_checks_the_entire_subtree_and_last_reference() {
    let base = tree("root p", &[("p", "x")]);
    let deleted = tree("root", &[]);
    assert_eq!(run(&base, &base, &deleted).unwrap().nodes, deleted.nodes);
    let mut edit = base.clone();
    edit.nodes.get_mut("x").unwrap().body = "keep".into();
    let added = tree("root p", &[("p", "x new")]);
    for (doc, g) in [(&edit, "x"), (&added, "p")] {
        assert_eq!(
            conflicts(&base, &deleted, doc),
            [Conflict::DeleteModify { gnx: g.into(), deleted_in: Version::Local }]
        );
        assert_eq!(
            conflicts(&base, doc, &deleted),
            [Conflict::DeleteModify { gnx: g.into(), deleted_in: Version::Remote }]
        );
    }
}

#[test]
fn legal_moves_can_form_a_disconnected_cycle_and_must_not_disappear() {
    let base = tree("keep p q", &[("p", "a")]);
    let a = tree("keep q", &[("q", "p"), ("p", "a")]);
    let b = tree("keep p", &[("p", "a q")]);
    assert!(matches!(conflicts(&base, &a, &b).as_slice(),
        [Conflict::Cycle { gnx }] if gnx == "p" || gnx == "q"));
}

#[test]
fn loss_of_all_references_and_empty_results_are_blocked() {
    let base = tree("p q", &[("p", "x"), ("q", "x")]);
    let a = tree("p q", &[("p", "x")]);
    let b = tree("p q", &[("q", "x")]);
    assert_eq!(conflicts(&base, &a, &b), [Conflict::Unreachable { gnx: "x".into() }]);
    assert_eq!(conflicts(&tree("p q", &[]), &tree("p", &[]), &tree("q", &[])), [Conflict::EmptyOutline]);
    let mut broken = tree("p", &[]);
    broken.root_children.push("gone".into());
    assert_eq!(structure::validate(&broken), Err(Conflict::Dangling { gnx: "gone".into() }));
}

#[test]
fn malformed_or_ambiguous_xml_does_not_become_an_edit() {
    let good = write_leo_xml(&tree("g", &[])).unwrap();
    for (vs, ts) in [
        ("<v t='x'/>", ""),
        ("<v t='x'><vh>x</vh><v t='x'/></v>", ""),
        ("<v t='x'><vh>x</vh></v><v t='x'><vh>y</vh></v>", ""),
        ("<v t='x'><vh>x</vh></v>", "<t tx='x'/><t tx='x'/>"),
        ("<v t='x'><vh>x</vh></v>", "<t tx='other'/>"),
        ("<v t='hidden-root-vnode-gnx'><vh>x</vh></v>", ""),
    ] {
        let raw = format!("<leo_file><vnodes>{vs}</vnodes><tnodes>{ts}</tnodes></leo_file>");
        assert!(matches!(
            LeoMerge::merge(MergeBase::Xml(&good), &good, &raw),
            Err(MergeError::InvalidXml { version: Version::Remote, .. })
        ));
    }
}

#[test]
fn external_dependencies_are_reported_without_reading_or_writing_paths() {
    let mut doc = tree("x", &[]);
    let plain = write_leo_xml(&doc).unwrap();
    for headline in [
        "@file missing.py",
        "@auto-md book.md",
        "@clean file.txt",
        "@edit file",
        "@shadow read.py",
        "@auto-rst article.rst",
        "@file\tmissing.py",
    ] {
        doc.set_headline(&[0], headline.into()).unwrap();
        let ext = write_leo_xml(&doc).unwrap();
        assert_eq!(
            LeoMerge::merge(MergeBase::Xml(&plain), &ext, &plain),
            Err(MergeError::ExternalFiles { version: Version::Local, headlines: vec![headline.to_owned()] })
        );
    }
    doc.set_body(&[0], "@ignore\n".into()).unwrap();
    let ignored = write_leo_xml(&doc).unwrap();
    assert!(LeoMerge::merge(MergeBase::Xml(&plain), &ignored, &plain).is_ok());
}

#[test]
fn combinations_cannot_activate_a_previously_ignored_file() {
    let mut base = tree("p", &[("p", "x")]);
    base.set_headline(&[0], "@ignore".into()).unwrap();
    let mut a = base.clone();
    a.set_headline(&[0], "active".into()).unwrap();
    let mut b = base.clone();
    b.set_headline(&[0, 0], "@file external.py".into()).unwrap();
    assert!(matches!(run(&base, &a, &b), Err(MergeError::ExternalFiles { version: Version::Result, .. })));
}

#[test]
fn new_clones_with_shared_attributes_survive_append_and_round_trip() {
    let base = tree("p", &[]);
    let mut a = tree("p x x", &[]);
    a.nodes.get_mut("x").unwrap().ua.insert("str_tag".into(), "keep".into());
    let b = tree("p y", &[]);
    let out = run(&base, &b, &a).unwrap();
    assert_eq!(out.root_children, ["p", "x", "x", "y"]);
    assert_eq!(out.nodes["x"].ua["str_tag"], "keep");
    assert_eq!(run(&base, &a, &out).unwrap().root_children, out.root_children);
}

#[test]
fn clone_occurrences_with_ambiguous_edits_are_not_coalesced() {
    let base = tree("p q r", &[("p", "x"), ("q", "x")]);
    let a = tree("p q r", &[("p", "x"), ("r", "x")]);
    let b = tree("p q r", &[("q", "x"), ("r", "x")]);
    assert_eq!(conflicts(&base, &a, &b), [Conflict::Placement { gnx: "x".into() }]);
    let repeated = tree("x x", &[]);
    assert_eq!(
        conflicts(&repeated, &tree("x x x", &[]), &tree("x x x x", &[])),
        [Conflict::Children { parent: HIDDEN_ROOT_GNX.into() }]
    );
}

#[test]
fn expansion_and_script_text_do_not_change_merge_semantics() {
    let base = tree("p", &[("p", "x")]);
    let mut local = base.clone();
    local.set_expanded(&[0], true);
    let mut remote = base.clone();
    let body = "@on-save1 @command not_installed\n<< 专题 >>\n";
    remote.set_body(&[0], body.into()).unwrap();
    let out = run(&base, &local, &remote).unwrap();
    assert_eq!(out.nodes["p"].body, body);
    assert!(out.is_expanded(&[0]));
}

#[test]
fn writer_depth_limit_is_checked_before_serialization() {
    let mut long = tree("0", &[]);
    for i in 1..=xml::MAX_VNODE_DEPTH {
        let id = i.to_string();
        long.nodes.get_mut(&(i - 1).to_string()).unwrap().children.push(id.clone());
        long.nodes.insert(id.clone(), VNode::new(id, "deep", ""));
    }
    assert_eq!(structure::validate(&long), Err(Conflict::DepthLimit));
}
