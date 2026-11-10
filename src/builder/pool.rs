use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;

use super::candidate::{Candidate, NO_INDEX};

pub(super) type Task = Box<dyn Fn() -> Candidate + Send + Sync>;

struct Job {
    tasks: Vec<Task>,
    next: AtomicUsize,
    results: Mutex<Vec<Candidate>>,
}

impl Job {
    fn run(&self) {
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= self.tasks.len() {
                break;
            }
            let cand = (self.tasks[i])();
            if cand.index != NO_INDEX {
                if let Ok(mut r) = self.results.lock() {
                    r.push(cand);
                }
            }
        }
    }
}

struct State {
    epoch: u64,
    job: Option<Arc<Job>>,
    finished: usize,
    expected: usize,
    stop: bool,
}

struct Shared {
    lock: Mutex<State>,
    cv: Condvar,
}

pub(super) struct Pool {
    shared: Arc<Shared>,
    submit: Mutex<()>,
    workers: usize,
    handles: Vec<JoinHandle<()>>,
}

impl Pool {
    fn new(workers: usize) -> Self {
        let shared = Arc::new(Shared {
            lock: Mutex::new(State {
                epoch: 0,
                job: None,
                finished: 0,
                expected: 0,
                stop: false,
            }),
            cv: Condvar::new(),
        });
        let mut handles = Vec::new();
        for _ in 1..workers {
            let s = Arc::clone(&shared);
            if let Ok(h) = std::thread::Builder::new()
                .name("wordle-pool".into())
                .spawn(move || worker(&s))
            {
                handles.push(h);
            }
        }
        Self {
            shared,
            submit: Mutex::new(()),
            workers: handles.len() + 1,
            handles,
        }
    }

    pub(super) fn run(&self, tasks: Vec<Task>) -> Vec<Candidate> {
        if tasks.len() <= 1 {
            let mut out = Vec::new();
            for t in tasks {
                let c = t();
                if c.index != NO_INDEX {
                    out.push(c);
                }
            }
            return out;
        }

        let _slot = self
            .submit
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        let job = Arc::new(Job {
            tasks,
            next: AtomicUsize::new(0),
            results: Mutex::new(Vec::new()),
        });
        {
            let mut st = self.lock();
            st.job = Some(Arc::clone(&job));
            st.epoch += 1;
            st.finished = 0;
            st.expected = self.workers - 1;
            self.shared.cv.notify_all();
        }

        job.run();

        {
            let mut st = self.lock();
            while st.finished < st.expected {
                st = self
                    .shared
                    .cv
                    .wait(st)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            st.job = None;
        }

        job.results
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        {
            let mut st = self.lock();
            st.stop = true;
            self.shared.cv.notify_all();
        }
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool")
            .field("workers", &self.workers)
            .field("handles", &self.handles.len())
            .finish_non_exhaustive()
    }
}

fn worker(shared: &Arc<Shared>) {
    let mut seen = 0u64;
    loop {
        let job = {
            let mut st = shared
                .lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while st.epoch == seen && !st.stop {
                st = shared
                    .cv
                    .wait(st)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            if st.stop {
                return;
            }
            seen = st.epoch;
            st.job.clone()
        };

        if let Some(job) = job {
            job.run();
        }

        let mut st = shared
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        st.finished += 1;
        if st.finished >= st.expected {
            shared.cv.notify_all();
        }
    }
}

pub(super) fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| Pool::new(super::candidate::threads_available()))
}
