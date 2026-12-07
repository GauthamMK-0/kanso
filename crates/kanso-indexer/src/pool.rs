//! Persistent zero-idle-CPU worker pool for sub-millisecond parallel SoA queries.
//!
//! Parks worker threads on a `Condvar` (~0% idle CPU) so per-query parallel dispatch
//! incurs < 25 µs overhead without spawning OS threads on every keystroke.

use std::cell::UnsafeCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

struct SyncSlot<T>(UnsafeCell<Option<T>>);
// SAFETY: Each worker writes exclusively to its own distinct `worker_idx` slot before
// decrementing `remaining` with `Release` ordering; the caller reads slots only after
// observing `remaining == 0` with `Acquire` ordering.
unsafe impl<T: Send> Sync for SyncSlot<T> {}

struct JobDispatch {
    generation: u64,
    total: usize,
    chunk_count: usize,
    ctx_ptr: *const (),
    out_ptr: *const (),
    run_fn: unsafe fn(*const (), usize, usize, usize, *const ()),
}

// SAFETY: `JobDispatch` pointers remain valid strictly until `remaining` reaches 0 inside `execute_chunks`.
unsafe impl Send for JobDispatch {}
// SAFETY: `ctx_ptr` points to a `Sync` closure and each worker writes only to its disjoint output slot.
unsafe impl Sync for JobDispatch {}

struct SharedState {
    shutdown: bool,
    generation: u64,
    job: Option<JobDispatch>,
    remaining: Arc<AtomicUsize>,
}

struct PoolSync {
    state: Mutex<SharedState>,
    wake_cvar: Condvar,
    done_lock: Mutex<()>,
    done_cvar: Condvar,
}

/// Reusable thread pool tuned for scanning contiguous SoA slabs across all logical cores.
pub struct SearchPool {
    worker_count: usize,
    exec_lock: Mutex<()>,
    sync: Arc<PoolSync>,
    handles: Vec<JoinHandle<()>>,
}

impl Default for SearchPool {
    fn default() -> Self {
        Self::new(kanso_win32::logical_cpu_count().clamp(1, 16))
    }
}

impl SearchPool {
    /// Creates a persistent pool of `worker_count` parked threads.
    #[must_use]
    pub fn new(worker_count: usize) -> Self {
        let count = worker_count.clamp(1, 32);
        let sync = Arc::new(PoolSync {
            state: Mutex::new(SharedState {
                shutdown: false,
                generation: 0,
                job: None,
                remaining: Arc::new(AtomicUsize::new(0)),
            }),
            wake_cvar: Condvar::new(),
            done_lock: Mutex::new(()),
            done_cvar: Condvar::new(),
        });

        let mut handles = Vec::with_capacity(count);
        for worker_idx in 0..count {
            let sync = Arc::clone(&sync);
            handles.push(thread::spawn(move || {
                let mut seen_gen = 0u64;
                loop {
                    let (job_info, remaining) = {
                        let mut guard = sync.state.lock().unwrap();
                        loop {
                            if guard.shutdown {
                                return;
                            }
                            if guard.generation != seen_gen {
                                if let Some(ref job) = guard.job {
                                    seen_gen = job.generation;
                                    let chunk_count = job.chunk_count;
                                    let total = job.total;
                                    let ctx_ptr = job.ctx_ptr;
                                    let out_ptr = job.out_ptr;
                                    let run_fn = job.run_fn;
                                    let rem = Arc::clone(&guard.remaining);
                                    break (
                                        (worker_idx, chunk_count, total, ctx_ptr, out_ptr, run_fn),
                                        rem,
                                    );
                                }
                            }
                            guard = sync.wake_cvar.wait(guard).unwrap();
                        }
                    };

                    let (idx, chunk_count, total, ctx_ptr, out_ptr, run_fn) = job_info;
                    if idx < chunk_count {
                        let chunk = (total + chunk_count - 1) / chunk_count;
                        let start = idx * chunk;
                        let end = (start + chunk).min(total);
                        if start < end {
                            let _ = catch_unwind(AssertUnwindSafe(|| {
                                // SAFETY: `execute_chunks` guarantees `ctx_ptr` and `out_ptr` outlive
                                // until `remaining` reaches 0, and `idx` is unique to this worker.
                                unsafe { run_fn(ctx_ptr, idx, start, end, out_ptr) };
                            }));
                        }
                    }

                    if remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
                        let _d = sync.done_lock.lock().unwrap();
                        sync.done_cvar.notify_all();
                    }
                }
            }));
        }

        Self {
            worker_count: count,
            exec_lock: Mutex::new(()),
            sync,
            handles,
        }
    }

    #[inline]
    #[must_use]
    pub const fn worker_count(&self) -> usize {
        self.worker_count
    }

    /// Splits `0..total` across worker threads (or runs inline below `min_parallel`).
    pub fn execute_chunks<T, F>(&self, total: usize, min_parallel: usize, f: F) -> Vec<T>
    where
        T: Send,
        F: Fn(usize, usize) -> T + Sync,
    {
        if total == 0 {
            return Vec::new();
        }
        if total < min_parallel || self.worker_count <= 1 {
            return vec![f(0, total)];
        }

        let _exec_guard = self.exec_lock.lock().unwrap();
        let chunk_count = self.worker_count.min((total + 4095) / 4096).max(1);
        let slots: Vec<SyncSlot<T>> = (0..chunk_count)
            .map(|_| SyncSlot(UnsafeCell::new(None)))
            .collect();

        unsafe fn trampoline<T: Send, F: Fn(usize, usize) -> T + Sync>(
            ctx_ptr: *const (),
            worker_idx: usize,
            start: usize,
            end: usize,
            out_ptr: *const (),
        ) {
            // SAFETY: `ctx_ptr` points to `&F` and `out_ptr` points to `&[SyncSlot<T>]`.
            unsafe {
                let func = &*ctx_ptr.cast::<F>();
                let slots_ptr = out_ptr.cast::<SyncSlot<T>>();
                let slot = &*slots_ptr.add(worker_idx);
                let val = func(start, end);
                *slot.0.get() = Some(val);
            }
        }

        let remaining = Arc::new(AtomicUsize::new(self.worker_count));
        {
            let mut guard = self.sync.state.lock().unwrap();
            guard.generation = guard.generation.wrapping_add(1);
            let generation = guard.generation;
            guard.remaining = Arc::clone(&remaining);
            guard.job = Some(JobDispatch {
                generation,
                total,
                chunk_count,
                ctx_ptr: (&raw const f).cast(),
                out_ptr: slots.as_ptr().cast(),
                run_fn: trampoline::<T, F>,
            });
            self.sync.wake_cvar.notify_all();
        }

        {
            let mut dguard = self.sync.done_lock.lock().unwrap();
            while remaining.load(Ordering::Acquire) > 0 {
                dguard = self.sync.done_cvar.wait(dguard).unwrap();
            }
        }

        {
            let mut guard = self.sync.state.lock().unwrap();
            guard.job = None;
        }

        let mut results = Vec::with_capacity(chunk_count);
        for slot in slots {
            // SAFETY: All workers have completed (`remaining == 0`), giving exclusive access.
            if let Some(val) = unsafe { (*slot.0.get()).take() } {
                results.push(val);
            }
        }
        results
    }
}

impl Drop for SearchPool {
    fn drop(&mut self) {
        {
            let mut guard = self.sync.state.lock().unwrap();
            guard.shutdown = true;
            self.sync.wake_cvar.notify_all();
        }
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_executes_parallel_chunks_deterministically() {
        let pool = SearchPool::new(4);
        let data: Vec<u64> = (1..=50_000).collect();
        let partials = pool.execute_chunks(data.len(), 1_000, |start, end| {
            data[start..end].iter().sum::<u64>()
        });
        let total: u64 = partials.into_iter().sum();
        assert_eq!(total, 50_000u64 * 50_001 / 2);
    }
}
