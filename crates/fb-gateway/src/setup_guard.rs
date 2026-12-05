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

impl SetupGuard {
    pub(crate) fn check(&self, now: Instant) -> Result<(), Duration> {
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        match window.locked_until {
            Some(until) if now < until => Err(until - now),
            Some(_) => {
                *window = Window::default();
                Ok(())
            }
            None => Ok(()),
        }
    }

    pub(crate) fn record_failure(&self, now: Instant) {
        let mut window = self.window.lock().unwrap_or_else(PoisonError::into_inner);
        window.failures += 1;
        if window.failures >= MAX_FAILURES {
            window.failures = 0;
            window.locked_until = Some(now + LOCKOUT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail_n(guard: &SetupGuard, now: Instant, n: u32) {
        for _ in 0..n {
            guard.record_failure(now);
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
}
