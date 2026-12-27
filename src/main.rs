#![windows_subsystem = "windows"]
mod apps;
mod detail;
mod glass;
mod guard;
mod history;
mod icons;
mod others;
mod panes;
mod rules;
mod settings;
mod sys;
mod tray;
mod ui;
mod update;
mod usage;
mod widgets;
mod worker;

use eframe::egui::*;
use std::sync::{atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed}, mpsc, Arc, Mutex};
use std::time::Duration;

/// The class winit 0.30 gives real windows; its invisible helper window has a different one.
#[cfg_attr(not(windows), allow(dead_code))]
pub const WINDOW_CLASS: &str = "Window Class";
/// Windows starts the app with this, so it goes straight to the tray.
pub const STARTUP: &str = "--startup";
const ELEVATED: &str = "--after-restart";

fn main() {
    // The OpenGL library loads whatever DLL this names. Any program can set it for this user, which would hand
    // that program administrator rights after "Restart as administrator". Before any thread starts.
    std::env::remove_var("GLUTIN_WGL_OPENGL_DLL");
    let started_by = |what: &str| std::env::args().any(|a| a == what);
    let hidden = started_by(STARTUP);
    if !tray::first_instance(started_by(ELEVATED), hidden) { return; }
    // There is no console, so without this a crash or missing graphics driver would just look like nothing happened.
    std::panic::set_hook(Box::new(|e| sys::alert(&format!("League Closer has crashed.\n\n{e}"))));
    if let Err(e) = run(hidden, started_by(ELEVATED)) { sys::alert(&format!("League Closer could not open its window. Updating the graphics driver usually fixes this.\n\n{e}")); tray::quit(); }
}

fn run(hidden: bool, elevated: bool) -> eframe::Result {
    let set = settings::load();
    // Restarted as administrator, this can be another account. That one did not ask for it.
    let trouble = (!elevated && !sys::autostart(set.autostart)).then_some(ui::NO_AUTOSTART);
    let shared = Arc::new(worker::Shared::default());
    let (tx, rx) = mpsc::channel();
    let flags = Arc::new(worker::Flags { hidden: AtomicBool::new(hidden), background: AtomicBool::new(false), page: AtomicUsize::new(worker::HOME) });
    let log = Arc::new(Mutex::new(history::History::load(sys::data_file(), sys::may_save())));
    if hidden { tray::start_hidden(); }
    let (s, f, l) = (shared.clone(), flags.clone(), log.clone());
    std::thread::spawn(move || worker::run(rx, s, f, l));
    let (send, s) = (Mutex::new(tx.clone()), shared.clone());
    tray::start(tray::Hooks { send: Box::new(move |c| { let _ = send.lock().unwrap().send(c); }), view: Box::new(move || s.view()) });
    if hidden { tray::wait_for_open(); flags.hidden.store(false, Relaxed); let _ = tx.send(worker::Cmd::Wake); }

    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).unwrap().into_rgba8();
    let icon = IconData { width: img.width(), height: img.height(), rgba: img.into_raw() };
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default().with_title("League Closer").with_inner_size([600.0, 760.0]).with_min_inner_size([500.0, 290.0]).with_icon(icon).with_window_level(ui::level(set.on_top)),
        centered: true, vsync: false, ..Default::default()
    };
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
        std::thread::spawn(move || update::run(asked, u, move || f.hidden.load(Relaxed) || tray::hidden()));
        // The window appears with its first frame, which can take a while on a slow PC.
        std::thread::spawn(|| for _ in 0..150 { std::thread::sleep(Duration::from_millis(200)); if sys::fit_on_screen() { break; } });
        Ok(Box::new(ui::App { shared, flags, tx, look, detail, gone, temps, log, update, ask, set, blocked: sys::autostart_blocked(), may_save: sys::may_save(), s: ui::State::new(trouble) }))
    }))
}
