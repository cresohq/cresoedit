//! Coalescing of editor change events into one document update.

// History replay can queue a Change for every replacement. The deferred update
// sees the final text after the callbacks for that batch have been delivered.
#[derive(Default)]
pub(in crate::workspace) struct PendingEditorChange(bool);

impl PendingEditorChange {
    pub(super) const fn schedule(&mut self) -> bool {
        !std::mem::replace(&mut self.0, true)
    }

    pub(super) const fn complete(&mut self) {
        self.0 = false;
    }

    pub(in crate::workspace) const fn is_pending(&self) -> bool {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::PendingEditorChange;

    #[test]
    fn schedules_one_document_update_for_a_batch_of_change_events() {
        let mut pending = PendingEditorChange::default();
        let updates = (0..500).filter(|_| pending.schedule()).count();
        assert_eq!(updates, 1);

        pending.complete();
        assert!(pending.schedule());
        assert!(!pending.schedule());
    }
}
