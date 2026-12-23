//! CresoEdit patch: builds independent GPU objects on threads of their own.
//!
//! The driver compiles a render pipeline while `create_render_pipeline` runs. With a cold
//! shader cache (the first start, or after a driver update) that takes 5–50 ms per pipeline,
//! and a renderer creates nine of them before the window's first frame (cresohq/cresoedit#627).
//! Device methods are thread-safe on native backends, so the pipelines can compile at once.

/// Calls `f` for every item, each on a scoped thread of its own, and returns the results in
/// the order of `items`. Runs an item on the calling thread when no thread can be started.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let Some((first, rest)) = items.split_first() else {
        return Vec::new();
    };
    let f = &f;
    std::thread::scope(|scope| {
        let spawned: Vec<_> = rest
            .iter()
            .map(|item| {
                std::thread::Builder::new()
                    .name("gpui-pipelines".into())
                    // Shader compilers recurse; give them a main thread's stack.
                    .stack_size(8 << 20)
                    .spawn_scoped(scope, move || f(item))
                    .map_err(|_| item)
            })
            .collect();
        let mut results = Vec::with_capacity(items.len());
        results.push(f(first));
        for handle in spawned {
            results.push(match handle {
                Ok(handle) => handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                Err(item) => f(item),
            });
        }
        results
    })
}

/// The web has no threads to spare (and wgpu's objects are not `Send` there): one by one.
#[cfg(target_family = "wasm")]
pub(crate) fn map<T, R>(items: &[T], f: impl Fn(&T) -> R) -> Vec<R> {
    items.iter().map(f).collect()
}

#[cfg(test)]
mod tests {
    use super::map;

    #[test]
    fn results_keep_the_order_of_the_items() {
        let items: Vec<u32> = (0..16).collect();
        let doubled = map(&items, |item| item * 2);
        assert_eq!(doubled, (0..16).map(|item| item * 2).collect::<Vec<_>>());
    }

    #[test]
    fn no_items_give_no_results() {
        let items: [u32; 0] = [];
        assert!(map(&items, |item| *item).is_empty());
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn items_run_on_threads_of_their_own() {
        let caller = std::thread::current().id();
        let threads = map(&[(); 4], |()| std::thread::current().id());
        assert_eq!(threads.first(), Some(&caller));
        assert!(threads.iter().skip(1).all(|thread| *thread != caller));
    }
}
