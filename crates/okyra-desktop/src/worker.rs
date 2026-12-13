//! One OS thread that owns all AX state, and a handle async code calls it
//! through.
//!
//! AX calls block until the target app answers, and AX handles are not
//! `Send`. So every handle is made and used on this one thread. Tokio
//! sends it jobs over a channel and gets each answer back on a oneshot.
//! A job that runs past the caller's deadline returns
//! [`Error::NotResponding`] to the caller at once; the thread finishes the
//! job and then takes the next one, so one hung app never freezes the daemon.
//!
//! The thread waits on a plain channel. AXObserver needs a CFRunLoop; a job
//! that waits for an app to settle runs this thread's run loop itself for
//! as long as it waits (`macos/observe.rs`), so no event arrives outside a job.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tokio::sync::oneshot;

use crate::Error;

type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

/// Handle to the worker thread. Dropping it stops the thread after the job
/// it is running, if any.
pub struct Worker<S> {
    jobs: Option<mpsc::Sender<Job<S>>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl<S: 'static> Worker<S> {
    /// Starts the thread. `make` runs on it and builds the state the jobs
    /// share, so the state itself never has to be `Send`.
    pub fn start(name: &str, make: impl FnOnce() -> S + Send + 'static) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job<S>>();
        let thread = thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                let mut state = make();
                // Ends when the handle drops its sender.
                for job in inbox {
                    job(&mut state);
                }
            })
            .expect("the OS starts a thread");
        Self {
            jobs: Some(jobs),
            thread: Some(thread),
        }
    }

    /// Runs `job` on the worker thread and waits up to `deadline` for its
    /// answer.
    pub async fn call<R: Send + 'static>(
        &self,
        deadline: Duration,
        job: impl FnOnce(&mut S) -> Result<R, Error> + Send + 'static,
    ) -> Result<R, Error> {
        let (reply, answer) = oneshot::channel();
        let job: Job<S> = Box::new(move |state| {
            // A panic stays inside this job: the caller gets WorkerCrashed
            // and the thread keeps serving. The job may leave the state half
            // changed (say, a ref table missing an entry); a stale ref then
            // fails later as a typed error, which is why AssertUnwindSafe is
            // acceptable here.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(state)))
                .unwrap_or(Err(Error::WorkerCrashed));
            // The caller may have stopped waiting; then nobody needs it.
            let _ = reply.send(result);
        });
        let sender = self.jobs.as_ref().ok_or(Error::WorkerCrashed)?;
        sender.send(job).map_err(|_| Error::WorkerCrashed)?;
        match tokio::time::timeout(deadline, answer).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(Error::WorkerCrashed),
            Err(_) => Err(Error::NotResponding),
        }
    }
}

impl<S> Drop for Worker<S> {
    fn drop(&mut self) {
        // Closing the channel ends the thread's loop after its current job.
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use std::time::Instant;

    const LONG: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn every_job_runs_on_the_same_thread() {
        let worker = Worker::start("test", || ());
        let first = worker.call(LONG, |_| Ok(thread::current().id())).await;
        let second = worker.call(LONG, |_| Ok(thread::current().id())).await;
        assert_eq!(first, second);
        assert_ne!(first.unwrap(), thread::current().id());
    }

    #[tokio::test]
    async fn state_that_is_not_send_lives_on_the_thread() {
        // Rc is not Send; it compiles only because it never leaves the thread.
        let worker = Worker::start("test", || Rc::new(std::cell::Cell::new(0)));
        for _ in 0..3 {
            worker
                .call(LONG, |count| {
                    count.set(count.get() + 1);
                    Ok(())
                })
                .await
                .unwrap();
        }
        assert_eq!(worker.call(LONG, |count| Ok(count.get())).await, Ok(3));
    }

    #[tokio::test]
    async fn a_job_error_reaches_the_caller() {
        let worker = Worker::start("test", || ());
        let answer: Result<(), Error> = worker.call(LONG, |_| Err(Error::ElementGone)).await;
        assert_eq!(answer, Err(Error::ElementGone));
    }

    /// The fake hung app: a job that blocks far past the deadline.
    #[tokio::test]
    async fn a_hung_app_fails_fast_and_the_worker_recovers() {
        let worker = Worker::start("test", || ());
        let start = Instant::now();
        let hung = worker
            .call(Duration::from_millis(100), |_| {
                thread::sleep(Duration::from_millis(400));
                Ok(())
            })
            .await;
        assert_eq!(hung, Err(Error::NotResponding));
        assert!(
            start.elapsed() < Duration::from_millis(300),
            "{:?}",
            start.elapsed()
        );

        // The next call waits for the hung job to end, then runs.
        assert_eq!(worker.call(LONG, |_| Ok(7)).await, Ok(7));
    }

    #[tokio::test]
    async fn a_panicking_job_does_not_kill_the_worker() {
        let worker = Worker::start("test", || ());
        let crashed: Result<(), Error> = worker.call(LONG, |_| panic!("bug in a job")).await;
        assert_eq!(crashed, Err(Error::WorkerCrashed));
        assert_eq!(worker.call(LONG, |_| Ok(1)).await, Ok(1));
    }

    #[test]
    fn dropping_the_handle_stops_the_thread() {
        let (tx, rx) = mpsc::channel();
        struct Flag(mpsc::Sender<()>);
        impl Drop for Flag {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let worker = Worker::start("test", move || Flag(tx));
        drop(worker);
        // The state is dropped on the thread as it ends, before drop returns.
        assert_eq!(rx.try_recv(), Ok(()));
    }
}
