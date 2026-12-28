//! Turns cumulative CPU counters into percentages.
use crate::sys::{Pc, Raw};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// A process counts as maxed out here; a fully busy thread measures just under 100.
pub const FULL: f32 = 98.0;
const MIN_WINDOW: Duration = Duration::from_millis(900);

#[derive(Default)]
pub struct Meter {
    at: Option<Instant>, base: HashMap<u32, (u64, u64)>, base_pc: Option<Pc>,
    /// Per process, where 100 means one full CPU core.
    pub procs: HashMap<u32, f32>,
    /// Whole PC in use, 0 to 100.
    pub pc: Option<f32>,
    /// What the whole PC could do, on the scale of `procs`: 100 per core.
    all: f32,
}

pub fn percent(used_100ns: u64, wall: Duration) -> f32 { (used_100ns as f64 * 100.0 / (wall.as_nanos() as f64 / 100.0)) as f32 }

/// The average of the last ten measurements. Windows counts in steps, so one second of a very light program often reads as nothing at all.
pub fn calm(last: &mut VecDeque<f32>, now: Option<f32>) -> Option<f32> {
    last.extend(now);
    if last.len() > 10 { last.pop_front(); }
    (!last.is_empty()).then(|| last.iter().sum::<f32>() / last.len() as f32)
}

impl Meter {
    pub fn update<'a>(&mut self, now: Instant, list: impl IntoIterator<Item = &'a Raw>, pc: Option<Pc>) {
        // Short windows give jumpy numbers, so wait for a full one.
        let wall = match self.at { Some(t) if now - t < MIN_WINDOW => return, Some(t) => Some(now - t), None => None };
        let cur: HashMap<u32, (u64, u64)> = list.into_iter().filter_map(|p| Some((p.pid, p.times?))).collect();
        if let Some(wall) = wall {
            // A different start time means the PID was reused.
            self.procs = cur.iter().filter_map(|(pid, (start, t))| {
                let (s0, t0) = self.base.get(pid)?;
                (s0 == start).then(|| (*pid, percent(t.saturating_sub(*t0), wall)))
            }).collect();
            if let (Some(a), Some(b)) = (self.base_pc, pc) {
                let (total, idle) = (b.total.saturating_sub(a.total), b.idle.saturating_sub(a.idle));
                self.all = percent(total, wall);
                if total > 0 { self.pc = Some((100.0 - idle as f64 * 100.0 / total as f64).clamp(0.0, 100.0) as f32); }
            }
        }
        self.at = Some(now); self.base = cur; self.base_pc = pc;
    }
    /// How much of the whole PC these use together, 0 to 100, as Task Manager counts. None before the first measurement.
    pub fn share(&self, of: &[Raw]) -> Option<f32> { (self.all > 0.0).then(|| (of.iter().filter_map(|p| self.procs.get(&p.pid)).sum::<f32>() * 100.0 / self.all).clamp(0.0, 100.0)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn raw(pid: u32, start: u64, t: u64) -> Raw { Raw { times: Some((start, t)), ..Raw::new(pid, 0, "a", None) } }
    #[test]
    fn cpu() {
        let t0 = Instant::now(); let mut m = Meter::default();
        let pc = |idle, total| Some(Pc { idle, total, mem_free: 1, mem_total: 2 });
        m.update(t0, &[raw(1, 5, 0), raw(2, 5, 100), raw(3, 5, 0)], pc(0, 0));
        assert!(m.procs.is_empty());
        m.update(t0 + Duration::from_millis(300), &[raw(1, 5, 999)], None); // too soon, ignored
        assert!(m.procs.is_empty());
        // One second is 10,000,000 units.
        m.update(t0 + Duration::from_secs(1), &[raw(1, 5, 10_000_000), raw(2, 5, 25_000_100), raw(3, 9, 7)], pc(75, 100));
        assert_eq!(m.procs[&1], 100.0); assert_eq!(m.procs[&2], 250.0);
        assert!(!m.procs.contains_key(&3)); assert_eq!(m.pc, Some(25.0));
        // A PC with 4 cores: 350 of 400.
        assert!(m.share(&[raw(1, 5, 0)]).is_some());
        m.all = 400.0; assert_eq!(m.share(&[raw(1, 5, 0), raw(2, 5, 0), raw(3, 9, 0)]), Some(87.5)); assert_eq!(m.share(&[]), Some(0.0));
        assert_eq!(Meter::default().share(&[]), None);
        // Nothing in most seconds, a step in some: never shown as nothing.
        let mut l = VecDeque::new(); assert_eq!(calm(&mut l, None), None);
        for i in 0..100 { assert!(calm(&mut l, Some(if i % 5 == 0 { 0.2 } else { 0.0 })).is_some_and(|c| c > 0.0 && c <= 0.2)); }
        // The effort of starting is forgotten after ten.
        for _ in 0..10 { calm(&mut l, Some(5.0)); } assert_eq!((calm(&mut l, None), l.len()), (Some(5.0), 10));
    }
}
