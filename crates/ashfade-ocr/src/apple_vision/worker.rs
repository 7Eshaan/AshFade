//! Serialized native Apple Vision worker with bounded caller wait and zero queue bloat.
//!
//! Only one native Vision request executes at a time (including cold ANE warm-up).
//! Callers wait on a `Condvar` until the worker is primed and idle; if a caller times out,
//! it exits immediately without leaving stale tickets behind in a channel.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ashfade_core::OcrError;

type Task = Box<dyn FnOnce() + Send>;

struct Gate {
    primed: bool,
    busy: bool,
    alive: bool,
}

pub(super) struct Worker {
    gate: Arc<(Mutex<Gate>, Condvar)>,
    tx: Sender<Task>,
}

fn unavailable() -> OcrError {
    OcrError::Backend("Apple Vision worker unavailable".into())
}

fn timed_out() -> OcrError {
    OcrError::Backend("Apple Vision timed out. Retry or select the offline ocrs engine.".into())
}

fn wait<T>(rx: &Receiver<T>, budget: Duration) -> Result<T, OcrError> {
    rx.recv_timeout(budget).map_err(|error| match error {
        mpsc::RecvTimeoutError::Timeout => timed_out(),
        mpsc::RecvTimeoutError::Disconnected => unavailable(),
    })
}

impl Worker {
    pub(super) fn start(prime: impl FnOnce() + Send + 'static) -> Result<Self, OcrError> {
        let gate = Arc::new((
            Mutex::new(Gate {
                primed: false,
                busy: false,
                alive: true,
            }),
            Condvar::new(),
        ));
        let (tx, rx) = mpsc::channel::<Task>();
        let worker_gate = Arc::clone(&gate);

        std::thread::Builder::new()
            .name("ashfade-vision".into())
            .spawn(move || {
                prime();
                {
                    let (lock, cvar) = &*worker_gate;
                    if let Ok(mut g) = lock.lock() {
                        g.primed = true;
                        cvar.notify_all();
                    }
                }
                while let Ok(task) = rx.recv() {
                    task();
                    let (lock, cvar) = &*worker_gate;
                    if let Ok(mut g) = lock.lock() {
                        g.busy = false;
                        cvar.notify_one();
                    }
                }
                let (lock, cvar) = &*worker_gate;
                if let Ok(mut g) = lock.lock() {
                    g.alive = false;
                    g.busy = false;
                    cvar.notify_all();
                }
            })
            .map_err(|_| unavailable())?;

        Ok(Self { gate, tx })
    }

    pub(super) fn is_primed(&self) -> bool {
        self.gate.0.lock().is_ok_and(|g| g.primed)
    }

    pub(super) fn run<T: Send + 'static>(
        &self,
        budget: Duration,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, OcrError> {
        let start = Instant::now();
        {
            let (lock, cvar) = &*self.gate;
            let mut guard = lock.lock().map_err(|_| unavailable())?;
            loop {
                if !guard.alive {
                    return Err(unavailable());
                }
                let remaining = budget.saturating_sub(start.elapsed());
                if remaining.is_zero() {
                    // Pass on a wake-up if our own deadline expired as the slot opened.
                    if guard.primed && !guard.busy {
                        cvar.notify_one();
                    }
                    return Err(timed_out());
                }
                if guard.primed && !guard.busy {
                    guard.busy = true;
                    break;
                }
                let (next, result) = cvar
                    .wait_timeout(guard, remaining)
                    .map_err(|_| unavailable())?;
                guard = next;
                if result.timed_out() && (!guard.primed || guard.busy) {
                    return Err(timed_out());
                }
            }
        }

        let (reply, result) = mpsc::channel();
        if self
            .tx
            .send(Box::new(move || {
                let _ = reply.send(task());
            }))
            .is_err()
        {
            let (lock, cvar) = &*self.gate;
            if let Ok(mut g) = lock.lock() {
                g.busy = false;
                g.alive = false;
                cvar.notify_all();
            }
            return Err(unavailable());
        }

        wait(&result, budget.saturating_sub(start.elapsed()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_budget_does_not_dispatch_to_an_idle_worker() {
        let worker = Worker::start(|| {}).unwrap();
        let budget = Duration::from_secs(2);
        let (lock, ready) = &*worker.gate;
        let (state, _) = ready
            .wait_timeout_while(lock.lock().unwrap(), budget, |gate| !gate.primed)
            .unwrap();
        assert!(state.primed && !state.busy);
        drop(state);
        let (sent, ran) = mpsc::channel();
        assert!(worker.run(Duration::ZERO, move || sent.send(())).is_err());
        worker.run(budget, || ()).unwrap();
        assert!(ran.try_recv().is_err());
    }

    #[test]
    fn stalled_startup_never_receives_an_expired_frame() {
        let (release, blocked) = mpsc::channel();
        let worker = Worker::start(move || blocked.recv().unwrap()).unwrap();
        let (sent, ran) = mpsc::channel();
        let err = worker
            .run(Duration::ZERO, move || sent.send(()))
            .unwrap_err();
        assert!(err.to_string().contains("timed out"));
        release.send(()).unwrap();
        assert_eq!(worker.run(Duration::from_secs(2), || 42).unwrap(), 42);
        assert!(ran.try_recv().is_err());
    }

    #[test]
    fn late_response_cannot_satisfy_another_request() {
        let worker = Worker::start(|| {}).unwrap();
        let (release, blocked) = mpsc::channel();
        let (started, entered) = mpsc::channel();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                worker.run(Duration::from_millis(100), move || {
                    started.send(()).unwrap();
                    blocked.recv().unwrap();
                    11
                })
            });
            entered.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(first.join().unwrap().is_err());
            // Repeated timeouts must never poison or fill a fixed queue.
            for _ in 0..16 {
                assert!(worker.run(Duration::ZERO, || 22).is_err());
            }
            release.send(()).unwrap();
            assert_eq!(worker.run(Duration::from_secs(2), || 33).unwrap(), 33);
        });
    }
}
