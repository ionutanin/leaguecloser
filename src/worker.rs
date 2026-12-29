//! The background threads: one scans, measures, ends and starts; one watches a selected process; one reads the GPU temperature.
use crate::apps::{APPS, N, SHORTCUT};
use crate::guard::{self, Source, Step, What};
use crate::{detail, disks, history, others, rules, sys, tray, usage};
use std::collections::{HashMap, HashSet};
use std::sync::{atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed}, mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// Apps are numbers in `APPS`. `sure` means the user agreed to lose what is running, such as a match.
pub enum Cmd { End { pid: u32, start: Option<u64>, sure: bool }, /** One of the other apps. Asks it to close, or ends it when `force`. */ Shut { file: Arc<str>, force: bool }, Close(usize, Source, bool), Restart(usize, Source, bool), Wake }

/// What the window shows of one app.
#[derive(Clone, Default)]
pub struct AppView { pub procs: Vec<sys::Raw>, /** Share of the whole PC, 0 to 100. */ pub cpu: Option<f32>, pub mem: u64, pub installed: bool, pub restarting: bool, pub closing: bool, /** A window of it is frozen. */ pub hung: bool, pub note: Option<String> }
impl AppView { pub fn risky(&self) -> bool { self.procs.iter().any(|p| p.risky) } }
/// One complete picture of the moment. It never changes: the worker replaces it, and everyone else shares it.
#[derive(Default)]
pub struct View { pub loaded: bool, pub apps: [AppView; N], pub vanguard: bool, /** Per process, where 100 means one full core. */ pub cpu: HashMap<u32, f32>, pub pc_cpu: Option<f32>, pub pc: Option<sys::Pc>, pub hung: HashSet<u32>, pub errors: HashMap<u32, sys::EndError>, /** Other open apps that use a lot, the heaviest first. */ pub others: Vec<others::Row>, /** What League Closer itself uses: share of the whole PC, and memory. */ pub own: Option<(Option<f32>, u64)> }
#[derive(Default)]
pub struct Shared { view: Mutex<Arc<View>>, /** Something risky turned up after the click, so the window has to ask. */ ask: Mutex<Option<What>> }
impl Shared {
    pub fn view(&self) -> Arc<View> { self.view.lock().unwrap().clone() }
    pub fn ask(&self) -> Option<What> { self.ask.lock().unwrap().take() }
}

pub const HOME: usize = usize::MAX;
/// What the window is doing, so the threads can do less while nobody is looking.
pub struct Flags { /** Minimized or in the tray. */ pub hidden: AtomicBool, pub background: AtomicBool, /** The warning about a full drive is on the screen, in a window that is in front. */ pub seen: AtomicBool, /** Number of the app that is open, or `HOME`. */ pub page: AtomicUsize }

/// What is going on with one app.
#[derive(Default)]
struct Run { /** After closing, keep closing until then in case something restarts. */ sweep: Option<Instant>, sure: bool, /** Give up at, everything gone since. */ restart: Option<(Instant, Option<Instant>)>, /** Where a launcher was running. */ seen: Option<Arc<str>>, note: Option<String>, installed: bool }

pub fn run(rx: mpsc::Receiver<Cmd>, shared: Arc<Shared>, flags: Arc<Flags>, log: Arc<Mutex<history::History>>) {
    let mut scanner = sys::Scanner::new();
    let mut runs: [Run; N] = Default::default();
    let mut errors: HashMap<u32, sys::EndError> = HashMap::new();
    let mut ended: HashSet<u32> = HashSet::new();
    let mut meter = usage::Meter::default();
    let mut own = std::collections::VecDeque::new();
    let mut shown = None;
    let mut first = true;
    let mut held = None;
    let (mut others, mut rows) = (others::Others::default(), vec![]);
    loop {
        let hidden = flags.hidden.load(Relaxed);
        let wait = if first { 0 } else if runs.iter().any(|r| r.sweep.is_some() || r.restart.is_some()) { 250 } else if hidden { 3000 } else if flags.background.load(Relaxed) { 2000 } else { 1000 };
        let cmd = if held.is_some() { held.take() } else { match rx.recv_timeout(Duration::from_millis(wait)) {
            Ok(c) => Some(c),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(_) => return,
        } };
        // The window may have come back while this waited.
        let hidden = flags.hidden.load(Relaxed);
        tray::settle(true);
        // Always scan right before ending, so a recycled PID is never hit.
        let Some((mut now, mut vanguard)) = scanner.scan() else { held = cmd; std::thread::sleep(Duration::from_secs(1)); continue };
        for (i, r) in runs.iter_mut().enumerate() {
            let at = now.iter().find(|p| p.app == i && APPS[i].launchers.iter().any(|l| p.name.eq_ignore_ascii_case(l))).and_then(|p| p.path.as_ref());
            // While closing, the first ones to go would leave the wrong one to start again.
            let new = at.is_some() && at != r.seen.as_ref() && r.sweep.is_none() && r.restart.is_none();
            if new { r.seen = at.cloned(); }
            // Can it be started: only looked up again when someone opens the window.
            if first || new || matches!(cmd, Some(Cmd::Wake)) { r.installed = (APPS[i].find)(r.seen.as_deref()).is_some(); }
        }
        first = false;
        // The click was judged on an older list. If a match has started since, ask instead of ending it.
        let risky = |a: usize| now.iter().any(|p| p.app == a && p.risky);
        let ask = match &cmd {
            Some(Cmd::End { pid, start, sure: false }) => now.iter().any(|p| p.pid == *pid && p.times.map(|t| t.0) == *start && p.risky).then_some((What::One(*pid), Source::Window)),
            Some(Cmd::Close(a, from, false)) if risky(*a) => Some((What::Close(*a), *from)),
            Some(Cmd::Restart(a, from, false)) if risky(*a) => Some((What::Restart(*a), *from)),
            _ => None,
        };
        match ask {
            Some((_, Source::Shortcut)) => tray::ask_again(),
            Some((_, Source::Menu)) => { tray::notify("A match has just started, so nothing was closed. Choose it again to confirm."); }
            _ => {}
        }
        let cmd = if ask.is_some() { Some(Cmd::Wake) } else { cmd };
        let (mut results, mut again) = (vec![], false);
        let mut acted = ask.is_some();
        // Said after ending, because a notification can take a while when Explorer is stuck.
        let mut say = None;
        match cmd {
            Some(Cmd::End { pid, start, .. }) => if let Some(p) = now.iter().find(|p| p.pid == pid && p.times.map(|t| t.0) == start) { runs[p.app].note = None; results.push((pid, p.app, sys::end(p))); },
            Some(Cmd::Close(a, from, sure)) => {
                let r = &mut runs[a];
                let none = !now.iter().any(|p| p.app == a);
                // With nothing to end, an app that starts in the next seconds must be left alone.
                if !none || r.sweep.is_some() { r.sweep = Some(Instant::now() + Duration::from_secs(3)); }
                (r.sure, r.restart, r.note, acted) = (sure, None, None, true);
                if from != Source::Window && none { say = Some(format!("{} is not running.", APPS[a].name)); }
                else if from == Source::Shortcut { say = Some(format!("Closing {}. {}", APPS[a].name, APPS[a].about)); }
            }
            // The closing sweep must be over before the app starts, or it would close it again.
            Some(Cmd::Restart(a, _, sure)) => { let r = &mut runs[a]; acted = true;
                // Close nothing that could not be started again.
                if (APPS[a].find)(r.seen.as_deref()).is_none() { r.installed = false; let e = format!("Could not find {} on this PC, so nothing was closed or started", APPS[a].name); if hidden { say = Some(e.clone()); } r.note = Some(e); }
                else { (r.sure, r.restart, r.note, r.sweep) = (sure, Some((Instant::now() + Duration::from_secs(10), None)), None, None); } }
            // Everything that runs this file at this moment. Windows is asked again about each one first.
            Some(Cmd::Shut { file, force }) => {
                let mine: Vec<_> = scanner.loose.iter().filter(|p| p.file == file).cloned().collect();
                // All of them, also after one that is refused.
                let r = if force { let mut r = Ok(()); for p in &mine { r = r.and(sys::end_other(p)); } r } else { sys::ask_to_close(&mine) };
                others.asked(&file, Instant::now(), &mine, r);
                (acted, again) = (true, force);
            }
            Some(Cmd::Wake) | None => {}
        }
        for p in &now { let r = &runs[p.app]; if (r.restart.is_some() || r.sweep.is_some()) && (r.sure || !p.risky) { results.push((p.pid, p.app, sys::end(p))); } }
        if let Some(s) = say { tray::notify(&s); }
        let mut swept = [false; N];
        for (i, r) in runs.iter_mut().enumerate() { if r.sweep.is_some_and(|t| Instant::now() > t) { r.sweep = None; swept[i] = true; } }
        if !results.is_empty() || again { acted = true; std::thread::sleep(Duration::from_millis(120)); if let Some(s) = scanner.scan() { (now, vanguard) = s; } }

        let pc = sys::pc();
        let hung = if now.is_empty() { HashSet::new() } else { sys::hung(&now) };
        meter.update(Instant::now(), now.iter().chain(&scanner.own), pc);
        // Only the dashboard shows these, so nothing is done for them anywhere else.
        if !hidden && flags.page.load(Relaxed) == HOME { rows = others.update(Instant::now(), &scanner.loose, &sys::with_window(&scanner.loose), pc, sys::program); }
        for (i, r) in runs.iter_mut().enumerate() {
            let Some((until, empty)) = r.restart.take() else { continue };
            acted = true;
            let left = now.iter().find(|p| p.app == i);
            let failed = match guard::restart_step(Instant::now(), until, empty, left.is_none()) {
                Step::Launch => match (APPS[i].find)(r.seen.as_deref()) { Some(s) => sys::start(&s, APPS[i].name).err(), None => Some(format!("Could not find {} on this PC", APPS[i].name)) },
                Step::GiveUp => Some(format!("{} was not restarted: {} would not close", APPS[i].name, left.map_or("a process", |p| &p.label))),
                Step::Wait(since) => { r.restart = Some((until, since)); None }
            };
            if let Some(e) = failed { if hidden { tray::notify(&e); } r.note = Some(e); }
        }
        ended.extend(results.iter().filter(|r| r.2.is_ok()).map(|r| r.0));
        let alive: HashMap<u32, String> = now.iter().filter(|p| APPS[p.app].freezes).map(|p| (p.pid, p.name.to_string())).collect();
        let froze = log.lock().unwrap().update(Instant::now(), &sys::clock(), &alive, &hung, &ended);
        let running: HashSet<u32> = now.iter().map(|p| p.pid).collect();
        ended.retain(|pid| running.contains(pid));
        // Refused after an earlier success only means that it is still shutting down.
        for r in &mut results { if r.2 == Err(sys::EndError::Denied) && ended.contains(&r.0) { r.2 = Ok(()); } }
        // The window shows this, but nobody sees that while it is hidden.
        if hidden { for i in (0..N).filter(|i| swept[*i]) {
            let left: Vec<_> = results.iter().filter(|r| r.1 == i && running.contains(&r.0)).filter_map(|r| r.2.err()).collect();
            if left.contains(&sys::EndError::Denied) { tray::notify(&format!("{} could not be closed, because it is running as administrator. {}.", APPS[i].name, if crate::STORE { "Close it in its own window or in Task Manager" } else { "Open League Closer and choose Restart as administrator" })); }
            else if !left.is_empty() { tray::notify(&format!("Some {} processes could not be closed. Open League Closer to see which.", APPS[i].name)); }
        } }
        let in_match = now.iter().any(|p| p.risky);
        for (id, pid) in froze {
            let Some(p) = now.iter().find(|p| p.pid == pid).cloned() else { continue };
            if hidden { tray::notify(&format!("{} stopped responding.{}", p.label, tray::shortcut().filter(|_| p.app == SHORTCUT).map_or(String::new(), |k| format!(" {k} closes {}.", APPS[SHORTCUT].name)))); }
            let (log, pcu) = (log.clone(), meter.pc);
            // Separate thread: asking about a frozen process must never hold up the list.
            std::thread::spawn(move || {
                let gone = || { log.lock().unwrap().explain(id, "It closed before the cause could be read.".into(), String::new()); tray::redraw(); };
                let at = Instant::now();
                let Some((a, _)) = sys::probe(pid, false) else { return gone() };
                std::thread::sleep(Duration::from_millis(700));
                let now = Instant::now();
                let Some((b, names)) = sys::probe(pid, false) else { return gone() };
                let chains = chains(in_match, &b, &names, pid);
                let d = detail::build(pid, p.path.as_deref().map(Into::into), Some(&(at, a)), now, b, chains, pc, pcu);
                let why = d.findings.iter().filter(|f| f.level == detail::Level::Bad).map(|f| f.text.clone()).collect::<Vec<_>>().join(" ");
                log.lock().unwrap().explain(id, if why.is_empty() { "It recovered before the cause could be read.".into() } else { why }, d.report());
                tray::redraw();
            });
        }
        for (pid, _, r) in results { match r { Ok(()) => { errors.remove(&pid); } Err(e) => { errors.insert(pid, e); } } }
        errors.retain(|pid, _| running.contains(pid));

        let mut v = View { loaded: true, vanguard, cpu: meter.procs.clone(), pc_cpu: meter.pc, pc, hung, errors: errors.clone(), others: rows.clone(), own: scanner.own.as_ref().map(|p| (usage::calm(&mut own, meter.share(std::slice::from_ref(p))), p.mem.unwrap_or(0))), ..Default::default() };
        for (a, r) in v.apps.iter_mut().zip(&runs) { (a.installed, a.restarting, a.closing, a.note) = (r.installed, r.restart.is_some(), r.sweep.is_some(), r.note.clone()); }
        for p in now { let a = &mut v.apps[p.app]; a.mem += p.mem.unwrap_or(0); a.hung |= v.hung.contains(&p.pid); a.procs.push(p); }
        for a in &mut v.apps { a.cpu = meter.share(&a.procs); }
        // Redraw only when something visible changed.
        let page = flags.page.load(Relaxed);
        let home = page == HOME;
        let look = (page, vanguard, v.pc_cpu.filter(|_| home).map(|c| c.round() as i32), pc.filter(|_| home).map(|p| p.mem_free / 107_374_182),
            v.apps.iter().enumerate().filter(|(i, _)| home || *i == page).map(|(_, a)| (a.procs.len(), a.cpu.map(|c| (c * 10.0).round() as i32), a.mem >> 20, a.installed, a.closing, a.hung)).collect::<Vec<_>>(),
            v.apps.get(page).map(|a| a.procs.iter().map(|p| (p.pid, p.mem.map(|m| m >> 20), v.cpu.get(&p.pid).map(|c| c.round() as i32), v.hung.contains(&p.pid), v.errors.contains_key(&p.pid))).collect::<Vec<_>>()), if home { rows.clone() } else { vec![] }, v.own.filter(|_| home).map(|(c, m)| (c.map(|c| (c * 10.0).round() as i32), m >> 20)));
        *shared.view.lock().unwrap() = Arc::new(v);
        if let Some((what, Source::Window)) = ask { *shared.ask.lock().unwrap() = Some(what); }
        // While minimized nobody sees it either. Coming back redraws, and wakes this thread.
        if !hidden && (acted || shown.as_ref() != Some(&look)) {
            // New rows and buttons need a second frame to settle, new numbers do not.
            let same = !acted && shown.as_ref().is_some_and(|s| s.0 == look.0 && s.4.iter().map(|a| a.0).eq(look.4.iter().map(|a| a.0)) && s.6.iter().map(|r| (&r.file, r.state)).eq(look.6.iter().map(|r| (&r.file, r.state))));
            shown = Some(look);
            if same { tray::redraw_once() } else { tray::redraw() }
        }
    }
}

#[cfg(all(test, windows, not(feature = "side-by-side")))]
mod tests {
    use super::*;
    /// Shows what the rules make of this PC. Only looks: nothing is ended or started.
    /// `cargo test -- --ignored --nocapture this_pc`
    #[test]
    #[ignore]
    fn this_pc() {
        let mut s = sys::Scanner::new();
        let t = Instant::now();
        let (now, vanguard) = s.scan().unwrap();
        println!("\nfirst scan {:?}, Vanguard running: {vanguard}", t.elapsed());
        let t = Instant::now();
        for _ in 0..200 { s.scan().unwrap(); }
        println!("later scans {:?} each", t.elapsed() / 200);
        for (i, a) in APPS.iter().enumerate() {
            let mine: Vec<_> = now.iter().filter(|p| p.app == i).collect();
            let seen = mine.iter().find(|p| a.launchers.iter().any(|l| p.name.eq_ignore_ascii_case(l))).and_then(|p| p.path.as_deref());
            println!("\n{}: {} processes, {} MB. Would start: {}", a.name, mine.len(), mine.iter().filter_map(|p| p.mem).sum::<u64>() >> 20, (a.find)(seen).map_or("not found".into(), |s| format!("{} {}", s.exe.display(), s.args)));
            // A running match is not even asked.
            for p in mine { println!("  {:>6} {:>5} MB  {:<24} {:<22} {}  {}", p.pid, p.mem.unwrap_or(0) >> 20, p.label, p.name, if p.risky { "match, needs a second click".into() } else { sys::probe(p.pid, true).and_then(|x| x.0.can_end).map_or("may be ended".into(), |e| format!("cannot be ended: {e:?}")) }, p.path.as_deref().unwrap_or("path unknown")); }
        }
        let (mut o, t) = (others::Others::default(), Instant::now());
        for _ in 0..2 { s.scan().unwrap(); println!("\n{:?}", t.elapsed()); for r in o.update(Instant::now(), &s.loose, &sys::with_window(&s.loose), sys::pc(), sys::program) { println!("  {:<40} {:>3} {:>6} MB {:?} {}", r.label, r.count, r.mem >> 20, r.cpu, r.file); } std::thread::sleep(Duration::from_secs(1)); }
        let t = Instant::now();
        for _ in 0..200 { std::hint::black_box(sys::with_window(&s.loose)); }
        println!("windows {:?} each", t.elapsed() / 200);
    }
}

const LIVE: &str = "Not checked while a match is running, to stay clear of the anti-cheat.";
/// A wait chain can lead into other processes, so during a match it is not followed at all.
fn chains(in_match: bool, p: &detail::Probe, names: &HashMap<u32, String>, pid: u32) -> detail::Chains {
    // The names are newer than the last scan, in case the match has only just started.
    if in_match || names.values().any(|n| rules::is_match(n, None)) { detail::Chains { skipped: Some(LIVE), ..Default::default() } } else { sys::chains(p, names, pid) }
}

pub type Pick = Option<(u32, Option<Arc<str>>)>;
/// Watches one selected process. Idle (blocked, no CPU) while nothing is selected.
pub fn inspector(rx: mpsc::Receiver<Pick>, out: Arc<Mutex<Option<detail::Detail>>>, shared: Arc<Shared>, flags: Arc<Flags>, gone: Arc<AtomicU32>) {
    let mut sel: Pick = None;
    let mut old: Option<(Instant, detail::Probe)> = None;
    loop {
        let next = match &sel {
            None => match rx.recv() { Ok(m) => Some(m), Err(_) => return },
            // The first refresh comes quickly, so CPU per thread shows up fast.
            Some(_) => match rx.recv_timeout(Duration::from_millis(1500)) { Ok(m) => Some(m), Err(mpsc::RecvTimeoutError::Timeout) => None, Err(_) => return },
        };
        if let Some(m) = next { sel = m; old = None; *out.lock().unwrap() = None; }
        let Some((pid, path)) = sel.clone() else { continue };
        if flags.hidden.load(Relaxed) { continue; }
        let v = shared.view();
        let in_match = v.apps.iter().any(|a| a.risky());
        let live = v.apps.iter().flat_map(|a| &a.procs).any(|p| p.pid == pid && p.risky);
        let mut rounds = if old.is_none() { 2 } else { 1 };
        while rounds > 0 {
            rounds -= 1;
            let at = Instant::now();
            // The live match is only ever observed, never opened with rights to change it.
            let probe = sys::probe(pid, !live && old.is_none()).filter(|(p, _)| old.as_ref().is_none_or(|(_, o)| o.start == p.start));
            let Some((mut p, names)) = probe else {
                gone.store(pid, Relaxed);
                if let Some(d) = out.lock().unwrap().as_mut() { d.ended = true; }
                sel = None;
                break;
            };
            if let Some((_, o)) = &old { p.can_end = o.can_end; }
            let chains = chains(in_match, &p, &names, pid);
            let d = detail::build(pid, path.as_deref().map(Into::into), old.as_ref(), at, p.clone(), chains, v.pc, v.pc_cpu);
            old = Some((at, p));
            *out.lock().unwrap() = Some(d);
            tray::redraw();
            if rounds > 0 { std::thread::sleep(Duration::from_millis(600)); }
        }
        tray::redraw();
    }
}

/// Watches the free space on the drives, also from the tray, because a game fills them while nobody looks at this window.
/// On its own thread, so a drive that has to wake up never delays anything else.
pub fn drives(out: Arc<Mutex<disks::View>>, flags: Arc<Flags>) {
    let (mut d, mut n) = (disks::Disks::default(), 0u32);
    // The page file is nearly always there. If it was moved, that reason is just not given.
    d.system = std::env::var("SystemDrive").ok().and_then(|s| s.chars().next()).unwrap_or('C').to_ascii_uppercase();
    // Only what the window shows, so it is not drawn again for less.
    let numbers = |v: &disks::View| v.list.iter().map(|d| disks::size(d.free)).collect::<Vec<_>>();
    loop {
        // About the previous measurement, so the window has had the time to show it.
        d.warn(flags.seen.load(Relaxed), tray::notify);
        // Hidden, every 30 seconds is enough. Opening the window wakes this thread.
        if !flags.hidden.load(Relaxed) || n % 3 == 0 {
            let v = d.update(Instant::now(), sys::disks(), sys::page_file());
            let mut o = out.lock().unwrap();
            let (new, rows) = (numbers(&v) != numbers(&o) || v.note != o.note, v.list.len() != o.list.len() || v.note.is_some() != o.note.is_some());
            *o = v;
            drop(o);
            if new && flags.page.load(Relaxed) == HOME && !flags.hidden.load(Relaxed) { if rows { tray::redraw(); } else { tray::redraw_once(); } }
        }
        n = n.wrapping_add(1);
        std::thread::park_timeout(Duration::from_secs(10));
    }
}

/// None before the first answer, Some(None) when the driver gives no temperature.
pub type GpuTemp = Option<Option<(f32, String)>>;
/// Reads the GPU temperature on its own thread, so a slow graphics driver never delays the list. Only the dashboard shows it.
pub fn thermometer(out: Arc<Mutex<GpuTemp>>, flags: Arc<Flags>) {
    let mut shown = None;
    loop {
        if !flags.hidden.load(Relaxed) && flags.page.load(Relaxed) == HOME {
            let gpu = sys::gpu();
            let look = gpu.as_ref().map(|g| g.0.round() as i32);
            *out.lock().unwrap() = Some(gpu);
            if shown != Some(look) { shown = Some(look); tray::redraw_once(); }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
