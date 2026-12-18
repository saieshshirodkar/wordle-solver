use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;

use super::candidate::{Candidate, NO_INDEX};

pub(super) type Task = Box<dyn Fn() -> Candidate + Send + Sync>;

struct Job {
    tasks: Vec<Task>,
    next: AtomicUsize,
    results: Mutex<Vec<Candidate>>,
    failure: Mutex<Option<Box<dyn Any + Send>>>,
}

impl Job {
    fn run(&self) {
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= self.tasks.len() {
                break;
            }
            let outcome = catch_unwind(AssertUnwindSafe(|| (self.tasks[i])()));
            let cand = match outcome {
                Ok(c) => c,
                Err(payload) => {
                    self.store_failure(payload);
                    break;
                }
            };
            if cand.index != NO_INDEX {
                if let Ok(mut r) = self.results.lock() {
                    r.push(cand);
                }
            }
        }
    }

    fn store_failure(&self, payload: Box<dyn Any + Send>) {
        let mut slot = self
            .failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(payload);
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
            failure: Mutex::new(None),
        });
        {
            let mut st = self.lock();
            st.job = Some(Arc::clone(&job));
            st.epoch += 1;
            st.finished = 0;
            st.expected = self.workers - 1;
            self.shared.cv.notify_all();
        }

        let own = catch_unwind(AssertUnwindSafe(|| job.run()));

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

        if let Err(payload) = own {
            resume_unwind(payload);
        }
        let failure = job
            .failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(payload) = failure {
            resume_unwind(payload);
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
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| job.run())) {
                job.store_failure(payload);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(index: u16) -> Candidate {
        Candidate {
            selection: 0.0,
            max_bucket: 0,
            nonzero: 0,
            index,
            is_answer: false,
        }
    }

    fn task(index: u16) -> Task {
        Box::new(move || cand(index))
    }

    fn assert_boom(outcome: Result<Vec<Candidate>, Box<dyn Any + Send>>) {
        match outcome {
            Ok(_) => panic!("the task panic must reach the caller"),
            Err(payload) => {
                let text = if let Some(s) = payload.downcast_ref::<&str>() {
                    (*s).to_owned()
                } else if let Some(s) = payload.downcast_ref::<String>() {
                    s.clone()
                } else {
                    String::new()
                };
                assert_eq!(text, "task boom");
            }
        }
    }

    fn run_indices(pool: &Pool) -> Vec<u16> {
        let mut indices: Vec<u16> = pool
            .run(vec![task(7), task(8)])
            .iter()
            .map(|c| c.index)
            .collect();
        indices.sort_unstable();
        indices
    }

    #[test]
    fn panic_in_a_task_propagates_instead_of_deadlocking() {
        let pool = Pool::new(2);
        let boom: Task = Box::new(|| panic!("task boom"));
        let tasks = vec![task(1), boom, task(3)];
        assert_boom(catch_unwind(AssertUnwindSafe(|| pool.run(tasks))));
    }

    #[test]
    fn pool_stays_usable_after_a_task_panic() {
        let pool = Pool::new(2);
        let boom: Task = Box::new(|| panic!("task boom"));
        assert_boom(catch_unwind(AssertUnwindSafe(|| {
            pool.run(vec![task(1), boom])
        })));
        assert_eq!(run_indices(&pool), vec![7, 8]);
    }

    #[test]
    fn panic_on_either_executor_still_completes_the_job() {
        use std::sync::mpsc;
        let pool = Pool::new(2);
        let (tx, rx) = mpsc::channel::<()>();
        let rx = Arc::new(Mutex::new(rx));
        let blocker: Task = {
            let rx = Arc::clone(&rx);
            Box::new(move || {
                let _ = rx
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .recv();
                cand(1)
            })
        };
        let boom: Task = Box::new(move || {
            let _ = tx.send(());
            panic!("task boom")
        });
        let tasks = vec![blocker, boom, task(3)];
        assert_boom(catch_unwind(AssertUnwindSafe(|| pool.run(tasks))));
        assert_eq!(run_indices(&pool), vec![7, 8]);
    }

    #[test]
    fn single_worker_pool_propagates_and_recovers() {
        let pool = Pool::new(1);
        let boom: Task = Box::new(|| panic!("task boom"));
        assert_boom(catch_unwind(AssertUnwindSafe(|| {
            pool.run(vec![boom, task(2)])
        })));
        assert_eq!(run_indices(&pool), vec![7, 8]);
    }
}
