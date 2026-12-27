//! Protects a running match from being ended by accident.
use std::time::{Duration, Instant};

/// Something that needs a second click.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What { One(u32), /** Number in `APPS`. */ Close(usize), Restart(usize), /** Another app, as `ui::key` of its file. Loses what was not saved. */ Force(u64), History }
/// Where a command came from, so the question goes back to the same place.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Source { Window, Shortcut, Menu }

/// A double-click must not count as question and answer in one.
const READ: Duration = Duration::from_millis(500);
const EXPIRES: Duration = Duration::from_secs(4);

#[derive(Default)]
pub struct Confirm(Option<(What, Instant)>);
impl Confirm {
    pub fn showing(&self) -> Option<What> { self.0.map(|c| c.0) }
    pub fn arm(&mut self, what: What, now: Instant) { self.0 = Some((what, now)); }
    pub fn clear(&mut self) { self.0 = None; }
    pub fn expire(&mut self, now: Instant) { if self.0.is_some_and(|(_, t)| now - t > EXPIRES) { self.0 = None; } }
    /// True when the action may go ahead.
    pub fn click(&mut self, what: What, risky: bool, now: Instant) -> bool {
        self.expire(now);
        if risky {
            match self.0 {
                Some((w, t)) if w == what => if now - t < READ { return false; },
                _ => { self.arm(what, now); return false; }
            }
        }
        self.0 = None;
        true
    }
}

#[derive(PartialEq, Debug)]
pub enum Step { /** With the moment everything was gone, if it is. */ Wait(Option<Instant>), Launch, GiveUp }
/// An app starts again once nothing has been running for a second.
pub fn restart_step(now: Instant, until: Instant, gone_since: Option<Instant>, gone: bool) -> Step {
    let since = gone.then(|| gone_since.unwrap_or(now));
    match since {
        Some(s) if now - s >= Duration::from_secs(1) => Step::Launch,
        // Everything is gone, so finish the last second even past the deadline.
        None if now > until => Step::GiveUp,
        _ => Step::Wait(since),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirm() {
        let t = Instant::now(); let at = |ms| t + Duration::from_millis(ms);
        let mut c = Confirm::default();
        assert!(c.click(What::Close(0), false, at(0))); // no match, no question
        assert!(!c.click(What::Close(0), true, at(0))); assert_eq!(c.showing(), Some(What::Close(0)));
        assert!(!c.click(What::Close(0), true, at(200))); assert_eq!(c.showing(), Some(What::Close(0))); // double-click
        assert!(c.click(What::Close(0), true, at(600))); assert_eq!(c.showing(), None);
        assert!(!c.click(What::Close(0), true, at(1000)));
        assert!(!c.click(What::One(7), true, at(2000))); assert_eq!(c.showing(), Some(What::One(7))); // another button asks again
        assert!(!c.click(What::One(7), true, at(6500))); // too late, so it is a new question
        c.expire(at(9000)); assert!(c.showing().is_some());
        c.expire(at(11_000)); assert!(c.showing().is_none());
    }
    #[test]
    fn restart() {
        let t = Instant::now(); let at = |ms| t + Duration::from_millis(ms); let until = at(10_000);
        assert_eq!(restart_step(at(100), until, None, false), Step::Wait(None));
        assert_eq!(restart_step(at(200), until, None, true), Step::Wait(Some(at(200))));
        assert_eq!(restart_step(at(700), until, Some(at(200)), false), Step::Wait(None)); // something came back
        assert_eq!(restart_step(at(1200), until, Some(at(200)), true), Step::Launch);
        assert_eq!(restart_step(at(10_100), until, Some(at(9500)), true), Step::Wait(Some(at(9500)))); // closed just in time
        assert_eq!(restart_step(at(10_600), until, Some(at(9500)), true), Step::Launch);
        assert_eq!(restart_step(at(10_100), until, None, false), Step::GiveUp);
    }
}
