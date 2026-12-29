//! Explains what a process is doing: raw samples in, plain-language findings out.
use crate::{rules, sys, usage};
use std::fmt::Write;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct RawThread { pub tid: u32, pub cpu: u64, pub state: u32, pub reason: u32, pub switches: u32 }
#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub name: String, pub parent: Option<(u32, String)>, pub start: u64, pub uptime_s: u64,
    pub threads: Vec<RawThread>, pub handles: u32, pub private: u64, pub working: u64,
    pub hard_faults: u32, pub read: u64, pub written: u64,
    /// Visible windows: title, UI thread, not responding.
    pub windows: Vec<(String, u32, bool)>,
    pub can_end: Option<sys::EndError>,
}
/// One thread's wait chain, as readable steps.
#[derive(Clone, Debug, Default)]
pub struct Chain { pub tid: u32, pub deadlock: bool, pub wait_ms: u32, pub steps: Vec<String>, pub blocked_on: Option<String> }
#[derive(Clone, Debug, Default)]
pub struct Chains { pub list: Vec<Chain>, pub denied: usize, pub skipped: Option<&'static str> }

#[derive(Clone, Debug)]
pub struct Thread { pub tid: u32, pub cpu: Option<f32>, pub state: String, pub active: Option<bool>, pub ui: bool }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level { Bad, Warn, Ok }
#[derive(Clone, Debug)]
pub struct Finding { pub level: Level, pub title: String, pub text: String }
#[derive(Clone, Debug)]
pub struct Detail {
    pub pid: u32, pub ended: bool, pub path: Option<String>, pub p: Probe, pub threads: Vec<Thread>, pub chains: Chains,
    pub cpu: Option<f32>, pub read_s: Option<f64>, pub write_s: Option<f64>, pub faults_s: Option<f64>, pub pc: Option<sys::Pc>, pub pc_cpu: Option<f32>,
    pub findings: Vec<Finding>,
}

fn wait_reason(r: u32) -> &'static str {
    match r {
        0 | 7 => "a kernel or device operation", 1 | 8 | 3 | 10 => "free memory", 2 | 9 => "memory being read from disk",
        4 | 11 => "a sleep timer", 5 | 12 => "suspended", 6 | 13 => "an event, lock or timer", 15 => "new work (idle)",
        16 => "a message from another process", 17 => "a reply from another process", 18 | 19 => "virtual memory",
        27 => "a kernel resource", 28 | 34 | 35 => "a kernel lock", 29 => "a mutex", 37 => "a lock or condition", _ => "other",
    }
}
pub fn suspended(t: &RawThread) -> bool { t.state == 5 && matches!(t.reason, 5 | 12) }
fn state(t: &RawThread) -> String {
    match t.state { 1 | 3 | 7 => "Ready, waiting for a CPU".into(), 2 => "Running".into(), 4 => "Finished".into(), 6 => "Waiting for memory".into(),
        5 if suspended(t) => "Suspended".into(), 5 => format!("Waiting for {}", wait_reason(t.reason)), _ => "Starting".into() }
}

pub fn build(pid: u32, path: Option<String>, old: Option<&(Instant, Probe)>, at: Instant, p: Probe, chains: Chains, pc: Option<sys::Pc>, pc_cpu: Option<f32>) -> Detail {
    let old = old.filter(|(_, o)| o.start == p.start).map(|(t, o)| (at - *t, o)).filter(|(w, _)| *w >= Duration::from_millis(500));
    let mut threads: Vec<Thread> = p.threads.iter().map(|t| {
        let b = old.and_then(|(w, o)| Some((w, o.threads.iter().find(|x| x.tid == t.tid)?)));
        Thread { tid: t.tid, state: state(t), ui: p.windows.iter().any(|w| w.1 == t.tid),
            cpu: b.map(|(w, x)| usage::percent(t.cpu.saturating_sub(x.cpu), w)), active: b.map(|(_, x)| x.switches != t.switches) }
    }).collect();
    threads.sort_by(|a, b| b.cpu.unwrap_or(0.0).total_cmp(&a.cpu.unwrap_or(0.0)).then(b.ui.cmp(&a.ui)).then(a.tid.cmp(&b.tid)));
    let rate = |f: fn(&Probe) -> u64| old.map(|(w, o)| f(&p).saturating_sub(f(o)) as f64 / w.as_secs_f64());
    let mut d = Detail { pid, ended: false, path, cpu: old.map(|_| threads.iter().filter_map(|t| t.cpu).sum()), read_s: rate(|p| p.read), write_s: rate(|p| p.written), faults_s: rate(|p| p.hard_faults as u64),
        threads, chains, pc, pc_cpu, p, findings: vec![] };
    d.findings = diagnose(&d);
    d
}

fn diagnose(d: &Detail) -> Vec<Finding> {
    let mut f = vec![];
    let mut add = |level, title: &str, text: String| f.push(Finding { level, title: title.into(), text });
    let hung = d.p.windows.iter().find(|w| w.2);
    if let Some(c) = d.chains.list.iter().find(|c| c.deadlock) {
        add(Level::Bad, "Deadlock", format!("Windows found threads waiting on each other in a circle, so none of them can continue: {}. It will not recover; end the process.", c.steps.join(" → ")));
    }
    if !d.p.threads.is_empty() && d.p.threads.iter().all(suspended) {
        add(Level::Bad, "Suspended", "Every thread is suspended, so the process is frozen until something resumes it.".into());
    }
    if let Some((title, tid, _)) = hung {
        let t = d.threads.iter().find(|t| t.tid == *tid);
        let chain = d.chains.list.iter().find(|c| c.tid == *tid && c.blocked_on.is_some());
        let why = if let Some(c) = chain { format!("It is blocked on {}{}.", c.blocked_on.as_deref().unwrap_or(""), if c.wait_ms > 0 { format!(" for {}", secs(c.wait_ms)) } else { String::new() }) }
            else if t.and_then(|t| t.cpu).unwrap_or(0.0) >= 70.0 { "It is busy running code nonstop, which points to an endless loop or very heavy work.".into() }
            else if let Some(t) = t { format!("Its state is: {}. Windows does not say what it is waiting on.", t.state.to_lowercase()) }
            else { "Its state could not be read.".into() };
        add(Level::Bad, "Window not responding", format!("The window \"{title}\" has stopped handling input. The thread in charge of it is {tid}. {why}"));
    }
    for c in d.chains.list.iter().filter(|c| !c.deadlock && c.wait_ms >= 5000 && c.blocked_on.is_some() && !hung.is_some_and(|w| w.1 == c.tid)).take(3) {
        add(Level::Warn, "Blocked thread", format!("Thread {} has waited {} on {}. Background threads can do this normally, so it matters most if the app is also stuck.", c.tid, secs(c.wait_ms), c.blocked_on.as_deref().unwrap_or("")));
    }
    if let Some(t) = d.threads.iter().find(|t| t.cpu.unwrap_or(0.0) >= 90.0) {
        add(Level::Warn, "One thread is maxing out a CPU core", format!("Thread {} is at {:.0}%. This is normal while loading or playing. If nothing is happening on screen, it may be stuck in a loop.", t.tid, t.cpu.unwrap_or(0.0)));
    }
    let io = d.read_s.unwrap_or(0.0) + d.write_s.unwrap_or(0.0);
    if io >= 50e6 { add(Level::Warn, "Heavy reading or writing", format!("It is moving {:.0} MB per second, for example while loading or updating.", io / 1e6)); }
    if d.faults_s.unwrap_or(0.0) >= 200.0 { add(Level::Warn, "Waiting on the disk for memory", format!("{:.0} times per second it needs memory that has to be read from disk, which is slow.", d.faults_s.unwrap_or(0.0))); }
    if let Some(m) = d.pc { if m.mem_total > 0 && m.mem_free * 100 / m.mem_total < 8 { add(Level::Warn, "PC is low on RAM", format!("Only {:.1} GB is available, which can make everything stall.", m.mem_free as f64 / 1073741824.0)); } }
    if d.pc_cpu.unwrap_or(0.0) >= 95.0 { add(Level::Warn, "PC CPU is full", "Every core is busy, so this process may be waiting for its turn.".into()); }
    if d.p.handles >= 10_000 { add(Level::Warn, "Unusually many open handles", format!("{} are open, which can point to a leak.", d.p.handles)); }
    match d.p.can_end {
        Some(sys::EndError::Denied) => add(Level::Warn, "Windows will not let this app end it", format!("Access is denied. It is usually running as administrator or is protected. {}.", if crate::STORE { "You can close it in its own window or in Task Manager" } else { "Restarting League Closer as administrator may help" })),
        Some(sys::EndError::Failed(c)) => add(Level::Warn, "Cannot be opened for ending", format!("Windows returned error {c}.")),
        None => {}
    }
    if !f.iter().any(|x| x.level == Level::Bad) {
        let text = if d.p.windows.is_empty() { "It has no window of its own, so Windows cannot flag it as frozen. No deadlock was found." } else { "Its window is responding and no deadlock was found." };
        f.insert(0, Finding { level: Level::Ok, title: "No hang detected".into(), text: text.into() });
    }
    f
}

pub fn secs(ms: u32) -> String { if ms < 1000 { format!("{ms} ms") } else if ms < 120_000 { format!("{:.1} s", ms as f32 / 1000.0) } else { format!("{} min", ms / 60_000) } }
pub fn bytes(b: f64) -> String { if b >= 1073741824.0 { format!("{:.1} GB", b / 1073741824.0) } else if b >= 1048576.0 { format!("{:.0} MB", b / 1048576.0) } else { format!("{:.0} KB", b / 1024.0) } }
fn uptime(s: u64) -> String { if s >= 3600 { format!("{} h {} min", s / 3600, s % 3600 / 60) } else if s >= 60 { format!("{} min {} s", s / 60, s % 60) } else { format!("{s} s") } }

impl Detail {
    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let rate = |r: Option<f64>| r.map_or("–".into(), |r| format!("{}/s", bytes(r)));
        vec![
            ("CPU", self.cpu.map_or("–".into(), |c| format!("{c:.0}% of one core"))),
            ("RAM in use", bytes(self.p.working as f64)), ("RAM reserved", bytes(self.p.private as f64)),
            ("Read", rate(self.read_s)), ("Written", rate(self.write_s)),
            ("Threads", self.p.threads.len().to_string()), ("Handles", self.p.handles.to_string()),
            ("Running for", uptime(self.p.uptime_s)),
            ("Started by", self.p.parent.as_ref().map_or("–".into(), |(p, n)| format!("{n} ({p})"))),
        ]
    }
    pub fn report(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "League Closer {} report\nProcess: {} ({})\nPID: {}{}\nPath: {}", env!("CARGO_PKG_VERSION"), rules::any_label(&self.p.name), self.p.name, self.pid, if self.ended { " (has ended; last known data)" } else { "" }, self.path.as_deref().unwrap_or("not readable"));
        let _ = writeln!(s, "\nFINDINGS");
        for f in &self.findings { let _ = writeln!(s, "[{}] {}: {}", match f.level { Level::Bad => "PROBLEM", Level::Warn => "NOTE", Level::Ok => "OK" }, f.title, f.text); }
        let _ = writeln!(s, "\nDETAILS");
        for (k, v) in self.facts() { let _ = writeln!(s, "{k}: {v}"); }
        if let Some(m) = self.pc { let _ = writeln!(s, "PC: CPU {} in use, RAM {} available of {}", self.pc_cpu.map_or("–".into(), |c| format!("{c:.0}%")), bytes(m.mem_free as f64), bytes(m.mem_total as f64)); }
        let _ = writeln!(s, "\nWINDOWS");
        if self.p.windows.is_empty() { let _ = writeln!(s, "none"); }
        for (t, tid, h) in &self.p.windows { let _ = writeln!(s, "\"{t}\", thread {tid}, {}", if *h { "NOT RESPONDING" } else { "responding" }); }
        let _ = writeln!(s, "\nWAIT CHAINS");
        if let Some(n) = self.chains.skipped { let _ = writeln!(s, "{n}"); }
        else if self.chains.list.is_empty() { let _ = writeln!(s, "no blocked threads reported"); }
        for c in &self.chains.list { let _ = writeln!(s, "{}{} (waiting {})", if c.deadlock { "DEADLOCK: " } else { "" }, c.steps.join(" -> "), secs(c.wait_ms)); }
        if self.chains.denied > 0 { let _ = writeln!(s, "{} threads could not be inspected (access denied)", self.chains.denied); }
        let _ = writeln!(s, "\nTHREADS (id, CPU, state)");
        for t in &self.threads { let _ = writeln!(s, "{}\t{}\t{}{}{}", t.tid, t.cpu.map_or("–".into(), |c| format!("{c:.0}%")), t.state, if t.ui { ", UI thread" } else { "" }, if t.active == Some(false) { ", did not run since last check" } else { "" }); }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn th(tid: u32, cpu: u64, state: u32, reason: u32) -> RawThread { RawThread { tid, cpu, state, reason, switches: 1 } }
    fn run(p: Probe, old: Option<Probe>, c: Chains) -> Detail { let t = Instant::now(); let o = old.map(|o| (t, o)); build(1, None, o.as_ref(), t + Duration::from_secs(1), p, c, None, None) }
    fn has(d: &Detail, t: &str) -> bool { d.findings.iter().any(|f| f.title == t) }
    #[test]
    fn healthy() { let d = run(Probe { threads: vec![th(1, 0, 5, 6)], windows: vec![("A".into(), 1, false)], ..Default::default() }, None, Chains::default()); assert!(has(&d, "No hang detected")); assert_eq!(d.findings.len(), 1); }
    #[test]
    fn hung_in_loop() {
        let p = |c| Probe { threads: vec![th(1, c, 2, 0), th(2, 0, 5, 15)], windows: vec![("A".into(), 1, true)], ..Default::default() };
        let d = run(p(10_000_000), Some(p(0)), Chains::default());
        assert!(d.findings[0].text.contains("endless loop")); assert!(has(&d, "One thread is maxing out a CPU core")); assert!(!has(&d, "No hang detected"));
        assert!(d.report().contains("NOT RESPONDING"));
    }
    #[test]
    fn hung_on_lock_and_deadlock() {
        let c = Chains { list: vec![Chain { tid: 1, deadlock: true, wait_ms: 9000, steps: vec!["a".into(), "b".into()], blocked_on: Some("a mutex held by thread 2".into()) }], ..Default::default() };
        let d = run(Probe { threads: vec![th(1, 0, 5, 6)], windows: vec![("A".into(), 1, true)], ..Default::default() }, None, c);
        assert!(has(&d, "Deadlock")); assert!(d.findings.iter().any(|f| f.text.contains("a mutex held by thread 2 for 9.0 s")));
    }
    #[test]
    fn frozen() { assert!(has(&run(Probe { threads: vec![th(1, 0, 5, 5), th(2, 0, 5, 12)], ..Default::default() }, None, Chains::default()), "Suspended")); }
}
