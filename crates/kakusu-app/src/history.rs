//! Bounded undo/redo stack for detection edits (toggles, manual boxes, removals, preset switches).

const MAX_HISTORY: usize = 64;

/// Generic undo/redo history for immutable state snapshots.
#[derive(Debug, Clone)]
pub(crate) struct History<T> {
    undo_stack: Vec<T>,
    redo_stack: Vec<T>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }
}

impl<T: Clone> History<T> {
    /// Records the state *before* a mutation and clears the redo branch.
    pub(crate) fn push(&mut self, previous: T) {
        if self.undo_stack.len() >= MAX_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(previous);
        self.redo_stack.clear();
    }

    /// Pops the previous state and moves `current` onto the redo stack.
    pub(crate) fn undo(&mut self, current: T) -> Option<T> {
        let prev = self.undo_stack.pop()?;
        self.redo_stack.push(current);
        Some(prev)
    }

    /// Re-applies a previously undone state and moves `current` onto the undo stack.
    pub(crate) fn redo(&mut self, current: T) -> Option<T> {
        let next = self.redo_stack.pop()?;
        self.undo_stack.push(current);
        Some(next)
    }

    pub(crate) const fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub(crate) const fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::History;

    #[test]
    fn undo_and_redo_preserve_order_and_clear_redo_on_new_edit() {
        let mut h = History::default();
        let mut state = vec![1];

        h.push(state.clone());
        state.push(2);
        h.push(state.clone());
        state.push(3);

        assert!(h.can_undo());
        assert!(!h.can_redo());

        state = h.undo(state).expect("undo 1");
        assert_eq!(state, vec![1, 2]);
        assert!(h.can_redo());

        state = h.undo(state).expect("undo 2");
        assert_eq!(state, vec![1]);
        assert!(!h.can_undo());

        state = h.redo(state).expect("redo 1");
        assert_eq!(state, vec![1, 2]);

        // Pushing a new edit discards the redo tail.
        h.push(state.clone());
        state.push(99);
        assert!(!h.can_redo());
        assert_eq!(h.undo(state), Some(vec![1, 2]));
    }
}
