//! One native request at a time, including the cold start. Only readiness
//! tickets queue behind a slow request. A screenshot stays with its caller
//! until the worker is available, and a late result has no other recipient.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use kakusu_core::OcrError;

type Task = Box<dyn FnOnce() + Send>;

struct Ticket {
    ready: Sender<()>,
    task: Receiver<Task>,
}

pub(super) struct Worker(mpsc::SyncSender<Ticket>);

fn unavailable() -> OcrError {
    OcrError::Backend("Apple Vision worker unavailable".into())
}

fn wait<T>(rx: &Receiver<T>, budget: Duration) -> Result<T, OcrError> {
    rx.recv_timeout(budget).map_err(|error| match error {
        mpsc::RecvTimeoutError::Timeout => OcrError::Backend(
            "Apple Vision timed out. Retry or select the offline ocrs engine.".into(),
        ),
        mpsc::RecvTimeoutError::Disconnected => unavailable(),
    })
}

impl Worker {
    pub(super) fn start(prime: impl FnOnce() + Send + 'static) -> Result<Self, OcrError> {
        // Bound even the small readiness queue if the framework never returns.
        let (queue, tickets) = mpsc::sync_channel::<Ticket>(8);
        std::thread::Builder::new()
            .name("kakusu-vision".into())
            .spawn(move || {
                prime();
                for ticket in tickets {
                    if ticket.ready.send(()).is_ok()
                        && let Ok(task) = ticket.task.recv()
                    {
                        task();
                    }
                }
            })
            .map_err(|_| unavailable())?;
        Ok(Self(queue))
    }

    pub(super) fn run<T: Send + 'static>(
        &self,
        budget: Duration,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, OcrError> {
        let start = Instant::now();
        let (ready, available) = mpsc::channel();
        let (dispatch, rx) = mpsc::channel();
        self.0
            .try_send(Ticket { ready, task: rx })
            .map_err(|_| unavailable())?;
        wait(&available, budget)?;
        if start.elapsed() >= budget {
            return Err(OcrError::Backend(
                "Apple Vision timed out before dispatch".into(),
            ));
        }
        let (reply, result) = mpsc::channel();
        dispatch
            .send(Box::new(move || {
                let _ = reply.send(task());
            }))
            .map_err(|_| unavailable())?;
        wait(&result, budget.saturating_sub(start.elapsed()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert!(worker.run(Duration::ZERO, || 22).is_err());
            release.send(()).unwrap();
            assert_eq!(worker.run(Duration::from_secs(2), || 33).unwrap(), 33);
        });
    }
}
