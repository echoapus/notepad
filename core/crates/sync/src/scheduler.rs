use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    pub debounce: Duration,
    pub periodic: Duration,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            debounce: Duration::from_secs(5),
            periodic: Duration::from_secs(5 * 60),
        }
    }
}

struct Deadlines {
    schedule: Schedule,
    periodic: Instant,
    edit: Option<Instant>,
    manual: bool,
    stopped: bool,
}

impl Deadlines {
    fn new(schedule: Schedule, now: Instant) -> Self {
        Self {
            schedule,
            periodic: now + schedule.periodic,
            edit: None,
            manual: false,
            stopped: false,
        }
    }

    fn edited(&mut self, now: Instant) {
        self.edit = Some(now + self.schedule.debounce);
    }

    fn delay(&self, now: Instant) -> Duration {
        if self.manual {
            Duration::ZERO
        } else {
            self.edit
                .map_or(self.periodic, |edit| edit.min(self.periodic))
                .saturating_duration_since(now)
        }
    }

    fn start_run(&mut self, now: Instant) {
        if self.manual || self.edit.is_some_and(|edit| edit <= now) {
            self.edit = None;
        }
        self.manual = false;
        self.advance_periodic(now);
    }

    fn advance_periodic(&mut self, now: Instant) {
        if self.periodic <= now {
            self.periodic = now + self.schedule.periodic;
        }
    }
}

/// Runs synchronization callbacks serially on a worker. Changes notified during a
/// callback are coalesced into a later invocation.
pub struct Scheduler {
    state: Arc<(Mutex<Deadlines>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl Scheduler {
    pub fn start(schedule: Schedule, mut run: impl FnMut() + Send + 'static) -> Self {
        assert!(
            !schedule.periodic.is_zero(),
            "periodic interval must be positive"
        );
        let state = Arc::new((
            Mutex::new(Deadlines::new(schedule, Instant::now())),
            Condvar::new(),
        ));
        let worker_state = Arc::clone(&state);
        let worker = thread::spawn(move || {
            let (lock, wake) = &*worker_state;
            let mut state = lock.lock().expect("scheduler lock");
            while !state.stopped {
                let now = Instant::now();
                let delay = state.delay(now);
                if !delay.is_zero() {
                    (state, _) = wake.wait_timeout(state, delay).expect("scheduler lock");
                    continue;
                }
                state.start_run(now);
                drop(state);
                run();
                state = lock.lock().expect("scheduler lock");
                state.advance_periodic(Instant::now());
            }
        });
        Self {
            state,
            worker: Some(worker),
        }
    }

    pub fn edited(&self) {
        let (lock, wake) = &*self.state;
        lock.lock().expect("scheduler lock").edited(Instant::now());
        wake.notify_one();
    }

    pub fn trigger(&self) {
        let (lock, wake) = &*self.state;
        lock.lock().expect("scheduler lock").manual = true;
        wake.notify_one();
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        let (lock, wake) = &*self.state;
        lock.lock().expect("scheduler lock").stopped = true;
        wake.notify_one();
        if let Some(worker) = self
            .worker
            .take()
            .filter(|worker| worker.thread().id() != thread::current().id())
        {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn deadlines_debounce_edits_and_run_periodically_during_typing() {
        let now = Instant::now();
        let seconds = Duration::from_secs;
        let mut state = Deadlines::new(
            Schedule {
                debounce: seconds(5),
                periodic: seconds(10),
            },
            now,
        );
        state.edited(now);
        state.edited(now + seconds(3));
        assert_eq!(state.delay(now + seconds(5)), seconds(3));
        assert_eq!(state.delay(now + seconds(8)), Duration::ZERO);
        state.start_run(now + seconds(8));

        state.edited(now + seconds(9));
        assert_eq!(state.delay(now + seconds(9)), seconds(1));
        state.start_run(now + seconds(10));
        assert_eq!(state.delay(now + seconds(10)), seconds(4));

        state.manual = true;
        assert_eq!(state.delay(now + seconds(11)), Duration::ZERO);
        state.start_run(now + seconds(11));
        assert_eq!(state.delay(now + seconds(11)), seconds(9));
    }

    #[test]
    fn trigger_and_edit_during_callback_schedule_another_run() {
        let (started, starts) = mpsc::channel();
        let (finish, finishes) = mpsc::channel();
        let scheduler = Scheduler::start(
            Schedule {
                debounce: Duration::ZERO,
                periodic: Duration::from_secs(300),
            },
            move || {
                started.send(()).unwrap();
                let _ = finishes.recv_timeout(Duration::from_secs(3));
            },
        );
        scheduler.trigger();
        assert_eq!(starts.recv_timeout(Duration::from_secs(3)), Ok(()));
        scheduler.edited();
        finish.send(()).unwrap();
        assert_eq!(starts.recv_timeout(Duration::from_secs(3)), Ok(()));
        finish.send(()).unwrap();
    }
}
