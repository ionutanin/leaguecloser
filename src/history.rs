//! Remembers when a process stopped responding, why, and how it ended.
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

const KEEP: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub id: u64, pub when: String, pub name: String, pub pid: u32, pub cause: String, pub report: String, pub outcome: String }

#[derive(Default)]
pub struct History { pub list: Vec<Entry>, /** False when new entries are only kept until the app closes. */ pub saves: bool, file: Option<PathBuf>, live: HashMap<u32, (u64, Instant)>, next: u64 }

fn span(s: u64) -> String { if s >= 60 { format!("{} min {} s", s / 60, s % 60) } else { format!("{s} s") } }

impl History {
    pub fn load(file: Option<PathBuf>, saves: bool) -> Self {
        let mut h = History { file, saves, next: 1, ..Default::default() };
        let text = h.file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        if let Ok(Value::Array(a)) = serde_json::from_str(&text) {
            for v in a.into_iter().take(KEEP) {
                let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                let mut outcome = s("outcome");
                if outcome.is_empty() { outcome = "Unknown, League Closer was closed".into(); }
                let mut cause = s("cause");
                if cause.is_empty() { cause = "The cause was not captured.".into(); }
                h.list.push(Entry { id: h.next, when: s("when"), name: s("name"), pid: v.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32, cause, report: s("report"), outcome });
                h.next += 1;
            }
        }
        h
    }

    /// Written to a temporary file first, so a crash cannot leave half a history behind.
    fn save(&self) {
        if !self.saves { return; }
        let Some(f) = &self.file else { return };
        let a: Vec<Value> = self.list.iter().map(|e| json!({ "when": e.when, "name": e.name, "pid": e.pid, "cause": e.cause, "report": e.report, "outcome": e.outcome })).collect();
        if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
        let tmp = f.with_extension("tmp");
        if std::fs::write(&tmp, Value::Array(a).to_string()).is_ok() { let _ = std::fs::rename(&tmp, f); }
    }

    /// Feeds in the current state. Returns freezes that just began, as (entry id, pid).
    pub fn update(&mut self, now: Instant, when: &str, alive: &HashMap<u32, String>, hung: &HashSet<u32>, ended: &HashSet<u32>) -> Vec<(u64, u32)> {
        let mut changed = false;
        let live = std::mem::take(&mut self.live);
        for (pid, (id, since)) in live {
            if hung.contains(&pid) && alive.contains_key(&pid) { self.live.insert(pid, (id, since)); continue; }
            let t = span((now - since).as_secs());
            let o = if alive.contains_key(&pid) { format!("Recovered after {t}") } else if ended.contains(&pid) { format!("You ended it after {t}") } else { format!("Closed after {t}") };
            if let Some(e) = self.list.iter_mut().find(|e| e.id == id) { e.outcome = o; changed = true; }
        }
        let mut new = vec![];
        for pid in hung {
            let Some(name) = alive.get(pid) else { continue };
            if self.live.contains_key(pid) { continue; }
            let id = self.next; self.next += 1;
            self.live.insert(*pid, (id, now));
            self.list.insert(0, Entry { id, when: when.into(), name: name.clone(), pid: *pid, cause: String::new(), report: String::new(), outcome: String::new() });
            new.push((id, *pid)); changed = true;
        }
        self.list.truncate(KEEP);
        if changed { self.save(); }
        new
    }

    pub fn explain(&mut self, id: u64, cause: String, report: String) {
        if let Some(e) = self.list.iter_mut().find(|e| e.id == id) { e.cause = cause; e.report = report; self.save(); }
    }
    pub fn clear(&mut self) { self.list.clear(); self.live.clear(); self.save(); }
    pub fn text(&self) -> String {
        let mut s = String::from("League Closer freeze history\n");
        for e in &self.list { s += &format!("\n{}  {} (PID {})\nCause: {}\nResult: {}\n", e.when, e.name, e.pid, if e.cause.is_empty() { "not captured" } else { &e.cause }, if e.outcome.is_empty() { "Still frozen" } else { &e.outcome }); }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn lifecycle() {
        let f = std::env::temp_dir().join(format!("lc-{}/h.json", std::process::id()));
        let mut h = History::load(Some(f.clone()), true);
        let t = Instant::now(); let s = |n| t + Duration::from_secs(n);
        let alive: HashMap<u32, String> = [(1, "a.exe".to_string()), (2, "b.exe".to_string())].into(); let none = HashSet::new();
        let both = HashSet::from([1, 2]);
        let new = h.update(s(0), "x", &alive, &both, &none); assert_eq!(new.len(), 2);
        assert!(h.update(s(1), "x", &alive, &both, &none).is_empty()); // one freeze, one entry
        let id = new.iter().find(|n| n.1 == 1).unwrap().0;
        h.explain(id, "lock".into(), "full".into());
        h.update(s(75), "x", &alive, &HashSet::from([2]), &none);
        let only: HashMap<u32, String> = [(1, "a.exe".to_string())].into();
        h.update(s(80), "x", &only, &none, &HashSet::from([2]));
        let g = |p| h.list.iter().find(|e| e.pid == p).unwrap();
        assert_eq!(g(1).outcome, "Recovered after 1 min 15 s"); assert_eq!(g(2).outcome, "You ended it after 1 min 20 s"); assert_eq!(g(1).cause, "lock");
        h.update(s(90), "x", &alive, &HashSet::from([1]), &none); assert_eq!(h.list.len(), 3);
        let r = History::load(Some(f.clone()), true); assert_eq!(r.list.len(), 3); assert!(r.list[0].outcome.starts_with("Unknown")); assert_eq!(r.list[0].cause, "The cause was not captured.");
        let mut admin = History::load(Some(f.clone()), false); admin.clear(); assert_eq!(History::load(Some(f.clone()), true).list.len(), 3); // read, but never written
        std::fs::write(&f, "{broken").unwrap(); assert!(History::load(Some(f), true).list.is_empty());
    }
}
