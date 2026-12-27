//! The two side panels: the freeze history and the details of one process.
use crate::glass::{self, alpha, Glass};
use crate::guard::What;
use crate::ui::App;
use crate::widgets::*;
use crate::{detail, rules};
use eframe::egui::*;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

impl App {
    pub fn past(&mut self, ui: &mut Ui) {
        let mut area = ui.max_rect();
        area.max.x = ui.ctx().screen_rect().right() - 20.0;
        glass::panel(ui.painter(), area, 24.0, Glass { fill: Color32::from_black_alpha(70), edge: Color32::WHITE, gain: 1.0, glow: Some((Color32::from_black_alpha(80), 20)) });
        let mut ui = ui.new_child(UiBuilder::new().max_rect(area.shrink(18.0)));
        let ui = &mut ui;
        let top = ui.max_rect();
        let x = Rect::from_min_size(pos2(top.right() - 32.0, top.top()), vec2(32.0, 32.0));
        if Btn::new("close", "×").say("Close history").size(18.0).show(ui, x) || ui.input(|i| i.key_pressed(Key::Escape)) { self.side(ui.ctx(), None, false); return; }
        let log = self.log.clone();
        let mut log = log.lock().unwrap();
        clipped(ui, top.min, "Freeze history", semi(19.0), TEXT, top.width() - 44.0);
        clipped(ui, top.min + vec2(0.0, 26.0), if log.saves { "Every time a League window stopped responding" } else { "Running as administrator: changes are not saved" }, reg(12.5), MUTED, top.width() - 44.0);
        ui.add_space(54.0);
        if log.list.is_empty() { ui.add(Label::new(RichText::new("No freezes recorded yet. They are saved here while League Closer is running, also from the tray.").font(reg(13.0)).color(MUTED)).wrap()); return; }
        if self.s.copied.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) { self.s.copied = None; }
        if self.s.copied.is_some() { ui.ctx().request_repaint_after(Duration::from_millis(300)); }
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        let copied = |id: u64, s: &Self| s.s.copied.is_some() && s.s.copied_id == id;
        let (a, b) = (Rect::from_min_size(r.min, vec2(r.width() - 98.0, 38.0)), Rect::from_min_size(pos2(r.right() - 90.0, r.top()), vec2(90.0, 38.0)));
        if Btn::new("copyall", if copied(0, self) { "Copied" } else { "Copy history" }).say("Copy history").show(ui, a) { ui.ctx().copy_text(log.text()); self.s.copied = Some(Instant::now()); self.s.copied_id = 0; }
        let sure = self.s.confirm.showing() == Some(What::History);
        if Btn::new("clear", if sure { "Sure?" } else { "Clear" }).say("Clear history").look(if sure { Look::Red } else { Look::Danger }).enabled(log.saves).show(ui, b) && self.s.confirm.click(What::History, true, Instant::now()) { log.clear(); return; }
        ui.add_space(8.0);
        ScrollArea::vertical().id_salt("past").drag_to_scroll(false).auto_shrink([false; 2]).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 10.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            for (n, e) in log.list.iter().enumerate() {
                let live = e.outcome.is_empty();
                let slot = ui.painter().add(Shape::Noop);
                let r = Frame::new().inner_margin(Margin::symmetric(14, 11)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(RichText::new(rules::any_label(&e.name)).font(semi(14.0)).color(TEXT));
                    ui.label(RichText::new(format!("{}  ·  {}", e.when, if live { "Still frozen" } else { &e.outcome })).font(reg(12.5)).color(if live { RED } else { MUTED }));
                    ui.add(Label::new(RichText::new(if e.cause.is_empty() { "Reading the cause…" } else { &e.cause }).font(reg(13.0)).color(Color32::from_rgb(214, 221, 240))).wrap());
                }).response.rect;
                ui.painter().set(slot, Shape::rect_filled(r, 16, if live { alpha(HOT, 60) } else { Color32::from_white_alpha(8) }));
                ui.painter().rect_stroke(r, 16, Stroke::new(1.0_f32, if live { alpha(HOT, 130) } else { Color32::from_white_alpha(40) }), StrokeKind::Inside);
                if !e.report.is_empty() {
                    let b = Rect::from_min_size(pos2(r.right() - 78.0, r.top() + 6.0), vec2(68.0, 21.0));
                    if Btn::new(("rep", e.id), if copied(e.id, self) { "Copied" } else { "Report" }).say("Copy full report").size(12.0).anim(("rep", n)).show(ui, b) { ui.ctx().copy_text(e.report.clone()); self.s.copied = Some(Instant::now()); self.s.copied_id = e.id; }
                }
            }
        });
    }

    pub fn pane(&mut self, ui: &mut Ui) {
        let d = self.detail.lock().unwrap().clone().filter(|d| Some(d.pid) == self.s.selected);
        let mut area = ui.max_rect();
        area.max.x = ui.ctx().screen_rect().right() - 20.0;
        glass::panel(ui.painter(), area, 24.0, Glass { fill: Color32::from_black_alpha(70), edge: Color32::WHITE, gain: 1.0, glow: Some((Color32::from_black_alpha(80), 20)) });
        let mut ui = ui.new_child(UiBuilder::new().max_rect(area.shrink2(vec2(18.0, 18.0))));
        let ui = &mut ui;
        let top = ui.max_rect();
        let x = Rect::from_min_size(pos2(top.right() - 32.0, top.top()), vec2(32.0, 32.0));
        if Btn::new("close", "×").say("Close details").size(18.0).show(ui, x) || ui.input(|i| i.key_pressed(Key::Escape)) { self.select(ui.ctx(), None); return; }
        let Some(d) = d else { ui.label(RichText::new(if self.gone.load(Relaxed) == self.s.selected.unwrap_or(0) { "This process has ended" } else { "Checking…" }).font(semi(19.0)).color(TEXT)); return };
        clipped(ui, top.min, &rules::any_label(&d.p.name), semi(19.0), TEXT, top.width() - 44.0);
        clipped(ui, top.min + vec2(0.0, 26.0), &format!("{}  ·  PID {}", d.p.name, d.pid), reg(12.5), MUTED, top.width() - 44.0);
        ui.add_space(54.0);
        if self.s.copied.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) { self.s.copied = None; }
        if self.s.copied.is_some() { ui.ctx().request_repaint_after(Duration::from_millis(300)); }
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        if Btn::new("copy", if self.s.copied.is_some() { "Copied" } else { "Copy full report" }).say("Copy full report").show(ui, r) { ui.ctx().copy_text(d.report()); self.s.copied = Some(Instant::now()); }
        ui.add_space(8.0);
        ScrollArea::vertical().drag_to_scroll(false).id_salt("pane").auto_shrink([false; 2]).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 10.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            let head = |ui: &mut Ui, t: &str| { ui.add_space(8.0); ui.label(RichText::new(t).font(semi(13.5)).color(TEXT)); };
            if d.ended { ui.label(RichText::new("This process has ended. Showing the last data.").font(reg(13.0)).color(GOLD)); }
            for f in &d.findings {
                let (c, a) = match f.level { detail::Level::Bad => (HOT, 60), detail::Level::Warn => (GOLD, 26), detail::Level::Ok => (GREEN, 26) };
                let slot = ui.painter().add(Shape::Noop);
                let r = Frame::new().inner_margin(Margin::symmetric(14, 11)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(RichText::new(&f.title).font(semi(14.0)).color(TEXT));
                    ui.add(Label::new(RichText::new(&f.text).font(reg(13.0)).color(Color32::from_rgb(214, 221, 240))).wrap());
                }).response.rect;
                ui.painter().set(slot, Shape::rect_filled(r, 16, alpha(c, a)));
                ui.painter().rect_stroke(r, 16, Stroke::new(1.0_f32, alpha(c, 130)), StrokeKind::Inside);
            }
            head(ui, "Details");
            for (k, v) in d.facts() {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, k, reg(13.0), MUTED);
                ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, v, reg(13.0), TEXT);
            }
            head(ui, "What it is waiting on");
            let note = |ui: &mut Ui, t: String| { ui.add(Label::new(RichText::new(t).font(reg(13.0)).color(MUTED)).wrap()); };
            if let Some(n) = d.chains.skipped { note(ui, n.into()); }
            else if d.chains.list.is_empty() { note(ui, "No blocked threads that Windows can trace.".into()); }
            for c in d.chains.list.iter().take(6) { note(ui, format!("{}  ({})", c.steps.join(" → "), detail::secs(c.wait_ms))); }
            if d.chains.list.len() > 6 { note(ui, format!("{} more in the report", d.chains.list.len() - 6)); }
            if d.chains.denied > 0 { note(ui, format!("{} threads could not be checked without administrator rights.", d.chains.denied)); }
            head(ui, "Busiest threads");
            for t in d.threads.iter().take(12) {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, t.tid, reg(12.5), TEXT);
                clipped(ui, pos2(r.left() + 58.0, r.top() + 1.0), &format!("{}{}", if t.ui { "UI thread. " } else { "" }, t.state), reg(12.5), MUTED, r.width() - 106.0);
                let c = t.cpu.unwrap_or(0.0);
                ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, t.cpu.map(cpu_text).unwrap_or("–".into()), reg(12.5), if c >= 90.0 { RED } else { TEXT });
            }
            if d.threads.len() > 12 { note(ui, format!("{} more in the report", d.threads.len() - 12)); }
        });
    }

}
