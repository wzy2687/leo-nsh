//! Unified Undo/Redo manager covering both outline structure mutations and node text edits.

use crate::model::{Outline, OutlineSnapshot};
use std::time::{Duration, Instant};

const MAX_UNDO_DEPTH: usize = 200;
const COALESCE_WINDOW: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone)]
struct UndoEntry {
    seq: u64,
    label: String,
    snapshot: OutlineSnapshot,
    coalesce_key: Option<String>,
    timestamp: Instant,
}

/// Snapshot of undo/redo metadata taken before a command that may fail or change nothing.
#[derive(Debug, Clone)]
pub struct UndoCheckpoint {
    next_seq: u64,
    prev_oldest: Option<UndoEntry>,
    prev_redo: Vec<UndoEntry>,
}

#[derive(Debug, Default)]
pub struct UndoManager {
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    next_seq: u64,
}

impl UndoManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Saves the pre-mutation state onto the undo stack.
    /// If `coalesce_key` matches the top entry within `COALESCE_WINDOW` (e.g., continuous body typing),
    /// the existing pre-edit snapshot is kept so one Undo reverses the whole typing burst.
    pub fn record(&mut self, outline: &Outline, label: impl Into<String>, coalesce_key: Option<String>) {
        let now = Instant::now();
        if let (Some(key), Some(top)) = (&coalesce_key, self.undo_stack.last_mut()) {
            if top.coalesce_key.as_deref() == Some(key.as_str())
                && now.duration_since(top.timestamp) <= COALESCE_WINDOW
            {
                top.timestamp = now;
                self.redo_stack.clear();
                return;
            }
        }

        let seq = self.next_seq;
        self.next_seq += 1;
        self.undo_stack.push(UndoEntry {
            seq,
            label: label.into(),
            snapshot: outline.snapshot(),
            coalesce_key,
            timestamp: now,
        });
        if self.undo_stack.len() > MAX_UNDO_DEPTH {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Takes back the newest undo step if it is the one called `label`: for a step that was
    /// recorded ahead of work that then changed nothing.
    pub fn forget_top(&mut self, label: &str) {
        if self.undo_stack.last().map(|e| e.label.as_str()) == Some(label) {
            self.undo_stack.pop();
        }
    }

    /// Captures undo/redo state ahead of work that may fail or change nothing.
    pub fn checkpoint(&self) -> UndoCheckpoint {
        UndoCheckpoint {
            next_seq: self.next_seq,
            prev_oldest: self.undo_stack.first().cloned(),
            prev_redo: self.redo_stack.clone(),
        }
    }

    /// Takes back any steps recorded since `cp` if the outline is still what it was when they were
    /// recorded, restoring any evicted oldest entry and the prior redo stack when nothing changed.
    pub fn rollback_if_unchanged(&mut self, cp: UndoCheckpoint, outline: &Outline) {
        let now = outline.snapshot();
        self.rollback_while(cp, |before| *before == now);
    }

    /// Takes back every step recorded since `cp`, whatever the outline is now: for work that is
    /// known to have changed nothing a step could undo (a script that only read the outline, or
    /// only moved the selection, which is part of a step but not a change of its own).
    pub fn rollback(&mut self, cp: UndoCheckpoint) {
        self.rollback_while(cp, |_| true);
    }

    fn rollback_while(&mut self, cp: UndoCheckpoint, unchanged: impl Fn(&OutlineSnapshot) -> bool) {
        if self.next_seq == cp.next_seq {
            return;
        }
        while self
            .undo_stack
            .last()
            .is_some_and(|e| e.seq >= cp.next_seq && unchanged(&e.snapshot))
        {
            self.undo_stack.pop();
        }
        let all_reverted = self
            .undo_stack
            .last()
            .map(|e| e.seq < cp.next_seq)
            .unwrap_or(true);
        if all_reverted {
            if let Some(oldest) = cp.prev_oldest {
                if self.undo_stack.first().map(|e| e.seq) != Some(oldest.seq) {
                    self.undo_stack.insert(0, oldest);
                }
            }
            self.redo_stack = cp.prev_redo;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self, outline: &mut Outline) -> Option<String> {
        let entry = self.undo_stack.pop()?;
        let current = outline.snapshot();
        outline.restore(entry.snapshot);
        self.redo_stack.push(UndoEntry {
            seq: entry.seq,
            label: entry.label.clone(),
            snapshot: current,
            coalesce_key: None,
            timestamp: Instant::now(),
        });
        Some(entry.label)
    }

    pub fn redo(&mut self, outline: &mut Outline) -> Option<String> {
        let entry = self.redo_stack.pop()?;
        let current = outline.snapshot();
        outline.restore(entry.snapshot);
        self.undo_stack.push(UndoEntry {
            seq: entry.seq,
            label: entry.label.clone(),
            snapshot: current,
            coalesce_key: None,
            timestamp: Instant::now(),
        });
        Some(entry.label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_and_redo_restore_clones_and_body() {
        let mut o = Outline::new_empty();
        let mut um = UndoManager::new();

        um.record(&o, "Insert Node", None);
        o.insert_node(&[0], "Second").unwrap();
        assert_eq!(o.root_children.len(), 2);

        um.record(&o, "Clone Node", None);
        o.clone_node(&[1]).unwrap();
        assert_eq!(o.root_children.len(), 3);

        assert_eq!(um.undo(&mut o).as_deref(), Some("Clone Node"));
        assert_eq!(o.root_children.len(), 2);

        assert_eq!(um.undo(&mut o).as_deref(), Some("Insert Node"));
        assert_eq!(o.root_children.len(), 1);

        assert_eq!(um.redo(&mut o).as_deref(), Some("Insert Node"));
        assert_eq!(o.root_children.len(), 2);
    }

    #[test]
    fn rollback_preserves_redo_and_works_at_max_depth() {
        let mut o = Outline::new_empty();
        let mut um = UndoManager::new();

        for i in 0..MAX_UNDO_DEPTH {
            um.record(&o, format!("Edit {i}"), None);
            o.set_body(&[0], format!("v{i}")).unwrap();
        }
        assert_eq!(um.undo_stack.len(), MAX_UNDO_DEPTH);
        let oldest_seq = um.undo_stack[0].seq;

        // Undo one step so redo_stack is non-empty, then simulate a full-stack no-op.
        assert_eq!(um.undo(&mut o).as_deref(), Some("Edit 199"));
        assert!(um.can_redo());

        let cp = um.checkpoint();
        um.record(&o, "No-op", None);
        um.rollback_if_unchanged(cp, &o);
        assert!(um.can_redo(), "failed/no-op command must not wipe redo stack");
        assert_eq!(um.undo_stack.len(), MAX_UNDO_DEPTH - 1);

        // Fill back to MAX_UNDO_DEPTH and verify rollback at capacity restores evicted oldest step.
        um.record(&o, "Fill", None);
        o.set_body(&[0], "filled".into()).unwrap();
        assert_eq!(um.undo_stack.len(), MAX_UNDO_DEPTH);
        assert_eq!(um.undo_stack[0].seq, oldest_seq);

        let cp = um.checkpoint();
        um.record(&o, "No-op at cap", None);
        um.rollback_if_unchanged(cp, &o);
        assert_eq!(um.undo_stack.len(), MAX_UNDO_DEPTH);
        assert_eq!(um.undo_stack[0].seq, oldest_seq);
        assert_eq!(um.undo_stack.last().unwrap().label, "Fill");
    }
}
