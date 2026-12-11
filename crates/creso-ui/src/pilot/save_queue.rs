//! Serializes and coalesces per-project settings saves so rapid UI edits never race and the
//! newest settings always land last on disk. Pure, so it is tested without GPUI.

/// Tracks at most one in-flight save and the newest queued value to write after it finishes.
///
/// While a save is already running, additional calls replace `pending` instead of starting
/// concurrent writes; once the active write completes, the queued value runs next.
#[derive(Debug)]
pub(super) struct CoalescedSave<T> {
    in_flight: bool,
    pending: Option<T>,
}

impl<T> Default for CoalescedSave<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> CoalescedSave<T> {
    /// Creates an idle save slot with no active or pending write.
    pub(super) const fn new() -> Self {
        Self {
            in_flight: false,
            pending: None,
        }
    }

    /// Queues `value` to be saved.
    ///
    /// Returns `Some(value)` when idle so the caller starts saving right away, or `None` when a
    /// save is already running (replacing any older queued value).
    pub(super) fn enqueue(&mut self, value: T) -> Option<T> {
        if self.in_flight {
            self.pending = Some(value);
            None
        } else {
            self.in_flight = true;
            Some(value)
        }
    }

    /// Marks the active save finished and returns the newest queued value to save next, if any.
    pub(super) const fn finish(&mut self) -> Option<T> {
        let next = self.pending.take();
        self.in_flight = next.is_some();
        next
    }
}

#[cfg(test)]
mod tests;
