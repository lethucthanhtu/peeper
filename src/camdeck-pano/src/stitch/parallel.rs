//! A small scoped thread pool: ADR-0046 caps the stitcher at four threads so the process stays
//! polite next to the video pipeline.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Most worker threads the stitcher ever uses.
pub const MAX_THREADS: usize = 4;

/// Maps `f` over `items` on up to [`MAX_THREADS`] threads and returns the results in input
/// order. `f` runs once per item; an error in one item does not stop the others, so callers
/// that care should check a budget inside `f`.
pub fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(usize, &T) -> R + Sync) -> Vec<R> {
    map_with(MAX_THREADS, items, f)
}

/// Like [`map`], on at most `threads` threads (and never more than [`MAX_THREADS`]).
pub fn map_with<T: Sync, R: Send>(
    threads: usize,
    items: &[T],
    f: impl Fn(usize, &T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = threads.min(MAX_THREADS).min(items.len()).max(1);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(i) else { break };
                        mine.push((i, f(i, item)));
                    }
                    mine
                })
            })
            .collect();
        // A worker only panics if `f` does; that is a bug, so the panic is passed on.
        workers
            .into_iter()
            .flat_map(|w| {
                w.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests;
