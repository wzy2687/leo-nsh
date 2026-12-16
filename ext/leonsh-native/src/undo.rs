//! Unified Undo/Redo manager covering both outline structure mutations and node text edits.

use crate::model::{Outline, OutlineSnapshot};
use std::time::{Duration, Instant};

const MAX_UNDO_DEPTH: usize = 200;
const COALESCE_WINDOW: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone)]
struct UndoEntry {
    label: String,
    snapshot: OutlineSnapshot,
    coalesce_key: Option<String>,
    timestamp: Instant,
}

#[derive(Debug, Default)]
pub struct UndoManager {
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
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

        self.undo_stack.push(UndoEntry {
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

    /// How many steps can be undone: to hand to `drop_unchanged` after work that may do nothing.
    pub fn depth(&self) -> usize {
        self.undo_stack.len()
    }

    /// Takes back the steps recorded since there were `depth` of them, if the outline is still
    /// what it was when they were recorded: a command that failed, or that found nothing to do,
    /// leaves no step that undoes nothing.
    pub fn drop_unchanged(&mut self, depth: usize, outline: &Outline) {
        while self.undo_stack.len() > depth {
            let same = self.undo_stack.last().is_some_and(|e| e.snapshot == outline.snapshot());
            if !same {
                break;
            }
            self.undo_stack.pop();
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
}
