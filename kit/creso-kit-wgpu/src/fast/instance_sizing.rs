//! How large the buffer with a frame's instance data is.
//!
//! It starts small, holds what the largest recent frame needed, and is cut back once every
//! frame for a while needed far less, for example after a large file's minimap or a long list
//! is gone. It never shrinks right after it grew, so frames that alternate between two sizes
//! do not make a buffer each.

/// What a renderer starts with. The first frame grows it to what the window's content needs.
pub(crate) const INITIAL_CAPACITY: u64 = 64 << 10;

/// Frames in a row that must leave three quarters of the buffer unused before it shrinks.
const QUIET_FRAMES: u32 = 120;

#[derive(Default)]
pub(crate) struct InstanceSizing {
    quiet_frames: u32,
    /// The most a frame needed since the buffer was last large enough for its frames.
    largest: u64,
}

impl InstanceSizing {
    /// Notes a frame that needs `needed` bytes of a buffer of `capacity`, and returns the
    /// capacity to make a smaller buffer with, if it is time for one.
    pub(crate) fn shrink_to(&mut self, needed: u64, capacity: u64) -> Option<u64> {
        if capacity <= INITIAL_CAPACITY || needed > capacity / 4 {
            *self = Self::default();
            return None;
        }
        self.quiet_frames += 1;
        self.largest = self.largest.max(needed);
        if self.quiet_frames < QUIET_FRAMES {
            return None;
        }
        // Room to grow by, so that the next larger frame does not need a new buffer again.
        let smaller = (self.largest * 2).next_power_of_two().max(INITIAL_CAPACITY);
        *self = Self::default();
        Some(smaller)
    }
}

#[cfg(test)]
mod tests {
    use super::{INITIAL_CAPACITY, InstanceSizing, QUIET_FRAMES};

    const LARGE: u64 = 64 * INITIAL_CAPACITY;

    fn frames(sizing: &mut InstanceSizing, count: u32, needed: u64) -> Vec<u64> {
        (0..count)
            .filter_map(|_| sizing.shrink_to(needed, LARGE))
            .collect()
    }

    #[test]
    fn a_large_buffer_shrinks_after_a_while_of_small_frames() {
        let mut sizing = InstanceSizing::default();
        assert!(frames(&mut sizing, QUIET_FRAMES - 1, 300_000).is_empty());
        let smaller = sizing.shrink_to(1, LARGE);
        assert_eq!(smaller, Some(600_000u64.next_power_of_two()));
    }

    #[test]
    fn one_large_frame_starts_the_wait_again() {
        let mut sizing = InstanceSizing::default();
        assert!(frames(&mut sizing, QUIET_FRAMES - 1, 1).is_empty());
        assert_eq!(sizing.shrink_to(LARGE / 2, LARGE), None);
        assert!(frames(&mut sizing, QUIET_FRAMES - 1, 1).is_empty());
        assert_eq!(sizing.shrink_to(1, LARGE), Some(INITIAL_CAPACITY));
    }

    #[test]
    fn the_first_buffer_never_shrinks() {
        let mut sizing = InstanceSizing::default();
        assert!((0..QUIET_FRAMES * 2).all(|_| sizing.shrink_to(0, INITIAL_CAPACITY).is_none()));
    }
}
