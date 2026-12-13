//! When an app counts as settled: no AX notification for a quiet window,
//! or a hard cap. Pure timing logic, so the rule is tested without an app;
//! `macos/observe.rs` feeds it real AXObserver events.

// Only the macOS observer drives this. Elsewhere it is tested, not used.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::time::{Duration, Instant};

/// Quiet window and cap used after every action that changes the app.
pub(crate) const AFTER_ACTION: Rule = Rule {
    quiet: Duration::from_millis(150),
    max: Duration::from_millis(1_500),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rule {
    /// How long the app must send nothing.
    pub quiet: Duration,
    /// When to stop waiting even if it still changes.
    pub max: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Wait for events up to this long, then ask again.
    Wait(Duration),
    /// Quiet for the whole window.
    Settled(Duration),
    /// Still changing at the cap.
    Busy(Duration),
}

pub(crate) struct Quiet {
    rule: Rule,
    start: Instant,
    last: Instant,
    pub events: u32,
}

impl Quiet {
    pub fn new(rule: Rule, now: Instant) -> Self {
        Self {
            rule,
            start: now,
            last: now,
            events: 0,
        }
    }

    pub fn event(&mut self, now: Instant) {
        self.events += 1;
        self.last = now;
    }

    pub fn step(&self, now: Instant) -> Step {
        let spent = now.duration_since(self.start);
        let calm = now.duration_since(self.last);
        if calm >= self.rule.quiet {
            // Report when the app last changed, not when we noticed.
            return Step::Settled(self.last.duration_since(self.start));
        }
        if spent >= self.rule.max {
            return Step::Busy(spent);
        }
        Step::Wait((self.rule.quiet - calm).min(self.rule.max - spent))
    }
}

/// The text added to an action's answer.
pub(crate) fn report(step: Step) -> String {
    match step {
        Step::Settled(after) => format!("settled after {} ms", after.as_millis()),
        Step::Busy(after) => format!("still changing after {} ms", after.as_millis()),
        Step::Wait(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;
    const RULE: Rule = Rule {
        quiet: Duration::from_millis(150),
        max: Duration::from_millis(1_000),
    };

    #[test]
    fn a_quiet_app_settles_after_one_window() {
        let t0 = Instant::now();
        let q = Quiet::new(RULE, t0);
        assert_eq!(q.step(t0), Step::Wait(MS(150)));
        assert_eq!(q.step(t0 + MS(150)), Step::Settled(MS(0)));
    }

    #[test]
    fn each_event_restarts_the_window_and_sets_the_settle_time() {
        let t0 = Instant::now();
        let mut q = Quiet::new(RULE, t0);
        q.event(t0 + MS(100));
        assert_eq!(q.step(t0 + MS(200)), Step::Wait(MS(50)));
        q.event(t0 + MS(220));
        assert_eq!(q.step(t0 + MS(370)), Step::Settled(MS(220)));
        assert_eq!(q.events, 2);
    }

    #[test]
    fn a_busy_app_stops_at_the_cap() {
        let t0 = Instant::now();
        let mut q = Quiet::new(RULE, t0);
        for i in 1..=10 {
            q.event(t0 + MS(i * 99));
        }
        assert_eq!(q.step(t0 + MS(1_000)), Step::Busy(MS(1_000)));
        // Near the cap the wait shrinks to what is left.
        let q = {
            let mut q = Quiet::new(RULE, t0);
            q.event(t0 + MS(950));
            q
        };
        assert_eq!(q.step(t0 + MS(960)), Step::Wait(MS(40)));
    }

    #[test]
    fn reports_read_plainly() {
        assert_eq!(report(Step::Settled(MS(230))), "settled after 230 ms");
        assert_eq!(report(Step::Busy(MS(1500))), "still changing after 1500 ms");
    }
}
