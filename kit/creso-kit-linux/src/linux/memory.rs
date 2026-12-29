//! Memory the C library keeps for a program after the program freed it.

/// Whether [`release_unused`] does anything on this system.
pub const CAN_RELEASE: bool = cfg!(all(target_os = "linux", target_env = "gnu"));

/// Gives freed memory back to the system.
///
/// glibc keeps an area of memory (an arena) for about every thread that allocates at the same
/// time, and returns only what is free at an area's end. After work on many threads most of it
/// stays with the process, although nothing uses it. This returns every free page of every area.
///
/// It takes about a millisecond for an ordinary heap and longer after a lot was freed. An
/// allocation on another thread may wait while its area is searched, so call it on a background
/// thread and when the work is over: the next allocations have to ask for the pages again.
pub fn release_unused() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `malloc_trim` takes no pointer and locks what it changes, so it may run on any
    // thread at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod tests {
    use super::release_unused;

    /// Private memory of this process in KiB.
    fn anonymous_kib() -> usize {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find(|line| line.starts_with("RssAnon:"));
        line.and_then(|line| line.split_whitespace().nth(1)?.parse().ok())
            .unwrap()
    }

    #[test]
    fn freed_memory_below_a_block_in_use_goes_back() {
        const BLOCK: usize = 4 * 1024;
        let mut blocks: Vec<Vec<u8>> = (0..8 * 1024).map(|_| vec![1; BLOCK]).collect();
        // The last one stays, so the area cannot simply shrink.
        let last = blocks.pop();
        drop(blocks);
        let before = anonymous_kib();
        release_unused();
        let after = anonymous_kib();
        assert!(
            before.saturating_sub(after) > 24 * 1024,
            "{before} KiB before, {after} KiB after"
        );
        assert_eq!(last.map(|block| block.len()), Some(BLOCK));
    }
}
