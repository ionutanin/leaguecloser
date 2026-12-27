//! The other apps the user has open: what they use together per program, and which are worth showing.
//! `rules::other` decides what may be here at all. Nothing in this file touches a process.
use crate::rules;
use crate::sys::{EndError, Pc, Program};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A process that `rules::other` allows. `used` is CPU time, in the same 100 ns units as `start`.
#[derive(Clone, Debug)]
pub struct Loose { pub pid: u32, pub start: u64, pub used: u64, pub mem: u64, pub file: Arc<str> }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State { Open, /** Asked to close a moment ago. */ Asked, /** Asked, but still there. It may want to save something. */ Stays, Refused(EndError) }
/// One program, with all its processes.
#[derive(Clone, PartialEq, Debug)]
pub struct Row { pub file: Arc<str>, pub label: Arc<str>, pub count: usize, /** Share of the whole PC. */ pub cpu: Option<f32>, pub mem: u64, /** Without one it runs in the background, and nothing can be asked. */ pub window: bool, pub state: State }

/// A program appears above these and disappears below the lower ones, so it does not come and go all the time.
const SHOW: (u64, f32) = (100 << 20, 1.0);
const HIDE: (u64, f32) = (80 << 20, 0.5);
const MOST: usize = 10;
const PATIENCE: Duration = Duration::from_secs(4);
/// After this, it counts as not asked. The user may have answered "Cancel".
const FORGET: Duration = Duration::from_secs(60);

struct Known { label: Arc<str>, /** Made by someone whose programs are left alone. */ barred: bool, cpu: Option<f32>, /** Seen for the first time, so its CPU time cannot be compared yet. */ new: bool, /** `cpu` is from before a pause. It keeps its place with that, but does not show it. */ stale: bool, shown: bool,
    asked: Option<Instant>, error: Option<(EndError, Instant)>, /** The processes that were asked. */ who: Vec<(u32, u64)> }
#[derive(Default)]
pub struct Others { at: Option<Instant>, total: u64, base: HashMap<u32, (u64, u64)>, /** Everything that has had a window since it started. */ known: HashMap<Arc<str>, Known>, order: Vec<Arc<str>> }

impl Others {
    /// `windows` are the processes with a window of their own. `about` is asked once per program.
    pub fn update(&mut self, now: Instant, list: &[Loose], windows: &HashSet<u32>, pc: Option<Pc>, about: impl Fn(&str) -> Program) -> Vec<Row> {
        // Not looked at for a while, such as in the tray: an average over all that time says nothing about now.
        if self.at.is_some_and(|t| now - t > Duration::from_secs(10)) { self.at = None; for k in self.known.values_mut() { k.stale = true; } }
        #[derive(Default)]
        struct Sum { count: usize, mem: u64, used: u64, window: bool }
        let mut sums: HashMap<&Arc<str>, Sum> = HashMap::new();
        for p in list {
            let s = sums.entry(&p.file).or_default();
            // A different start time means the PID was reused.
            let before = self.base.get(&p.pid).filter(|b| b.0 == p.start).map_or(p.used, |b| b.1);
            *s = Sum { count: s.count + 1, mem: s.mem + p.mem, used: s.used + p.used.saturating_sub(before), window: s.window || windows.contains(&p.pid) };
        }
        self.known.retain(|f, _| sums.contains_key(f));
        for (f, _) in sums.iter().filter(|s| s.1.window) {
            if !self.known.contains_key(*f) {
                let p = about(f);
                let label = p.name.unwrap_or_else(|| { let n = f.rsplit('\\').next().unwrap_or(f); n.strip_suffix(".exe").unwrap_or(n).into() });
                self.known.insert((*f).clone(), Known { label: label.into(), barred: !rules::maker(&p.maker), cpu: None, new: true, stale: false, shown: false, asked: None, error: None, who: vec![] });
            }
        }
        // Short windows give jumpy numbers, so wait for a full one.
        if self.at.is_none_or(|t| now - t >= Duration::from_millis(900)) {
            let all = pc.map_or(0, |p| p.total.saturating_sub(self.total));
            for (f, k) in &mut self.known {
                if std::mem::take(&mut k.new) || self.at.is_none() || all == 0 { continue; }
                let c = (sums[f].used as f64 * 100.0 / all as f64).clamp(0.0, 100.0) as f32;
                // Smoothed, so a short peak does not move the list around.
                k.cpu = Some(k.cpu.filter(|_| !k.stale).map_or(c, |o| o * 0.6 + c * 0.4));
                k.stale = false;
            }
            (self.at, self.total) = (Some(now), pc.map_or(0, |p| p.total));
            self.base = list.iter().map(|p| (p.pid, (p.start, p.used))).collect();
        }
        for (f, k) in &mut self.known {
            // Closed and opened again: the new one was never asked.
            if !k.who.is_empty() && !list.iter().any(|p| k.who.contains(&(p.pid, p.start))) { (k.asked, k.error) = (None, None); k.who.clear(); }
            if k.asked.is_some_and(|t| now - t > FORGET) { k.asked = None; }
            if k.error.is_some_and(|e| now - e.1 > FORGET) { k.error = None; }
            let limit = if k.shown { HIDE } else { SHOW };
            k.shown = !k.barred && (sums[f].mem >= limit.0 || k.cpu.unwrap_or(0.0) >= limit.1 || k.asked.is_some() || k.error.is_some());
        }
        // The heaviest first. One only moves up when it is clearly heavier, so rows do not swap places under the mouse.
        let memory = pc.map_or(0, |p| p.mem_total).max(1) as f32;
        let weight = |f: &Arc<str>| self.known[f].cpu.unwrap_or(0.0) + sums[f].mem as f32 * 100.0 / memory;
        self.order.retain(|f| self.known.get(f).is_some_and(|k| k.shown));
        let mut new: Vec<_> = self.known.iter().filter(|(f, k)| k.shown && !self.order.contains(f)).map(|(f, _)| f.clone()).collect();
        new.sort_by(|a, b| weight(b).total_cmp(&weight(a)).then_with(|| a.cmp(b)));
        self.order.extend(new);
        for end in (1..self.order.len()).rev() { for i in 0..end { if weight(&self.order[i + 1]) > weight(&self.order[i]) * 1.2 + 0.3 { self.order.swap(i, i + 1); } } }
        self.order.iter().take(MOST).map(|f| {
            let (k, s) = (&self.known[f], &sums[f]);
            let state = match (k.error, k.asked) { (Some(e), _) => State::Refused(e.0), (_, Some(t)) if now - t < PATIENCE => State::Asked, (_, Some(_)) => State::Stays, _ => State::Open };
            // In the steps the window shows, so it is not drawn again for less.
            let cpu = k.cpu.filter(|_| !k.stale).map(|c| if c >= 1.0 { c.round() } else { (c * 2.0).round() / 2.0 });
            Row { file: f.clone(), label: k.label.clone(), count: s.count, cpu, mem: s.mem / STEP * STEP, window: s.window, state }
        }).collect()
    }
    /// Remembers what came of a click on Close.
    pub fn asked(&mut self, file: &str, now: Instant, who: &[Loose], result: Result<(), EndError>) {
        if let Some(k) = self.known.get_mut(file) { k.who = who.iter().map(|p| (p.pid, p.start)).collect(); (k.asked, k.error) = match result { Ok(()) => (Some(now), None), Err(e) => (None, Some((e, now))) }; }
    }
}
const STEP: u64 = 10 << 20;

#[cfg(test)]
mod tests {
    use super::*;
    const MB: u64 = 1 << 20;
    fn p(pid: u32, file: &str, mem: u64, used: u64) -> Loose { Loose { pid, start: 5, used, mem: mem * MB, file: file.into() } }
    fn pc(total: u64) -> Option<Pc> { Some(Pc { idle: 0, total, mem_free: 0, mem_total: 10_000 * MB }) }
    fn names(r: &[Row]) -> Vec<&str> { r.iter().map(|r| &*r.label).collect() }

    #[test]
    fn groups_and_limits() {
        let (t, mut o) = (Instant::now(), Others::default());
        let windows = HashSet::from([1, 4, 5, 6]);
        let name = |f: &str| Program { name: f.ends_with("web.exe").then(|| "Web browser".into()), maker: if f.ends_with("barred.exe") { "Riot Games, Inc.".into() } else { String::new() } };
        let list = |used| vec![p(1, r"C:\web.exe", 60, used), p(2, r"C:\web.exe", 70, used), p(3, r"C:\hidden.exe", 900, 0), p(4, r"C:\small.exe", 20, 0), p(5, r"C:\big.exe", 555, 0), p(6, r"C:\barred.exe", 900, 0)];
        let r = o.update(t, &list(0), &windows, pc(0), name);
        assert_eq!(names(&r), ["big", "Web browser"], "no window, too small or not allowed: not shown");
        assert_eq!((r[1].count, r[1].mem, r[1].cpu, r[0].mem), (2, 130 * MB, None, 550 * MB));
        // 2 x 100 of 1000 is 20% of the PC. That makes it the heaviest.
        let r = o.update(t + Duration::from_secs(1), &list(100), &windows, pc(1000), name);
        assert_eq!((names(&r), r[0].cpu), (vec!["Web browser", "big"], Some(20.0)));
        // Its window went to the tray: it stays listed, because it still uses the same.
        let r = o.update(t + Duration::from_secs(2), &list(200), &HashSet::from([4, 5, 6]), pc(2000), name);
        assert!(!r[0].window && r[0].cpu == Some(20.0));
        // Gone: nothing is kept.
        assert!(o.update(t + Duration::from_secs(3), &[], &windows, pc(3000), name).is_empty() && o.known.is_empty() && o.base.is_empty() && o.order.is_empty());
    }
    #[test]
    fn calm_list() {
        let (t, mut o) = (Instant::now(), Others::default());
        let all: HashSet<u32> = (0..50).collect();
        let mut at = 0;
        let mut go = |o: &mut Others, a, b| { at += 1; let r = o.update(t + Duration::from_secs(at), &[p(1, r"C:\a.exe", a, 0), p(2, r"C:\b.exe", b, 0)], &all, pc(at * 1000), |_| Program::default()); r.iter().map(|r| r.label.to_string()).collect::<String>() };
        assert_eq!(go(&mut o, 500, 400), "ab");
        assert_eq!(go(&mut o, 500, 520), "ab", "about the same: nothing moves");
        assert_eq!(go(&mut o, 500, 900), "ba");
        assert_eq!(go(&mut o, 90, 900), "ba", "just under the limit: stays");
        assert_eq!(go(&mut o, 70, 900), "b");
        assert_eq!(go(&mut o, 90, 900), "b", "not back before it is over the limit");
        let many: Vec<_> = (0..50).map(|i| p(i, &format!(r"C:\{i}.exe"), 200 + i as u64 * 100, 0)).collect();
        let r = Others::default().update(t, &many, &all, pc(0), |_| Program::default());
        assert_eq!((r.len(), &*r[0].label), (MOST, "49"));
    }
    #[test]
    fn asking() {
        let (t, mut o) = (Instant::now(), Others::default());
        let windows = HashSet::from([1]);
        let go = |o: &mut Others, s| o.update(t + Duration::from_secs(s), &[p(1, r"C:\a.exe", 500, 0)], &windows, pc(s * 1000), |_| Program::default())[0].state;
        assert_eq!(go(&mut o, 0), State::Open);
        let who = [p(1, r"C:\a.exe", 500, 0)];
        o.asked(r"C:\a.exe", t, &who, Ok(())); o.asked(r"C:\unknown.exe", t, &who, Ok(()));
        assert_eq!((go(&mut o, 1), go(&mut o, 5), go(&mut o, 59), go(&mut o, 61)), (State::Asked, State::Stays, State::Stays, State::Open));
        o.asked(r"C:\a.exe", t + Duration::from_secs(61), &who, Err(EndError::Denied));
        assert_eq!((go(&mut o, 62), go(&mut o, 130)), (State::Refused(EndError::Denied), State::Open));
        // Closed and opened again within the minute: a new one, with the normal button.
        o.asked(r"C:\a.exe", t + Duration::from_secs(130), &who, Ok(()));
        let r = o.update(t + Duration::from_secs(140), &[Loose { start: 77, ..who[0].clone() }], &windows, pc(140_000), |_| Program::default());
        assert_eq!(r[0].state, State::Open);
    }
    /// Back from the tray: every row in its old place, and no old number shown.
    #[test]
    fn after_a_pause() {
        let (t, mut o) = (Instant::now(), Others::default());
        let windows = HashSet::from([1, 2, 3]);
        // 1 is heavy through its CPU use, 3 is listed only for it.
        let mut go = |s: u64, n: u64| { let r = o.update(t + Duration::from_secs(s), &[p(1, r"C:\game.exe", 1000, n * 300), p(2, r"C:\web.exe", 2000, n * 10), p(3, r"C:\busy.exe", 60, n * 50)], &windows, pc(n * 1000), |_| Program::default()); r.iter().map(|r| (r.label.to_string(), r.cpu)).collect::<Vec<_>>() };
        go(0, 0);
        let list = |a, b, c| vec![("game".to_string(), a), ("web".to_string(), b), ("busy".to_string(), c)];
        let full = list(Some(30.0), Some(1.0), Some(5.0));
        assert_eq!((go(1, 1), go(2, 2)), (full.clone(), full.clone()));
        assert_eq!(go(100, 3), list(None, None, None));
        assert_eq!(go(101, 4), full);
    }
    #[test]
    fn smooth() {
        let (t, mut o) = (Instant::now(), Others::default());
        let windows = HashSet::from([1]);
        let mut used = 0;
        let mut go = |s: u64, more| { used += more; o.update(t + Duration::from_secs(s), &[p(1, r"C:\a.exe", 500, used)], &windows, pc(s * 1000), |_| Program::default())[0].cpu };
        assert_eq!((go(0, 0), go(1, 0), go(2, 500), go(3, 0)), (None, Some(0.0), Some(20.0), Some(12.0)));
        assert_eq!(go(4, 13), Some(8.0), "12 x 0.6 + 1.3 x 0.4 = 7.7");
    }
    /// The same process ID with another start time is another process, so its old CPU time says nothing.
    #[test]
    fn reused_id() {
        let (t, mut o) = (Instant::now(), Others::default());
        let windows = HashSet::from([1]);
        o.update(t, &[p(1, r"C:\a.exe", 500, 0)], &windows, pc(0), |_| Program::default());
        let r = o.update(t + Duration::from_secs(1), &[Loose { start: 9, ..p(1, r"C:\a.exe", 500, 900) }], &windows, pc(1000), |_| Program::default());
        assert_eq!(r[0].cpu, Some(0.0));
    }
}
