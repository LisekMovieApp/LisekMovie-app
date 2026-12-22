//! Faza 49 (SEC-020): Argon2 a few at a time.
//!
//! One hash takes 19 MiB and a full core. Without a limit, a burst of
//! sign-ins took one blocking thread and 19 MiB each (200 at once: 3.9 GB).
//! Every place that hashes or checks a password goes through [`run`]: at
//! most `workers` at a time, a short queue behind them, and "busy" (429)
//! when the queue is full.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use tokio::sync::Semaphore;

/// How long a refused caller should wait.
pub const BUSY_RETRY: Duration = Duration::from_secs(5);
/// Longest wait in the queue.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Debug, PartialEq, Eq)]
pub struct Busy;

pub struct Gate {
    workers: Arc<Semaphore>,
    waiting: AtomicUsize,
    queue: usize,
}

/// Leaves the queue however the waiting ends (also when the client goes).
struct Waiting<'a>(&'a AtomicUsize);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Gate {
    pub fn new(workers: usize, queue: usize) -> Self {
        Self { workers: Arc::new(Semaphore::new(workers)), waiting: AtomicUsize::new(0), queue }
    }

    pub async fn run<T: Send + 'static>(&self, job: impl FnOnce() -> T + Send + 'static) -> Result<T, Busy> {
        let permit = match self.workers.clone().try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                if self.waiting.fetch_add(1, Ordering::AcqRel) >= self.queue {
                    self.waiting.fetch_sub(1, Ordering::AcqRel);
                    return Err(Busy);
                }
                let _place = Waiting(&self.waiting);
                tokio::time::timeout(PATIENCE, self.workers.clone().acquire_owned()).await.map_err(|_| Busy)?.map_err(|_| Busy)?
            }
        };
        // The permit goes with the thread: a client that hangs up does not
        // free the place while the hash is still being computed.
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            job()
        })
        .await
        .map_err(|_| Busy)
    }
}

fn number(name: &str, default: usize, max: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).filter(|n| (1..=max).contains(n)).unwrap_or(default)
}

static GATE: LazyLock<Gate> = LazyLock::new(|| {
    let cores = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    let workers = number("LISEK_PASSWORD_WORKERS", (cores / 2).clamp(2, 4), 64);
    let queue = number("LISEK_PASSWORD_QUEUE", 32, 10_000);
    tracing::debug!(workers, queue, "password checks at a time");
    Gate::new(workers, queue)
});

/// Runs `job` (hashing or checking a password) on a blocking thread.
pub async fn run<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Result<T, Busy> {
    GATE.run(job).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_so_many_run_and_the_rest_are_told_to_wait() {
        let gate = Arc::new(Gate::new(2, 3));
        let running = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let tasks: Vec<_> = (0..20)
            .map(|_| {
                let (gate, running, most) = (gate.clone(), running.clone(), most.clone());
                tokio::spawn(async move {
                    gate.run(move || {
                        most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(150));
                        running.fetch_sub(1, Ordering::SeqCst);
                    })
                    .await
                })
            })
            .collect();
        let mut done = 0;
        for task in tasks {
            done += usize::from(task.await.unwrap().is_ok());
        }
        assert_eq!(done, 5, "two at once and three in the queue");
        assert_eq!(most.load(Ordering::SeqCst), 2);
        assert_eq!(gate.waiting.load(Ordering::SeqCst), 0);
        assert_eq!(gate.run(|| 7).await, Ok(7), "free again");
    }
}
