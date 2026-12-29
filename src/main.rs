#![windows_subsystem = "windows"]
mod apps;
mod detail;
mod disks;
mod glass;
mod guard;
mod history;
mod icons;
mod others;
mod panes;
mod rules;
mod settings;
mod shortcut;
#[cfg(all(windows, feature = "store"))]
mod store;
mod sys;
mod tray;
mod ui;
mod update;
mod usage;
mod widgets;
mod worker;

use eframe::egui::*;
use std::sync::{atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed}, mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The class winit 0.30 gives real windows; its invisible helper window has a different one.
#[cfg_attr(not(windows), allow(dead_code))]
pub const WINDOW_CLASS: &str = "Window Class";
/// Windows starts the app with this, so it goes straight to the tray.
pub const STARTUP: &str = "--startup";
/// The version for the Microsoft Store.
pub const STORE: bool = cfg!(feature = "store");
const ELEVATED: &str = "--after-restart";
/// Given once for every restart in a row after the graphics connection was lost.
const LOST: &str = "--graphics-lost";
static STARTED: OnceLock<Instant> = OnceLock::new();
static FLAGS: OnceLock<Arc<worker::Flags>> = OnceLock::new();

/// How long to wait before restart number `before` + 1 in a row, or None to give up. A copy that ran for a while starts counting again.
fn next_try(before: usize, ran: Duration) -> Option<(usize, Duration)> {
    let n = if ran > Duration::from_secs(60) { 0 } else { before };
    [0, 2, 5, 10].get(n).map(|s| (n + 1, Duration::from_secs(*s)))
}
/// Waking from sleep or a new graphics driver can cut the connection to the graphics card. eframe panics then, and
/// only a new window gets a new connection. Returns when it could not restart.
fn graphics_lost() {
    // As administrator it would start a file that other programs may have replaced, without Windows asking.
    if !sys::may_save() { return; }
    let before = std::env::args().filter(|a| a == LOST).count();
    let Some((n, wait)) = next_try(before, STARTED.get().map_or(Duration::ZERO, |t| t.elapsed())) else { return };
    std::thread::sleep(wait);
    let hidden = tray::hidden() || FLAGS.get().is_some_and(|f| f.hidden.load(Relaxed));
    #[cfg(all(windows, feature = "store"))]
    { let mut args = vec![LOST; n]; args.extend(hidden.then_some(STARTUP)); if store::again(&args) { tray::quit(); } }
    #[cfg(not(all(windows, feature = "store")))]
    let Ok(exe) = std::env::current_exe() else { return };
    #[cfg(not(all(windows, feature = "store")))]
    if std::process::Command::new(exe).args(vec![LOST; n]).args(hidden.then_some(STARTUP)).spawn().is_ok() { tray::quit(); }
}

fn main() {
    // The OpenGL library loads whatever DLL this names. Any program can set it for this user, which would hand
    // that program administrator rights after "Restart as administrator". Before any thread starts.
    std::env::remove_var("GLUTIN_WGL_OPENGL_DLL");
    let _ = STARTED.set(Instant::now());
    let started_by = |what: &str| std::env::args().any(|a| a == what);
    let hidden = started_by(STARTUP);
    #[cfg(all(windows, feature = "store"))]
    let hidden = hidden || store::at_sign_in();
    if !tray::first_instance(started_by(ELEVATED) || started_by(LOST), hidden) { return; }
    // There is no console, so without this a crash or missing graphics driver would just look like nothing happened.
    std::panic::set_hook(Box::new(|e| {
        if e.location().is_some_and(|l| l.file().contains("glow")) {
            graphics_lost();
            sys::alert(&format!("League Closer lost its connection to the graphics card. This can happen after sleep or a driver update. Please start it again.\n\n{e}"));
        } else { sys::alert(&format!("League Closer has crashed.\n\n{e}")); }
    }));
    if let Err(e) = run(hidden, started_by(ELEVATED)) {
        // Right after waking, the graphics driver may not be ready yet.
        if started_by(LOST) { graphics_lost(); }
        sys::alert(&format!("League Closer could not open its window. Updating the graphics driver usually fixes this.\n\n{e}")); tray::quit(); }
}

fn run(hidden: bool, elevated: bool) -> eframe::Result {
    let set = settings::load();
    // Restarted as administrator, this can be another account. That one did not ask for it.
    #[cfg(all(windows, feature = "store"))]
    store::look();
    // In the Store version, Windows keeps the switch, and the Start menu has the app.
    let trouble = (!STORE && set.asked && !elevated && !sys::autostart(set.autostart)).then_some(ui::NO_AUTOSTART);
    if !STORE && set.asked { shortcut::check(); }
    let shared = Arc::new(worker::Shared::default());
    let (tx, rx) = mpsc::channel();
    let flags = Arc::new(worker::Flags { hidden: AtomicBool::new(hidden), background: AtomicBool::new(false), seen: AtomicBool::new(false), page: AtomicUsize::new(worker::HOME) });
    let _ = FLAGS.set(flags.clone());
    let log = Arc::new(Mutex::new(history::History::load(sys::data_file(), sys::may_save())));
    if hidden { tray::start_hidden(); }
    let (s, f, l) = (shared.clone(), flags.clone(), log.clone());
    std::thread::spawn(move || worker::run(rx, s, f, l));
    let (send, s) = (Mutex::new(tx.clone()), shared.clone());
    tray::start(tray::Hooks { send: Box::new(move |c| { let _ = send.lock().unwrap().send(c); }), view: Box::new(move || s.view()) });
    // Before the window, because it also warns from the tray.
    let disks = Arc::new(Mutex::new(disks::View::default()));
    let (d, f) = (disks.clone(), flags.clone());
    let drives = std::thread::spawn(move || worker::drives(d, f)).thread().clone();
    if hidden { tray::wait_for_open(); flags.hidden.store(false, Relaxed); let _ = tx.send(worker::Cmd::Wake); drives.unpark(); }

    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).unwrap().into_rgba8();
    let icon = IconData { width: img.width(), height: img.height(), rgba: img.into_raw() };
    #[cfg_attr(not(feature = "side-by-side"), allow(unused_mut))]
    let mut opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default().with_title("League Closer").with_inner_size([600.0, 820.0]).with_min_inner_size([500.0, 290.0]).with_icon(icon).with_window_level(ui::level(set.on_top)),
        centered: true, vsync: false, ..Default::default()
    };
    // Tests can run on another screen without getting in the way: "x,y" in points.
    #[cfg(feature = "side-by-side")]
    if let Some((x, y)) = std::env::var("LC_AT").ok().and_then(|a| { let (x, y) = a.split_once(',')?; Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?)) }) {
        opts.centered = false;
        opts.viewport = opts.viewport.with_position([x, y]).with_active(false);
    }
    eframe::run_native("League Closer", opts, Box::new(move |cc| {
        let mut f = FontDefinitions::default();
        f.font_data.insert("inter".into(), Arc::new(FontData::from_static(include_bytes!("../assets/Inter-Regular.otf"))));
        f.font_data.insert("inter-semi".into(), Arc::new(FontData::from_static(include_bytes!("../assets/Inter-SemiBold.otf"))));
        f.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".into());
        f.families.insert(FontFamily::Name("semi".into()), vec!["inter-semi".into(), "inter".into()]);
        cc.egui_ctx.set_fonts(f);
        cc.egui_ctx.set_theme(Theme::Dark);
        cc.egui_ctx.send_viewport_cmd(ViewportCommand::SetTheme(SystemTheme::Dark));
        tray::attach(cc.egui_ctx.clone());
        #[cfg(all(windows, feature = "side-by-side"))]
        sys::break_graphics();
        let temps = Arc::new(Mutex::new(None));
        let (t, f) = (temps.clone(), flags.clone());
        std::thread::spawn(move || worker::thermometer(t, f));
        let detail = Arc::new(Mutex::new(None));
        let gone = Arc::new(AtomicU32::new(0));
        let (look, seen) = mpsc::channel();
        let (d, s, f, g) = (detail.clone(), shared.clone(), flags.clone(), gone.clone());
        std::thread::spawn(move || worker::inspector(seen, d, s, f, g));
        let update = update::Shared::default();
        let (ask, asked) = mpsc::channel();
        let u = update.clone();
        let f = flags.clone();
        // The Store does its own updates.
        if !STORE { std::thread::spawn(move || update::run(asked, u, move || f.hidden.load(Relaxed) || tray::hidden())); }
        // The window appears with its first frame, which can take a while on a slow PC.
        std::thread::spawn(|| for _ in 0..150 { std::thread::sleep(Duration::from_millis(200)); if sys::fit_on_screen() { break; } });
        Ok(Box::new(ui::App { shared, flags, tx, look, detail, gone, temps, disks, drives, log, update, ask, set, blocked: sys::autostart_blocked(), may_save: sys::may_save(), s: ui::State::new(trouble, !set.asked && sys::may_save()) }))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restarts_after_lost_graphics() {
        let s = Duration::from_secs;
        // At once, then slower, and not forever.
        assert_eq!([0, 1, 2, 3, 4].map(|n| next_try(n, s(5)).map(|t| t.1)), [Some(s(0)), Some(s(2)), Some(s(5)), Some(s(10)), None]);
        // It worked for a while, so this is a new loss.
        assert_eq!(next_try(4, s(3600)), Some((1, s(0))));
    }
}
