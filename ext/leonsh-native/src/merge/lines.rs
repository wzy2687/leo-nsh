//! Merge edits in common-ancestor line coordinates. Preserve the original
//! terminators, including CRLF and an unterminated final line.
use similar::{DiffTag, TextDiff};

fn split_lines(text: &str) -> Option<Vec<&str>> {
    const LIMIT: usize = 250_000;
    let lines: Vec<_> = text.split_inclusive('\n').take(LIMIT + 1).collect();
    (lines.len() <= LIMIT).then_some(lines)
}

pub(crate) fn merge_lines(base: &str, local: &str, remote: &str) -> Option<String> {
    if local == remote || remote == base {
        return Some(local.into());
    }
    if local == base {
        return Some(remote.into());
    }
    let original = split_lines(base)?;
    let left = split_lines(local)?;
    let right = split_lines(remote)?;
    // A diff can represent a substitution next to repeated lines as a
    // deletion and a distant insertion. Keep the original line coordinates
    // when all three versions have the same number of lines.
    if original.len() == left.len() && original.len() == right.len() {
        let mut out = String::new();
        for ((b, l), r) in original.iter().zip(&left).zip(&right) {
            if l == r || r == b {
                out.push_str(l);
            } else if l == b {
                out.push_str(r);
            } else {
                return None;
            }
        }
        return Some(out);
    }

    let mut edits = Vec::new();
    for next in [&left, &right] {
        // Anchor unchanged boundaries before matching internal insertions
        // and deletions, especially around repeated blank lines.
        let prefix = original.iter().zip(next).take_while(|(a, b)| a == b).count();
        let tail = original[prefix..].iter().rev().zip(next[prefix..].iter().rev());
        let suffix = tail.take_while(|(a, b)| a == b).count();
        let old = &original[prefix..original.len() - suffix];
        let new = &next[prefix..next.len() - suffix];
        let diff = TextDiff::configure()
            .timeout(std::time::Duration::from_millis(500))
            .diff_slices(old, new);
        for op in diff.ops() {
            if op.tag() == DiffTag::Equal {
                continue;
            }
            let range = op.old_range();
            let r = prefix + range.start..prefix + range.end;
            let replacement = &new[op.new_range()];
            // Diff groups adjacent substitutions into a single edit. With a
            // one-to-one mapping we can deduplicate a shared line even when
            // its neighbours changed on different devices. Keep inserts,
            // deletions and unequal replacements atomic.
            if r.len() > 1 && r.len() == replacement.len() {
                for (i, line) in r.zip(replacement) {
                    edits.push((i, i + 1, std::slice::from_ref(line)));
                }
            } else {
                edits.push((r.start, r.end, replacement));
            }
        }
    }
    edits.sort_unstable();
    edits.dedup();
    let mut at = 0;
    let mut inserted = None;
    let mut out = String::new();
    let mut append = |lines: &[&str]| {
        // An unterminated final line cannot precede another device's
        // append. Never silently concatenate two distinct lines.
        if !lines.is_empty() && !out.is_empty() && !out.ends_with('\n') {
            return None;
        }
        out.extend(lines.iter().copied());
        Some(())
    };
    for (start, end, text) in edits {
        if start < at || (start == end && inserted == Some(start)) {
            return None;
        }
        append(&original[at..start])?;
        append(text)?;
        inserted = (start == end).then_some(start);
        at = end;
    }
    append(&original[at..])?;
    Some(out)
}

#[test]
fn preserves_line_endings_and_rejects_ambiguous_overlaps() {
    let base = "a\r\nb\r\nc";
    assert_eq!(merge_lines(base, "A\r\nb\r\nc", "a\r\nb\r\nC").unwrap(), "A\r\nb\r\nC");
    assert_eq!(merge_lines("a\nb\n", "a\nb\nc\n", "a\nd\nb\n").unwrap(), "a\nd\nb\nc\n");
    assert!(merge_lines(base, "x", "y").is_none());
    assert!(merge_lines("a\n", "a\nb\n", "a\nc\n").is_none());
}

#[test]
fn adjacent_replacements_share_only_the_identical_lines() {
    let base = "one\ntwo\nthree\n";
    let left = "A\nshared\nthree\n";
    let right = "one\nshared\nB\n";
    for (a, b) in [(left, right), (right, left)] {
        assert_eq!(merge_lines(base, a, b).as_deref(), Some("A\nshared\nB\n"));
    }
    // An insertion beyond an unchanged anchor takes the diff path.
    assert_eq!(
        merge_lines(
            &format!("{base}tail\n"),
            &format!("{left}tail\n"),
            &format!("{right}tail\nextra\n")
        )
        .as_deref(),
        Some("A\nshared\nB\ntail\nextra\n")
    );
    assert!(merge_lines(base, left, "one\nother\nB\n").is_none());
    assert!(merge_lines(base, "joined\nthree\n", right).is_none());
}

#[test]
fn repeated_lines_cannot_displace_an_independent_edit() {
    let base = "a\nb\nb\n";
    let first = "b\nb\nb\n";
    for (second, expected) in [
        ("a\na\nb\n", "b\na\nb\n"),
        ("a\nX\nb\nextra\n", "b\nX\nb\nextra\n"),
        ("a\nX\nb\nb\n", "b\nX\nb\nb\n"),
    ] {
        assert_eq!(merge_lines(base, first, second).as_deref(), Some(expected));
        assert_eq!(merge_lines(base, second, first).as_deref(), Some(expected));
    }
    assert!(merge_lines(base, first, "X\nb\nb\n").is_none());
}

#[test]
fn removing_the_final_newline_must_not_join_a_concurrent_append() {
    for newline in ["\n", "\r\n"] {
        let base = format!("one{newline}two{newline}");
        let append = format!("{base}three{newline}");
        let edit = format!("one{newline}TWO");
        assert!(merge_lines(&base, &edit, &append).is_none());
        assert!(merge_lines(&base, &append, &edit).is_none());
        assert!(merge_lines(&base, base.trim_end(), &append).is_none());
        assert_eq!(
            merge_lines(&base, &format!("{edit}{newline}"), &append).unwrap(),
            format!("{edit}{newline}three{newline}")
        );
    }
}
