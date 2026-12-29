//! The window: a dashboard with one card per app, and a page with the processes of each app.
use crate::apps::{APPS, SHORTCUT};
use crate::glass::{self, alpha, Glass};
use crate::guard::{Confirm, Source, What};
use crate::others::{Row, State as Shut};
use crate::widgets::*;
use crate::worker::{AppView, Cmd, Flags, GpuTemp, Pick, Shared, View, HOME};
use crate::disks;
use crate::{detail, history, settings, sys, tray, update, usage};
use eframe::egui::*;
use std::collections::HashMap;
use std::sync::{atomic::{AtomicU32, Ordering::Relaxed}, mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
pub const NO_AUTOSTART: &str = "Windows did not allow changing what starts with it";
const PANE: f32 = 420.0;
/// The list needs this much. With less left next to the side panel, the panel takes the whole window.
const LIST: f32 = 500.0;
const FRAME: Duration = Duration::from_micros(16_667);
/// A dashboard card is at least this wide, so wider windows get more columns. Only with two columns it may be narrower.
const CARD: Vec2 = vec2(250.0, 200.0);
const GAP: f32 = 10.0;
/// Which of the other apps a question is about.
pub fn key(file: &str) -> u64 { Id::new(file).value() }
/// Two columns in the smallest window, more as it gets wider, but none that would stay empty.
fn columns(width: f32, apps: usize) -> usize { (((width + GAP) / (CARD.x + GAP)) as usize).max(2).min(apps.max(1)) }

pub struct App {
    pub shared: Arc<Shared>, pub flags: Arc<Flags>, pub tx: mpsc::Sender<Cmd>, pub look: mpsc::Sender<Pick>,
    pub detail: Arc<Mutex<Option<detail::Detail>>>, pub gone: Arc<AtomicU32>, pub temps: Arc<Mutex<GpuTemp>>, pub disks: Arc<Mutex<disks::View>>, /** Reads the free space on the drives. */ pub drives: std::thread::Thread, pub log: Arc<Mutex<history::History>>,
    pub update: update::Shared, pub ask: mpsc::Sender<update::Ask>,
    pub set: settings::Settings,
    /// Starting with Windows was switched off in Windows itself.
    pub blocked: bool,
    /// Not as administrator.
    pub may_save: bool,
    pub s: State,
}
/// What only the window itself knows.
pub struct State {
    /// Number of the open app; None is the dashboard.
    page: Option<usize>,
    pub history: bool, pub selected: Option<u32>, pub copied: Option<Instant>, pub copied_id: u64, pub confirm: Confirm,
    /// Width of the window before it was widened for the side panel.
    grew: Option<f32>,
    /// Processes that were just told to end.
    pending: HashMap<u32, Instant>,
    backdrop: Option<(Rect, Arc<epaint::Mesh>)>, icons: Icons,
    /// Start of the last frame.
    painted: Instant,
    /// Something about the settings that went wrong.
    trouble: Option<&'static str>,
    /// The question of the first start, and whether it says to make a shortcut.
    setup: Option<bool>,
    /// The update thread knows that the window is open. From then on it looks by itself.
    looked: bool,
}
impl State { pub fn new(trouble: Option<&'static str>, first: bool) -> Self { State { page: None, history: false, selected: None, copied: None, copied_id: 0, confirm: Confirm::default(), grew: None, pending: HashMap::new(), backdrop: None, icons: Icons::default(), painted: Instant::now(), trouble, setup: first.then_some(true), looked: false } } }

/// Column positions, shared by the header and the rows so they always line up.
struct Cols { name: f32, pid: f32, cpu: f32, mem: f32, end: f32 }
fn cols(r: Rect) -> Cols { let e = r.right() - 14.0; Cols { name: r.left() + 36.0, end: e, mem: e - 84.0, cpu: e - 162.0, pid: e - 224.0 } }
pub fn level(on_top: bool) -> WindowLevel { if on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal } }
/// CPU and RAM of one app next to each other, 30 points high.
fn meters(ui: &Ui, r: Rect, a: &AppView, pc: Option<sys::Pc>) {
    let w = (r.width() - 24.0) / 2.0;
    meter(ui, Rect::from_min_size(r.min, vec2(w, 30.0)), "CPU", "", a.cpu, CPU);
    meter(ui, Rect::from_min_size(pos2(r.right() - w, r.top()), vec2(w, 30.0)), "RAM", &mem(a.mem), share(a, pc), RAM);
}
/// How much of the RAM of the PC an app uses, in percent.
fn share(a: &AppView, pc: Option<sys::Pc>) -> Option<f32> { pc.filter(|p| p.mem_total > 0).map(|p| a.mem as f32 * 100.0 / p.mem_total as f32) }
type Own = Option<(Option<f32>, u64)>;
/// What League Closer itself uses, small, so nobody has to wonder.
fn uses(ui: &Ui, at: Pos2, own: Own, room: f32) {
    let Some((cpu, m)) = own else { return };
    // Windows misses work this short, and it is never really nothing.
    let text = format!("League Closer:  {} CPU  ·  {} RAM", cpu.map_or("–".into(), |c| share_text(c.max(0.01))), mem(m));
    clipped(ui, at, &text, reg(12.5), MUTED, room);
    let resp = ui.interact(Rect::from_min_size(at, vec2(room.min(width(ui, &text, reg(12.5))), 16.0)), Id::new("own use"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text));
    resp.on_hover_text("What this app uses itself. CPU is its share of the whole PC over the last seconds.");
}
fn status(a: &AppView) -> (String, Color32) {
    let n = a.procs.len();
    if a.restarting { (if n == 0 { "Starting…" } else { "Restarting…" }.into(), GOLD) } else if a.risky() { (format!("Match running  ·  {}", count(n)), VIOLET) }
    else if a.hung { (format!("Not responding  ·  {}", count(n)), RED) }
    else if a.closing && n > 0 { (format!("Closing  ·  {} left", count(n)), GOLD) } else if n > 0 { (format!("Running  ·  {}", count(n)), GREEN) }
    else { (if a.installed { "Not running" } else { "Not found on this PC" }.into(), MUTED) }
}

impl App {
    /// Opens or closes the side panel.
    pub fn select(&mut self, ctx: &Context, to: Pick) { self.side(ctx, to, false); }
    pub fn side(&mut self, ctx: &Context, to: Pick, history: bool) {
        self.s.history = history;
        self.gone.store(0, Relaxed);
        self.s.selected = to.as_ref().map(|t| t.0);
        self.s.copied = None;
        let _ = self.look.send(to);
        ctx.request_repaint();
    }
    fn open(&mut self, ctx: &Context, page: Option<usize>) {
        self.s.page = page;
        self.flags.page.store(page.unwrap_or(HOME), Relaxed);
        self.s.confirm.clear();
        self.side(ctx, None, false);
        // The numbers of the dashboard were not kept up while it was closed.
        if page.is_none() { let _ = self.tx.send(Cmd::Wake); }
    }
    /// Widens the window for the side panel and narrows it again. Waits while it is maximized or out of sight.
    fn widen(&mut self, ctx: &Context) {
        let open = self.s.selected.is_some() || self.s.history;
        if open == self.s.grew.is_some() || self.flags.hidden.load(Relaxed) { return; }
        let (full, size) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false), i.screen_rect().size()));
        if full { return; }
        let x = match self.s.grew.take() {
            None => { self.s.grew = Some(size.x); size.x + PANE }
            // On a small screen, or after resizing by hand, there may be less than the full panel to take off.
            Some(before) => (size.x - PANE).max(before.min(size.x)),
        };
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(x, size.y)));
        if open { tray::fit_soon(); }
    }

    fn close(&mut self, a: usize, v: &AppView) {
        if !self.s.confirm.click(What::Close(a), v.risky(), Instant::now()) { return; }
        for p in &v.procs { self.s.pending.insert(p.pid, Instant::now()); }
        let _ = self.tx.send(Cmd::Close(a, Source::Window, v.risky()));
    }
    fn restart(&mut self, a: usize, v: &AppView) { if self.s.confirm.click(What::Restart(a), v.risky(), Instant::now()) { let _ = self.tx.send(Cmd::Restart(a, Source::Window, v.risky())); } }

    fn history_button(&mut self, ui: &mut Ui, r: Rect) { if Btn::new("history", "History").say("Freeze history").show(ui, r) { let open = !self.s.history; self.side(ui.ctx(), None, open); } }

    // ---- Dashboard ----

    fn home_head(&mut self, ui: &mut Ui, v: &View) {
        let title = ui.label(RichText::new("League Closer").font(semi(23.0)).color(TEXT)).rect;
        let version = ui.painter().text(pos2(title.right() + 9.0, title.bottom() - 4.5), Align2::LEFT_BOTTOM, VERSION, reg(12.5), MUTED);
        let right = ui.max_rect().right();
        let hb = Rect::from_min_size(pos2(right - 92.0, title.top() + 2.0), vec2(92.0, 34.0));
        self.history_button(ui, hb);
        let top = if check_width(ui, "Always on top") <= hb.left() - 30.0 - version.right() { "Always on top" } else { "On top" };
        let x = hb.left() - 16.0 - check_width(ui, top);
        if check(ui, pos2(x, hb.center().y), Id::new("on top"), self.set.on_top, top, "Always on top") {
            self.set.on_top = !self.set.on_top;
            ui.ctx().send_viewport_cmd(ViewportCommand::WindowLevel(level(self.set.on_top)));
            self.save();
        }
        // Under the other one, on the line with the number of apps, which must keep its room.
        if self.may_save && self.s.setup.is_none() {
            let taken = title.left() + width(ui, "88 apps running", reg(14.0)) + 12.0;
            let full = "Start with Windows";
            let w = check_width(ui, full);
            let (text, x) = if x >= taken && x + w <= right { (full, x) } else if right - w >= taken { (full, right - w) } else { ("Autostart", right - check_width(ui, "Autostart")) };
            #[cfg(not(all(windows, feature = "store")))]
            let on = self.set.autostart && !self.blocked;
            #[cfg(all(windows, feature = "store"))]
            let on = crate::store::starts_with_windows();
            if check(ui, pos2(x, hb.center().y + 26.0), Id::new("autostart"), on, text, full) {
                if !on { sys::autostart_unblock(); }
                let done = sys::autostart(!on);
                self.blocked = sys::autostart_blocked();
                if done { self.set.autostart = !on; self.save(); }
                if !done || (!on && self.blocked) { self.s.trouble = Some(NO_AUTOSTART); }
            }
        }
        ui.add_space(2.0);
        let n = v.apps.iter().filter(|a| !a.procs.is_empty()).count() + v.others.len();
        let s = if !v.loaded { "Looking for apps…".into() } else { match n { 0 => "No apps running".into(), 1 => "1 app running".into(), n => format!("{n} apps running") } };
        ui.label(RichText::new(s).font(reg(14.0)).color(MUTED));
    }
    fn save(&mut self) { self.s.trouble = (!settings::save(self.set)).then_some("The settings could not be saved, so they last until the app closes"); }

    /// Asked once, on a new PC. Until the answer, nothing outside the window is changed.
    fn setup(&mut self, ui: &mut Ui) {
        let Some(link) = self.s.setup else { return };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 104.0), Sense::hover());
        glass::panel(ui.painter(), r, 22.0, Glass { fill: alpha(Color32::from_rgb(16, 100, 165), 215), edge: Color32::WHITE, gain: 1.4, glow: Some((alpha(CYAN, 130), 24)) });
        // Bright, because it is easy to miss between the cards.
        ui.painter().rect_stroke(r, 22, Stroke::new(2.0_f32, CYAN), StrokeKind::Inside);
        let i = r.shrink2(vec2(16.0, 14.0));
        let b = Rect::from_min_size(pos2(i.right() - 84.0, i.top()), vec2(84.0, 34.0));
        clipped(ui, i.min, "Set up League Closer", semi(16.0), Color32::WHITE, b.left() - 12.0 - i.left());
        clipped(ui, pos2(i.left(), i.top() + 23.0), "Nothing is set up before you click Done.", reg(12.5), TEXT, b.left() - 12.0 - i.left());
        let (y, text) = (i.bottom() - 11.0, "Start with Windows");
        if check(ui, pos2(i.left(), y), Id::new("setup autostart"), self.set.autostart, text, text) { self.set.autostart = !self.set.autostart; }
        let (x, text) = (i.left() + check_width(ui, text) + 20.0, "Shortcut on the desktop");
        if !crate::STORE && check(ui, pos2(x, y), Id::new("setup shortcut"), link, text, text) { self.s.setup = Some(!link); }
        if Btn::new("setup done", "Done").say("Finish the setup").look(Look::Main).show(ui, b) {
            self.s.setup = None;
            self.set.asked = true;
            self.save();
            if crate::STORE {} else if link { crate::shortcut::check(); } else { crate::shortcut::skip(); }
            if !sys::autostart(self.set.autostart) { self.s.trouble = Some(NO_AUTOSTART); }
            ui.ctx().request_repaint();
        }
    }

    /// CPU, RAM and GPU of the whole PC.
    fn pc_cards(&mut self, ui: &mut Ui, v: &View, low: bool) {
        let gb = |b: u64| b as f64 / 1073741824.0;
        let t = self.temps.lock().unwrap().clone();
        let g = t.as_ref().and_then(|t| t.as_ref());
        // The driver gives no temperature: leave the card out. Until the first answer, keep its place.
        let has_temp = !matches!(t, Some(None));
        if low {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
            let n = if has_temp { 3.0 } else { 2.0 };
            let w = (r.width() - 8.0 * (n - 1.0)) / n;
            let at = |i: f32| Rect::from_min_size(pos2(r.left() + i * (w + 8.0), r.top()), vec2(w, 38.0));
            tile(ui, at(0.0), "CPU free", &v.pc_cpu.map_or("–".into(), |u| format!("{:.0}%", 100.0 - u)), TEXT);
            tile(ui, at(1.0), "RAM free", &v.pc.map_or("–".into(), |m| format!("{:.1} GB", gb(m.mem_free))), TEXT);
            if has_temp { tile(ui, at(2.0), "GPU", &g.map_or("–".into(), |g| format!("{:.0} °C", g.0)), heat(g.map(|g| g.0))); }
            return;
        }
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 88.0), Sense::hover());
        let w = (r.width() - 10.0) / 2.0;
        gauge(ui, Rect::from_min_size(r.min, vec2(w, 88.0)), "CPU available", &v.pc_cpu.map_or("–".into(), |u| format!("{:.0}%", 100.0 - u)), &v.pc_cpu.map_or(String::new(), |u| format!("{u:.0}% in use")), v.pc_cpu.unwrap_or(0.0) / 100.0, CPU);
        let m = v.pc.unwrap_or_default();
        let used = if m.mem_total > 0 { 1.0 - m.mem_free as f32 / m.mem_total as f32 } else { 0.0 };
        gauge(ui, Rect::from_min_size(pos2(r.right() - w, r.top()), vec2(w, 88.0)), "RAM available", &v.pc.map_or("–".into(), |m| format!("{:.1} GB", gb(m.mem_free))), &v.pc.map_or(String::new(), |m| format!("of {:.1} GB", gb(m.mem_total))), used, RAM);
        if has_temp {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
            temp_line(ui, r, &g.filter(|g| !g.1.is_empty()).map_or("GPU temperature".into(), |g| format!("GPU temperature  ·  {}", g.1)), g.map(|g| g.0));
        }
    }

    /// The drives, up to three next to each other, and a word when one is nearly full. The fullest ones when not all fit in `rows`.
    fn drives(&mut self, ui: &mut Ui, rows: usize) {
        let v = self.disks.lock().unwrap().clone();
        // Not as administrator, see `sys::open_storage`.
        let can_open = self.may_save;
        let w = ui.available_width();
        let n = (((w + GAP) / (200.0 + GAP)) as usize).clamp(1, 3).min(v.list.len().max(1));
        for (line, some) in disks::pick(&v.list, n * rows).chunks(n).enumerate() {
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
            let each = (w - GAP * (n - 1) as f32) / n as f32;
            for (k, d) in some.iter().enumerate() {
                let rect = Rect::from_min_size(pos2(r.left() + k as f32 * (each + GAP), r.top()), vec2(each, 40.0));
                let resp = ui.interact(rect, Id::new(("disk", line, k)), if can_open { Sense::click() } else { Sense::hover() });
                resp.widget_info(|| WidgetInfo::labeled(if can_open { WidgetType::Button } else { WidgetType::Label }, true, format!("Disk {}, {} free of {}.{}", d.letter, disks::size(d.free), disks::size(d.total), if can_open { " Show what takes up the space" } else { "" })));
                let lift = ui.ctx().animate_bool_with_time(resp.id, can_open && resp.hovered(), 0.12);
                disk_line(ui, rect, d, lift);
                if resp.has_focus() { ui.painter().rect_stroke(rect, 14, Stroke::new(2.0_f32, GOLD), StrokeKind::Inside); }
                if can_open && resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Shows in Windows what takes up the space").clicked() { tray::show_storage(); }
            }
        }
        self.flags.seen.store(v.note.is_some() && !self.flags.hidden.load(Relaxed) && !self.flags.background.load(Relaxed), Relaxed);
        if let Some(t) = &v.note { ui.add_space(6.0); Frame::new().inner_margin(Margin::symmetric(18, 0)).show(ui, |ui| ui.add(Label::new(RichText::new(t).font(reg(13.0)).color(low(v.level))).wrap())); }
        // Sets the numbers of the PC apart from the apps below.
        if rows > 0 { ui.add_space(8.0); }
    }

    fn card(&mut self, ui: &mut Ui, rect: Rect, i: usize, v: &View) {
        let a = &v.apps[i];
        // The card comes first, so the buttons lie on top of it and get their own clicks.
        let resp = ui.interact(rect, Id::new(("app", i)), Sense::click());
        let (state, dot) = status(a);
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Open {}, {state}", APPS[i].name)));
        let lift = ui.ctx().animate_bool_with_time(Id::new(("card", i)), ui.rect_contains_pointer(rect), 0.12);
        let c = accent(i);
        // The glow also shines through the card, so more of it makes the grey text hard to read.
        glass::panel(ui.painter(), rect, 22.0, Glass { glow: Some((alpha(c, 26 + (lift * 18.0) as u8), 18)), ..clear(lift) });
        if resp.has_focus() { ui.painter().rect_stroke(rect, 22, Stroke::new(2.0_f32, GOLD), StrokeKind::Inside); }
        if resp.hovered() { ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
        if resp.clicked() { self.open(ui.ctx(), Some(i)); }
        let inner = rect.shrink(14.0);
        let box_ = Rect::from_min_size(inner.min, vec2(44.0, 44.0));
        ui.painter().rect(box_, 14, Color32::from_black_alpha(110), Stroke::new(1.0_f32, alpha(c, 90)), StrokeKind::Inside);
        self.s.icons.paint(ui, i, box_.center());
        let x = box_.right() + 10.0;
        clipped(ui, pos2(x, box_.top() + 2.0), APPS[i].name, semi(15.0), TEXT, inner.right() - x);
        glass::light(ui.painter(), pos2(x + 4.0, box_.top() + 34.0), 3.5, dot);
        // A narrow card has no room for the number of processes.
        let w = inner.right() - x - 14.0;
        let short = if width(ui, &state, reg(12.5)) <= w { &state[..] } else { state.split("  ·  ").next().unwrap_or(&state) };
        clipped(ui, pos2(x + 14.0, box_.top() + 25.0), short, reg(12.5), MUTED, w);
        let line = |y: f32| Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 30.0));
        meter(ui, line(box_.bottom() + 12.0), "CPU", "", a.cpu, CPU);
        meter(ui, line(box_.bottom() + 50.0), "RAM", &mem(a.mem), share(a, v.pc), RAM);

        let asks = |w| self.s.confirm.showing() == Some(w);
        let (sure_close, sure_start, on) = (asks(What::Close(i)), asks(What::Restart(i)), !a.procs.is_empty());
        let half = vec2((inner.width() - 8.0) / 2.0, 32.0);
        let r = Rect::from_min_size(inner.max - half, half);
        if Btn::new(("close app", i), if sure_close { "Leave match?" } else { "Close" }).say(&format!("Close {}", APPS[i].name)).size(if sure_close { 12.0 } else { 13.0 }).look(if sure_close { Look::Red } else { Look::Danger }).enabled(on || a.restarting).show(ui, r) { self.close(i, a); }
        let r = Rect::from_min_size(pos2(inner.left(), inner.bottom() - half.y), half);
        let t = if sure_start { "Leave match?" } else if on { "Restart" } else { "Start" };
        if Btn::new(("start app", i), t).say(&format!("{} {}", if on { "Restart" } else { "Start" }, APPS[i].name)).size(if sure_start { 12.0 } else { 13.0 }).look(if sure_start { Look::Red } else { Look::Plain }).enabled(a.installed && !a.restarting).show(ui, r) { self.restart(i, a); }
    }

    fn cards(&mut self, ui: &mut Ui, v: &View) {
        ScrollArea::vertical().id_salt("cards").drag_to_scroll(false).auto_shrink([false; 2]).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 14.0);
            ui.spacing_mut().item_spacing.y = GAP;
            let w = ui.available_width();
            let n = columns(w, APPS.len());
            let each = (w - GAP * (n - 1) as f32) / n as f32;
            self.setup(ui);
            for line in 0..APPS.len().div_ceil(n) {
                let (r, _) = ui.allocate_exact_size(vec2(w, CARD.y), Sense::hover());
                if !ui.is_rect_visible(r) { continue; }
                for k in 0..n { let i = line * n + k; if i < APPS.len() { self.card(ui, Rect::from_min_size(pos2(r.left() + k as f32 * (each + GAP), r.top()), vec2(each, CARD.y)), i, v); } }
            }
            self.others(ui, v);
        });
    }

    /// The other open apps that use a lot. Columns line up with their title.
    fn others(&mut self, ui: &mut Ui, v: &View) {
        if v.others.is_empty() { return; }
        let (h, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let y = h.center().y + 3.0;
        ui.painter().text(pos2(h.left() + 4.0, y), Align2::LEFT_CENTER, "Other open apps", semi(14.0), TEXT);
        let (cpu, mem_) = (h.right() - 206.0, h.right() - 126.0);
        for (x, t) in [(cpu, "CPU"), (mem_, "RAM")] { ui.painter().text(pos2(x, y), Align2::RIGHT_CENTER, t, semi(12.5), MUTED); }
        ui.interact(Rect::from_min_max(pos2(h.left(), h.top()), pos2(mem_, h.bottom())), Id::new("others help"), Sense::hover()).on_hover_text("Apps with a window that use at least 100 MB of RAM or 1% of the CPU of this PC. Windows, Vanguard and other Riot games are never listed.");
        ui.spacing_mut().item_spacing.y = 6.0;
        for (n, r) in v.others.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
            if ui.is_rect_visible(rect) { self.other(ui, rect, n, r, (cpu, mem_)); }
        }
    }
    fn other(&mut self, ui: &mut Ui, rect: Rect, n: usize, r: &Row, (cpu, mem_): (f32, f32)) {
        let what = What::Force(key(&r.file));
        // Nothing can be asked without a window, or once it was asked and stayed.
        let force = r.state == Shut::Stays || !r.window;
        let sure = force && self.s.confirm.showing() == Some(what);
        glass::panel(ui.painter(), rect, 16.0, clear(0.0));
        let (sub, color) = match r.state {
            Shut::Asked => ("Closing…", GOLD),
            Shut::Stays if r.window => ("Still open, may ask to save", GOLD),
            Shut::Stays => ("Runs in the background", GOLD),
            Shut::Refused(sys::EndError::Denied) => ("Needs administrator", RED),
            Shut::Refused(_) => ("Could not be closed", RED),
            Shut::Open if !r.window => ("Runs in the background", MUTED),
            Shut::Open => ("", MUTED),
        };
        glass::light(ui.painter(), pos2(rect.left() + 18.0, rect.center().y), 4.0, if color == MUTED { BLUE } else { color });
        let count = count(r.count);
        let bw = if sure { 150.0 } else { 98.0 };
        let btn = Rect::from_min_size(pos2(rect.right() - 12.0 - bw, rect.center().y - 16.0), vec2(bw, 32.0));
        let (x, y) = (rect.left() + 34.0, rect.center().y);
        let w = cpu - 48.0 - x;
        clipped(ui, pos2(x, rect.top() + 7.0), &r.label, semi(14.0), TEXT, w);
        clipped(ui, pos2(x, rect.top() + 26.0), if sub.is_empty() { &count } else { sub }, reg(12.5), color, w);
        ui.painter().text(pos2(cpu, y), Align2::RIGHT_CENTER, r.cpu.map_or("–".into(), cpu_text), reg(13.5), TEXT);
        // The wider question covers this column for a moment.
        if !sure { ui.painter().text(pos2(mem_, y), Align2::RIGHT_CENTER, mem(r.mem), reg(13.5), TEXT); }
        let text = if r.state == Shut::Asked { "Closing" } else if sure { "Lose unsaved work?" } else if force { "Force close" } else { "Close" };
        // The button belongs to the app, so a list that moves under the mouse can never close another one.
        let b = Btn::new(("other", &*r.file), text).say(&format!("{text} {}", r.label)).size(13.0).look(if sure { Look::Red } else { Look::Danger }).enabled(r.state != Shut::Asked).anim(("other", n)).show(ui, btn);
        if b && self.s.confirm.click(what, force, Instant::now()) { let _ = self.tx.send(Cmd::Shut { file: r.file.clone(), force }); }
    }

    // ---- The page of one app ----

    fn page_head(&mut self, ui: &mut Ui, v: &View, i: usize, tiny: bool) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
        let y = r.center().y;
        if Btn::new("back", "‹").say("Back to all apps").size(20.0).show(ui, Rect::from_center_size(pos2(r.left() + 18.0, y), vec2(36.0, 36.0))) { self.open(ui.ctx(), None); }
        self.s.icons.paint(ui, i, pos2(r.left() + 65.0, y));
        let mut right = r.right();
        if APPS[i].freezes { let b = Rect::from_center_size(pos2(right - 46.0, y), vec2(92.0, 34.0)); self.history_button(ui, b); right -= 102.0; }
        let x = r.left() + 94.0;
        clipped(ui, pos2(x, r.top() - 1.0), APPS[i].name, semi(20.0), TEXT, right - x);
        let (s, dot) = status(&v.apps[i]);
        glass::light(ui.painter(), pos2(x + 4.0, r.top() + 34.0), 3.5, dot);
        clipped(ui, pos2(x + 15.0, r.top() + 25.0), &s, reg(12.5), MUTED, right - x - 15.0);
        if !tiny {
            ui.add_space(4.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
            glass::panel(ui.painter(), r, 20.0, clear(0.3));
            meters(ui, r.shrink2(vec2(18.0, 15.0)), &v.apps[i], v.pc);
            ui.add_space(4.0);
        }
        // Lives outside the scroll area, so it stays put while the list scrolls.
        let (h, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        let c = cols(h);
        ui.painter().text(pos2(c.name, h.center().y), Align2::LEFT_CENTER, "Process", semi(12.5), MUTED);
        for (x, t) in [(c.pid, "PID"), (c.cpu, "CPU"), (c.mem, "RAM"), (c.end - 16.0, "Action")] { ui.painter().text(pos2(x, h.center().y), Align2::RIGHT_CENTER, t, semi(12.5), MUTED); }
        ui.interact(Rect::from_center_size(pos2(c.cpu - 14.0, h.center().y), vec2(56.0, 24.0)), Id::new("cpuhelp"), Sense::hover()).on_hover_text("In this list, 100% = one full CPU core, so it can go above 100%. The bars above show the share of the whole PC.");
    }

    fn page_foot(&mut self, ui: &mut Ui, v: &View, i: usize, tiny: bool) {
        let a = &v.apps[i];
        // On the smallest screens a problem takes this place, so the list keeps its room.
        if !tiny || !(a.note.is_some() || a.procs.iter().any(|p| v.errors.contains_key(&p.pid))) {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), if tiny { 34.0 } else { 46.0 }), Sense::hover());
            glass::panel(ui.painter(), rect, if tiny { 16.0 } else { 18.0 }, clear(0.0));
            let (l, r) = (pos2(rect.left() + 36.0, rect.center().y), pos2(rect.right() - 16.0, rect.center().y));
            glass::light(ui.painter(), pos2(rect.left() + 20.0, rect.center().y), 4.5, if !APPS[i].vanguard { accent(i) } else if v.vanguard { GREEN } else { MUTED });
            if APPS[i].vanguard {
                ui.painter().text(l, Align2::LEFT_CENTER, if v.vanguard { "Vanguard is running" } else { "Vanguard is not running" }, semi(14.0), TEXT);
                ui.painter().text(r, Align2::RIGHT_CENTER, "Never closed by this app", reg(12.5), MUTED);
            } else { clipped(ui, l - vec2(0.0, 9.0), APPS[i].about, reg(13.0), MUTED, r.x - l.x); }
            ui.add_space(4.0);
        }
        self.problems(ui, v, Some(i));
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
        let w = (r.width() - 10.0) / 2.0;
        let sure = self.s.confirm.showing() == Some(What::Restart(i));
        let on = !a.procs.is_empty();
        let text = if a.restarting { "Restarting…" } else if sure { "Leave match? Click again" } else if on { "Restart" } else { "Start" };
        if Btn::new("restart", text).say(&format!("{text} {}", APPS[i].name)).size(15.0).look(if sure { Look::Red } else { Look::Plain }).enabled(a.installed && !a.restarting).show(ui, Rect::from_min_size(r.min, vec2(w, 48.0))) { self.restart(i, a); }
        let text = if self.s.confirm.showing() == Some(What::Close(i)) { "Leave match? Click again".into() } else { tray::shortcut().filter(|_| i == SHORTCUT).map_or("End all".into(), |k| format!("End all  ·  {k}")) };
        if Btn::new("all", &text).size(15.0).look(Look::Red).enabled(on || a.restarting).show(ui, Rect::from_min_size(pos2(r.right() - w, r.top()), vec2(w, 48.0))) { self.close(i, a); }
    }

    fn new_version(&mut self, ui: &mut Ui, tiny: bool, own: Own) {
        let status = self.update.lock().unwrap().clone();
        let (r, failed, busy) = match &status {
            update::Status::None => return self.check_row(ui, tiny, own, "", MUTED, false),
            update::Status::Checking => return self.check_row(ui, tiny, own, "Checking…", MUTED, true),
            update::Status::Newest(at) => return self.check_row(ui, tiny, own, &format!("Newest version, checked at {at}"), MUTED, false),
            update::Status::Silent => return self.check_row(ui, tiny, own, "The update server did not answer", RED, false),
            update::Status::Ready(r) => (r.version.clone(), None, false),
            update::Status::Loading(r) => (r.version.clone(), None, true),
            update::Status::Failed(r, why) => (r.version.clone(), Some(*why), false),
        };
        if let Some(why) = failed { ui.add(Label::new(RichText::new(why).font(reg(13.0)).color(RED)).wrap()); ui.add_space(4.0); }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        let text = if busy { format!("Updating to {r}…") } else { format!("Update to {r}") };
        if Btn::new("update", &text).size(14.5).look(Look::New).enabled(!busy).show(ui, rect) { update::install_now(&self.update, &self.ask); }
        ui.add_space(4.0);
        if !tiny { let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover()); uses(ui, r.left_top() + vec2(4.0, 1.0), own, r.width() - 8.0); }
    }
    /// Shown while there is nothing to install. The smallest screens have no room for it.
    fn check_row(&mut self, ui: &mut Ui, tiny: bool, own: Own, text: &str, color: Color32, busy: bool) {
        if tiny { return; }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let btn = Rect::from_min_size(pos2(rect.right() - 160.0, rect.top()), vec2(160.0, 32.0));
        let room = if crate::STORE { rect.width() - 8.0 } else { btn.left() - rect.left() - 14.0 };
        if !text.is_empty() { clipped(ui, pos2(rect.left() + 4.0, rect.top()), text, reg(12.5), color, room); }
        uses(ui, pos2(rect.left() + 4.0, rect.top() + if text.is_empty() { 8.0 } else { 17.0 }), own, room);
        if !crate::STORE && Btn::new("check updates", "Check for updates").size(13.0).enabled(!busy).show(ui, btn) { update::check_now(&self.update, &self.ask); }
    }
    /// Whatever went wrong, with a way out where there is one.
    fn problems(&mut self, ui: &mut Ui, v: &View, page: Option<usize>) {
        let mine = |i: usize| page.is_none_or(|p| p == i);
        if (page.is_none() && v.others.iter().any(|r| r.state == Shut::Refused(sys::EndError::Denied))) || v.apps.iter().enumerate().any(|(i, a)| mine(i) && a.procs.iter().any(|p| v.errors.get(&p.pid) == Some(&sys::EndError::Denied))) {
            // The rules of the Store do not allow more rights.
            if crate::STORE { ui.add(Label::new(RichText::new("Some run as administrator, so only you can close them, in their own window or in Task Manager").font(reg(13.0)).color(RED)).wrap()); ui.add_space(4.0); return self.more_problems(ui, v, page); }
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
            if Btn::new("admin", if page.is_none() { "Some need administrator. Restart as administrator" } else { "Restart as administrator" }).show(ui, r) && sys::relaunch_as_admin() { tray::quit(); }
            ui.add_space(4.0);
        }
        self.more_problems(ui, v, page);
    }
    fn more_problems(&mut self, ui: &mut Ui, v: &View, page: Option<usize>) {
        let mine = |i: usize| page.is_none_or(|p| p == i);
        // On the page of an app, the rows say it.
        for (i, a) in v.apps.iter().enumerate().filter(|_| page.is_none()) {
            if !a.closing && a.procs.iter().any(|p| matches!(v.errors.get(&p.pid), Some(sys::EndError::Failed(_)))) {
                ui.add(Label::new(RichText::new(format!("Some {} processes could not be closed. Open its card to see which.", APPS[i].name)).font(reg(13.0)).color(RED)).wrap());
                ui.add_space(4.0);
            }
        }
        #[cfg(all(windows, feature = "store"))]
        let startup = crate::store::trouble();
        #[cfg(not(all(windows, feature = "store")))]
        let startup = None;
        for n in v.apps.iter().enumerate().filter(|(i, _)| mine(*i)).filter_map(|(_, a)| a.note.as_deref()).chain(self.s.trouble.or(startup).filter(|_| page.is_none())) {
            ui.add(Label::new(RichText::new(n).font(reg(13.0)).color(RED)).wrap());
            ui.add_space(4.0);
        }
    }

    fn row(&mut self, ui: &mut Ui, n: usize, p: &sys::Raw, v: &View) {
        let (cpu, hung, err) = (v.cpu.get(&p.pid).copied(), v.hung.contains(&p.pid), v.errors.get(&p.pid).copied());
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::click());
        // Rows fade as they slide under the fixed header or the footer.
        let clip = ui.clip_rect();
        let seen = ((rect.bottom().min(clip.bottom()) - rect.top().max(clip.top())) / rect.height()).clamp(0.0, 1.0);
        if seen <= 0.0 { return; }
        let picked = self.s.selected == Some(p.pid);
        resp.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, picked, format!("Details for {} {}", p.name, p.pid)));
        if resp.clicked() { self.select(ui.ctx(), (!picked).then(|| (p.pid, p.path.clone()))); }
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let hot = ui.rect_contains_pointer(rect);
        let full = hung || cpu.is_some_and(|c| c >= usage::FULL);
        let c = cols(rect);
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect));
        row.multiply_opacity(seen);
        let ui = &mut row;
        // By place and not by process: egui keeps these forever, and processes come and go.
        let lift = ui.ctx().animate_bool_with_time(Id::new(("row", n)), hot, 0.12);
        glass::panel(ui.painter(), rect, 18.0, if full {
            Glass { fill: alpha(HOT, 82 + (lift * 16.0) as u8), edge: Color32::from_rgb(255, 150, 165), gain: 1.4, glow: Some((alpha(HOT, 120), 16)) }
        } else if picked { Glass { fill: alpha(Color32::from_rgb(40, 130, 200), 70 + (lift * 15.0) as u8), edge: Color32::from_rgb(190, 240, 255), gain: 1.5, glow: Some((alpha(CYAN, 95), 16)) } } else { clear(lift) });
        if picked || resp.has_focus() { ui.painter().rect_stroke(rect, 18, Stroke::new(1.5_f32, if full { Color32::WHITE } else { CYAN }), StrokeKind::Inside); }
        let dim = if full { Color32::from_rgb(255, 226, 231) } else { MUTED };
        glass::light(ui.painter(), pos2(rect.left() + 20.0, rect.center().y), 4.5, if p.risky { VIOLET } else if p.rank == 0 { accent(p.app) } else { BLUE });
        let confirming = self.s.confirm.showing() == Some(What::One(p.pid));
        let bw = if confirming { 108.0 } else { 68.0 };
        let btn = Rect::from_min_size(pos2(rect.right() - 14.0 - bw, rect.center().y - 17.0), vec2(bw, 34.0));
        let y = rect.center().y;
        // The wider confirm button covers the memory column for a moment.
        if !confirming { ui.painter().text(pos2(c.mem, y), Align2::RIGHT_CENTER, p.mem.map(mem).unwrap_or("–".into()), reg(13.5), dim); }
        ui.painter().text(pos2(c.cpu, y), Align2::RIGHT_CENTER, cpu.map(cpu_text).unwrap_or("–".into()), if full { semi(14.0) } else { reg(13.5) }, TEXT);
        ui.painter().text(pos2(c.pid, y), Align2::RIGHT_CENTER, p.pid, reg(13.5), dim);
        let w = c.pid - 50.0 - c.name;
        clipped(ui, pos2(c.name, rect.top() + 12.0), &p.label, semi(15.0), TEXT, w);
        let failed;
        let (sub, sc) = match err {
            Some(sys::EndError::Denied) => ("Needs administrator", if full { dim } else { RED }),
            Some(sys::EndError::Failed(c)) => { failed = format!("Failed (error {c})"); (&failed[..], RED) }
            None if hung => ("Not responding", dim),
            None => (&*p.name, dim),
        };
        clipped(ui, pos2(c.name, rect.top() + 34.0), sub, reg(12.5), sc, w);
        let busy = self.s.pending.contains_key(&p.pid);
        let text = if busy { "Ending" } else if confirming { "Leave match?" } else { "End" };
        // The button belongs to the process, so a list that moves under the mouse can never end another one.
        let b = Btn::new(("end", p.pid), text).say(&format!("End {} {}", p.name, p.pid)).look(if confirming { Look::Red } else { Look::Danger }).enabled(!busy).anim(("end", n)).show(ui, btn);
        if b && self.s.confirm.click(What::One(p.pid), p.risky, Instant::now()) {
            self.s.pending.insert(p.pid, Instant::now());
            let _ = self.tx.send(Cmd::End { pid: p.pid, start: p.times.map(|t| t.0), sure: p.risky });
        }
    }

    fn rows(&mut self, ui: &mut Ui, v: &View, i: usize) {
        let list = &v.apps[i].procs;
        if list.is_empty() {
            if v.loaded { ui.centered_and_justified(|ui| ui.label(RichText::new(format!("All clear.\n{} processes appear here when it is running.", APPS[i].name)).font(reg(14.5)).color(MUTED))); }
            return;
        }
        ScrollArea::vertical().id_salt(("rows", i)).drag_to_scroll(false).auto_shrink([false; 2]).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 14.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            for (n, p) in list.iter().enumerate() { self.row(ui, n, p, v); }
        });
    }
}

impl eframe::App for App {
    fn clear_color(&self, _: &Visuals) -> [f32; 4] { BG.to_normalized_gamma_f32() }
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        // With vsync, the graphics driver waits for the screen by keeping a whole core busy, for as long as the mouse
        // moves over the window. So vsync is off, and the app sleeps here to stay at 60 frames a second.
        std::thread::sleep(FRAME.saturating_sub(self.s.painted.elapsed()));
        self.s.painted = Instant::now();
        let v = self.shared.view();
        if ctx.input(|i| i.viewport().close_requested()) {
            // X hides to the tray; Quit in the tray menu is what ends the app.
            if tray::hide() { ctx.send_viewport_cmd(ViewportCommand::CancelClose); self.s.confirm.clear(); self.s.pending.clear(); } else { tray::quit(); }
        }
        let min = ctx.input(|i| i.viewport().minimized).unwrap_or(false) || tray::hidden();
        let back = !ctx.input(|i| i.focused);
        let (was_min, was_back) = (self.flags.hidden.swap(min, Relaxed), self.flags.background.swap(back, Relaxed));
        self.flags.seen.store(false, Relaxed); // `drives` sets it
        if was_min && !min { self.drives.unpark(); }
        if (was_min && !min) || (was_back && !back) {
            // It may have been switched in Windows meanwhile.
            #[cfg(all(windows, feature = "store"))]
            crate::store::look();
            self.blocked = sys::autostart_blocked();
            let _ = self.tx.send(Cmd::Wake);
            self.s.looked = false;
        }
        if !min && !self.s.looked { self.s.looked = true; let _ = self.ask.send(update::Ask::Look); }
        // Hidden, this only runs so that eframe settles. Without content nothing can ask for another redraw, which would
        // keep a core busy (see `tray::settle`). The frame that handles X still draws, or the window would go blank first.
        if was_min && tray::hidden() { return; }
        // Back to the dashboard. While a side panel is open, Esc closes that instead.
        if self.s.page.is_some() && ctx.input(|i| i.pointer.button_clicked(PointerButton::Extra1) || (i.key_pressed(Key::Escape) && self.s.selected.is_none() && !self.s.history)) { self.open(ctx, None); }
        self.widen(ctx);
        let screen = ctx.screen_rect();
        if self.s.backdrop.as_ref().is_none_or(|(r, _)| *r != screen) { self.s.backdrop = Some((screen, glass::aurora(screen))); }
        if let Some((_, m)) = &self.s.backdrop { ctx.layer_painter(LayerId::background()).add(Shape::mesh(m.clone())); }
        self.s.pending.retain(|pid, t| t.elapsed() < Duration::from_millis(1500) && !v.errors.contains_key(pid));
        if let Some(what) = self.shared.ask() { self.s.confirm.arm(what, Instant::now()); self.s.pending.clear(); }
        self.s.confirm.expire(Instant::now());
        if self.s.confirm.showing().is_some() || !self.s.pending.is_empty() { ctx.request_repaint_after(Duration::from_millis(200)); }
        // Small screens with large scaling: keep room for the list and the buttons.
        let (low, tiny) = (screen.height() < 620.0, screen.height() < 390.0);
        let bare = || Frame::new().fill(Color32::TRANSPARENT);

        if self.s.selected.is_some() || self.s.history {
            if screen.width() - (PANE - 20.0) < LIST {
                CentralPanel::default().frame(bare().inner_margin(20)).show(ctx, |ui| if self.s.history { self.past(ui) } else { self.pane(ui) });
                return;
            }
            SidePanel::right("pane").resizable(false).exact_width(PANE - 20.0).frame(Frame::new().outer_margin(Margin { left: 0, right: 0, top: 20, bottom: 20 })).show_separator_line(false).show(ctx, |ui| if self.s.history { self.past(ui) } else { self.pane(ui) });
        }
        let page = self.s.page;
        TopBottomPanel::top("head").frame(bare().inner_margin(Margin { left: 20, right: 20, top: if low { 12 } else { 20 }, bottom: 6 })).show_separator_line(false).show(ctx, |ui| match page {
            None => { self.home_head(ui, &v); if !tiny { ui.add_space(10.0); self.pc_cards(ui, &v, low); self.drives(ui, match screen.height() { h if h < 500.0 => 0, h if h < 760.0 => 1, _ => 2 }); } }
            Some(i) => self.page_head(ui, &v, i, tiny),
        });
        TopBottomPanel::bottom("foot").frame(bare().inner_margin(Margin { left: 20, right: 20, top: if page.is_some() { 10 } else if tiny { 0 } else { 8 }, bottom: if low { 12 } else { 20 } })).show_separator_line(false).show(ctx, |ui| match page {
            None => { ui.set_width(ui.available_width()); self.problems(ui, &v, None); self.new_version(ui, tiny, v.own); }
            Some(i) => self.page_foot(ui, &v, i, tiny),
        });
        CentralPanel::default().frame(bare().inner_margin(Margin { left: 20, right: 6, top: if page.is_some() { 0 } else { 2 }, bottom: 0 })).show(ctx, |ui| match page { None => self.cards(ui, &v), Some(i) => self.rows(ui, &v, i) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn more_columns_when_wider() {
        // The window minus 40 for the margins and the scroll bar: smallest, default and wider ones.
        for (window, n) in [(500.0, 2), (600.0, 2), (800.0, 2), (810.0, 3), (1070.0, 4), (1920.0, 7)] { assert_eq!(columns(window - 40.0, 12), n, "{window}"); }
        assert_eq!(columns(1880.0, 2), 2, "no empty columns");
        assert_eq!(columns(460.0, 1), 1);
    }
}
