use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

pub(crate) const MAX_FAILURES: u32 = 5;
pub(crate) const LOCKOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
struct Window {
    failures: u32,
    locked_until: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct SetupGuard {
    window: Mutex<Window>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Attempt {
    Accepted,
    Wrong,
    Locked(Duration),
}

impl Window {
    fn remaining(&mut self, now: Instant) -> Option<Duration> {
        match self.locked_until {
            Some(until) if now < until => Some(until - now),
            Some(_) => {
                *self = Window::default();
                None
            }
            None => None,
        }
    }
}

impl SetupGuard {
    pub(crate) fn check(&self, now: Instant) -> Result<(), Duration> {
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        window.remaining(now).map_or(Ok(()), Err)
    }

    pub(crate) fn attempt(&self, now: Instant, matches: impl FnOnce() -> bool) -> Attempt {
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(retry_after) = window.remaining(now) {
            return Attempt::Locked(retry_after);
        }
        if matches() {
            return Attempt::Accepted;
        }
        window.failures += 1;
        if window.failures >= MAX_FAILURES {
            window.failures = 0;
            window.locked_until = Some(now + LOCKOUT);
        }
        Attempt::Wrong
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail_n(guard: &SetupGuard, now: Instant, n: u32) {
        for _ in 0..n {
            guard.attempt(now, || false);
        }
    }

    #[test]
    fn stays_open_below_the_failure_limit() {
        let guard = SetupGuard::default();
        let now = Instant::now();
        fail_n(&guard, now, MAX_FAILURES - 1);
        assert_eq!(guard.check(now), Ok(()));
    }

    #[test]
    fn locks_at_the_failure_limit_and_reports_the_remaining_time() {
        let guard = SetupGuard::default();
        let now = Instant::now();
        fail_n(&guard, now, MAX_FAILURES);
        assert_eq!(guard.check(now), Err(LOCKOUT));
        let later = now + Duration::from_secs(60);
        assert_eq!(guard.check(later), Err(LOCKOUT - Duration::from_secs(60)));
    }

    #[test]
    fn reopens_with_a_fresh_budget_once_the_lockout_ends() {
        let guard = SetupGuard::default();
        let now = Instant::now();
        fail_n(&guard, now, MAX_FAILURES);
        let after = now + LOCKOUT;
        assert_eq!(guard.check(after), Ok(()));
        fail_n(&guard, after, MAX_FAILURES - 1);
        assert_eq!(guard.check(after), Ok(()));
    }

    #[test]
    fn a_right_attempt_does_not_use_the_budget() {
        let guard = SetupGuard::default();
        let now = Instant::now();
        fail_n(&guard, now, MAX_FAILURES - 1);
        assert_eq!(guard.attempt(now, || true), Attempt::Accepted);
        assert_eq!(guard.check(now), Ok(()));
        assert_eq!(guard.attempt(now, || false), Attempt::Wrong);
        assert_eq!(guard.check(now), Err(LOCKOUT));
    }

    #[test]
    fn a_locked_guard_refuses_even_the_right_attempt() {
        let guard = SetupGuard::default();
        let now = Instant::now();
        fail_n(&guard, now, MAX_FAILURES);
        assert_eq!(guard.attempt(now, || true), Attempt::Locked(LOCKOUT));
    }

    #[test]
    fn a_burst_of_wrong_attempts_gets_only_the_budget() {
        let guard = std::sync::Arc::new(SetupGuard::default());
        let now = Instant::now();
        let workers: Vec<_> = (0..64)
            .map(|_| {
                let guard = std::sync::Arc::clone(&guard);
                std::thread::spawn(move || guard.attempt(now, || false))
            })
            .collect();
        let wrong = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .filter(|attempt| *attempt == Attempt::Wrong)
            .count();
        assert_eq!(wrong, MAX_FAILURES as usize);
    }
}
