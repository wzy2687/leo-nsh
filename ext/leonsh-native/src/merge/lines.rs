//! Merge edits in common-ancestor line coordinates. Preserve the original
//! terminators, including CRLF and an unterminated final line.
use similar::{DiffTag, TextDiff};

pub(crate) fn merge_lines(base: &str, local: &str, remote: &str) -> Option<String> {
    if local == remote || remote == base {
        return Some(local.into());
    }
    if local == base {
        return Some(remote.into());
    }
    let mut edits = Vec::new();
    let original: Vec<_> = base.split_inclusive('\n').collect();
    for side in [local, remote] {
        let next: Vec<_> = side.split_inclusive('\n').collect();
        if original.len().max(next.len()) > 250_000 {
            return None;
        }
        let diff = TextDiff::configure().timeout(std::time::Duration::from_millis(500)).diff_slices(&original, &next);
        for op in diff.ops() {
            if op.tag() == DiffTag::Equal {
                continue;
            }
            let r = op.old_range();
            edits.push((r.start, r.end, next[op.new_range()].concat()));
        }
    }
    edits.sort();
    edits.dedup();
    let mut at = 0;
    let mut inserted = None;
    let mut out = String::new();
    for (start, end, text) in edits {
        if start < at || (start == end && inserted == Some(start)) {
            return None;
        }
        for line in &original[at..start] {
            out.push_str(line);
        }
        out.push_str(&text);
        inserted = (start == end).then_some(start);
        at = end;
    }
    for line in &original[at..] {
        out.push_str(line);
    }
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
