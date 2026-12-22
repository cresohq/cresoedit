//! How many threads a walk uses that opens every file it finds.

use std::num::NonZeroUsize;
use std::thread::available_parallelism;

/// More threads than this are slower on macOS, see [`walk_threads`].
const MAX_MACOS_THREADS: usize = 6;

/// Threads for a parallel walk that opens every file (`0`: the walker decides, one per core).
///
/// On macOS, threads that open files at the same time wait for each other in the kernel. With
/// one thread per core, reading 30,000 small files took four times as long as with half of them,
/// and twelve times the CPU time.
pub(crate) fn walk_threads() -> usize {
    if cfg!(target_os = "macos") {
        macos_threads(available_parallelism().map_or(1, NonZeroUsize::get))
    } else {
        0
    }
}

fn macos_threads(cores: usize) -> usize {
    (cores / 2).clamp(2, MAX_MACOS_THREADS)
}

#[cfg(test)]
mod tests {
    use super::macos_threads;

    #[test]
    fn macos_walks_use_half_of_the_cores() {
        for (cores, threads) in [(1, 2), (4, 2), (8, 4), (10, 5), (12, 6), (16, 6), (32, 6)] {
            assert_eq!(macos_threads(cores), threads, "{cores} cores");
        }
    }
}
