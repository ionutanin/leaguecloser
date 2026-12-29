//! Colors, fonts and small parts that every page uses.
use crate::apps::{APPS, N};
use crate::disks::{self, Disk, Level};
use crate::glass::{self, alpha, Glass};
use crate::icons;
use eframe::egui::*;

pub const BG: Color32 = Color32::from_rgb(9, 11, 24);
pub const TEXT: Color32 = Color32::from_rgb(244, 246, 255);
pub const MUTED: Color32 = Color32::from_rgb(205, 213, 234);
pub const GOLD: Color32 = Color32::from_rgb(255, 205, 110);
pub const BLUE: Color32 = Color32::from_rgb(110, 175, 255);
pub const VIOLET: Color32 = Color32::from_rgb(200, 150, 255);
pub const RED: Color32 = Color32::from_rgb(255, 150, 160);
pub const HOT: Color32 = Color32::from_rgb(255, 50, 80);
pub const GREEN: Color32 = Color32::from_rgb(90, 235, 165);
pub const CYAN: Color32 = Color32::from_rgb(70, 215, 255);
pub const CPU: (Color32, Color32) = (Color32::from_rgb(110, 120, 255), CYAN);
pub const RAM: (Color32, Color32) = (Color32::from_rgb(170, 100, 255), Color32::from_rgb(255, 120, 220));

pub fn semi(size: f32) -> FontId { FontId::new(size, FontFamily::Name("semi".into())) }
pub fn reg(size: f32) -> FontId { FontId::proportional(size) }
pub fn mem(b: u64) -> String { let m = b as f64 / 1048576.0; if m >= 1000.0 { format!("{:.1} GB", m / 1024.0) } else { format!("{m:.0} MB") } }
/// Rust adds up nothing to -0.0 and would show the minus. Adding 0.0 makes it a plain zero.
pub fn cpu_text(c: f32) -> String { let c = c + 0.0; if c > 0.0 && c < 1.0 { "<1%".into() } else { format!("{c:.0}%") } }
/// A share of the whole PC, where small numbers matter too.
pub fn share_text(c: f32) -> String { let c = c + 0.0; if c > 0.0 && c < 0.1 { "<0.1%".into() } else if c >= 99.95 { "100%".into() } else { format!("{c:.1}%") } }
pub fn count(n: usize) -> String { if n == 1 { "1 process".into() } else { format!("{n} processes") } }
pub fn accent(app: usize) -> Color32 { let [r, g, b] = APPS[app].color; Color32::from_rgb(r, g, b) }

/// Neutral glass; `lift` runs from 0 (rest) to 1 (hovered).
pub fn clear(lift: f32) -> Glass { Glass { fill: Color32::from_white_alpha(5 + (lift * 6.0) as u8), edge: Color32::WHITE, gain: 0.85 + lift * 0.3, glow: Some((Color32::from_black_alpha(70), 14)) } }

pub fn clipped(ui: &Ui, pos: Pos2, text: &str, font: FontId, color: Color32, width: f32) {
    let mut job = text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = text::TextWrapping::truncate_at_width(width);
    let g = ui.fonts(|f| f.layout_job(job));
    ui.painter().galley(pos, g, color);
}
pub fn width(ui: &Ui, text: &str, font: FontId) -> f32 { ui.painter().layout_no_wrap(text.into(), font, TEXT).size().x }

#[derive(Clone, Copy, PartialEq)]
pub enum Look { Plain, /** Turns red under the mouse. */ Danger, /** Always red. */ Red, /** Something new. */ New, /** The one thing to click now. */ Main }
pub struct Btn<'a> { id: Id, text: &'a str, a11y: &'a str, size: f32, look: Look, enabled: bool, anim: Id }
impl<'a> Btn<'a> {
    pub fn new(id: impl std::hash::Hash, text: &'a str) -> Self { let id = Id::new(id); Btn { id, text, a11y: text, size: 13.5, look: Look::Plain, enabled: true, anim: id } }
    /// What a screen reader says.
    pub fn say(mut self, t: &'a str) -> Self { self.a11y = t; self }
    pub fn size(mut self, s: f32) -> Self { self.size = s; self }
    pub fn look(mut self, l: Look) -> Self { self.look = l; self }
    pub fn enabled(mut self, on: bool) -> Self { self.enabled = on; self }
    /// egui never forgets an animation. For things that come and go, such as processes, use the place in the list.
    pub fn anim(mut self, id: impl std::hash::Hash) -> Self { self.anim = Id::new(id); self }
    /// True when clicked.
    pub fn show(self, ui: &mut Ui, rect: Rect) -> bool {
        let on = self.enabled;
        // Takes the click even when off, or it would land on the card or row underneath.
        let r = ui.interact(rect, self.id, Sense::click());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, self.a11y));
        let pressed = on && r.is_pointer_button_down_on();
        let hot = on && (r.hovered() || pressed);
        let h = ui.ctx().animate_bool_with_time(self.anim, hot, 0.12);
        let red = Color32::from_rgb(235, 38, 72);
        let g = match (on, self.look) {
            (false, _) => Glass { fill: Color32::from_white_alpha(8), edge: Color32::WHITE, gain: 0.5, glow: None },
            (true, Look::Red) => Glass { fill: alpha(red, if pressed { 240 } else { 185 + (h * 40.0) as u8 }), edge: Color32::from_rgb(255, 215, 222), gain: 1.5 + h * 0.4, glow: Some((alpha(HOT, 105 + (h * 85.0) as u8), 22)) },
            (true, Look::New) => Glass { fill: alpha(Color32::from_rgb(20, 105, 170), if pressed { 240 } else { 170 + (h * 40.0) as u8 }), edge: Color32::from_rgb(200, 240, 255), gain: 1.4 + h * 0.4, glow: Some((alpha(CYAN, 60 + (h * 60.0) as u8), 18)) },
            (true, Look::Main) => Glass { fill: if pressed { Color32::from_rgb(40, 180, 225) } else { CYAN.lerp_to_gamma(Color32::WHITE, h * 0.35) }, edge: Color32::WHITE, gain: 1.4, glow: Some((alpha(CYAN, 110 + (h * 60.0) as u8), 18)) },
            (true, Look::Plain) => Glass { fill: Color32::from_white_alpha(10 + (h * if pressed { 16.0 } else { 9.0 }) as u8), edge: Color32::WHITE, gain: 1.1 + h * 0.5, glow: (h > 0.0).then(|| (alpha(CYAN, (h * 80.0) as u8), 14)) },
            (true, Look::Danger) if h > 0.0 => Glass { fill: alpha(red, 28 + (h * if pressed { 210.0 } else { 160.0 }) as u8), edge: Color32::from_rgb(255, 225, 230), gain: 1.2, glow: Some((alpha(HOT, (h * 130.0) as u8), 14)) },
            (true, Look::Danger) => Glass { fill: Color32::from_white_alpha(10), edge: Color32::WHITE, gain: 1.1, glow: None },
        };
        let round = rect.height() / 2.0;
        glass::panel(ui.painter(), rect, round, g);
        if r.has_focus() { ui.painter().rect_stroke(rect.expand(3.0), round as u8 + 3, Stroke::new(2.0_f32, GOLD), StrokeKind::Inside); }
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, self.text, semi(self.size), if !on { MUTED } else if self.look == Look::Main { BG } else { Color32::WHITE });
        if hot { ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
        on && r.clicked()
    }
}

pub fn check_width(ui: &Ui, text: &str) -> f32 { width(ui, text, reg(13.5)) + 26.0 }
/// `at` is the middle of the left side. `text` is what fits, `full` is for screen readers.
pub fn check(ui: &mut Ui, at: Pos2, id: Id, on: bool, text: &str, full: &str) -> bool {
    let g = ui.painter().layout_no_wrap(text.into(), reg(13.5), TEXT);
    let rect = Rect::from_min_max(pos2(at.x, at.y - 12.0), pos2(at.x + g.size().x + 26.0, at.y + 12.0));
    let r = ui.interact(rect, id, Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, full));
    let b = Rect::from_center_size(pos2(rect.left() + 9.0, at.y), vec2(18.0, 18.0));
    let p = ui.painter();
    p.rect(b, 5, if on { CYAN } else { Color32::from_black_alpha(90) }, Stroke::new(1.5_f32, if on { CYAN } else if r.hovered() { TEXT } else { MUTED }), StrokeKind::Inside);
    if on { p.add(Shape::line(vec![b.min + vec2(4.5, 9.5), b.min + vec2(7.8, 12.8), b.min + vec2(13.5, 5.8)], Stroke::new(2.2_f32, BG))); }
    p.galley(pos2(b.right() + 8.0, at.y - g.size().y / 2.0), g, TEXT);
    if r.has_focus() { p.rect_stroke(rect.expand2(vec2(6.0, 0.0)), 8, Stroke::new(2.0_f32, GOLD), StrokeKind::Inside); }
    if r.hovered() { ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
    r.clicked()
}

pub fn heat(t: Option<f32>) -> Color32 { match t { Some(t) if t >= 85.0 => RED, Some(t) if t >= 75.0 => GOLD, _ => TEXT } }
/// Progress bars turn red when nearly full.
fn fill(used: f32, colors: (Color32, Color32)) -> (Color32, Color32) { if used >= 0.9 { (Color32::from_rgb(255, 120, 90), HOT) } else { colors } }

/// Small stand-in for the gauges and the GPU card on low windows.
pub fn tile(ui: &Ui, rect: Rect, title: &str, value: &str, color: Color32) {
    glass::panel(ui.painter(), rect, 16.0, clear(0.3));
    ui.painter().text(pos2(rect.left() + 14.0, rect.center().y), Align2::LEFT_CENTER, title, reg(12.5), MUTED);
    ui.painter().text(pos2(rect.right() - 14.0, rect.center().y), Align2::RIGHT_CENTER, value, semi(15.0), color);
}
/// One line without a box, so only the apps below look like cards. In line with the text of the gauges.
pub fn temp_line(ui: &Ui, rect: Rect, title: &str, t: Option<f32>) {
    let (l, r) = (pos2(rect.left() + 18.0, rect.center().y), pos2(rect.right() - 18.0, rect.center().y));
    ui.painter().text(l, Align2::LEFT_CENTER, title, reg(12.5), MUTED);
    match t { Some(t) => ui.painter().text(r, Align2::RIGHT_CENTER, format!("{t:.0} °C"), semi(18.0), heat(Some(t))), None => ui.painter().text(r, Align2::RIGHT_CENTER, "–", reg(12.5), MUTED) };
}
pub fn low(l: Level) -> Color32 { match l { Level::Fine => TEXT, Level::Low => GOLD, Level::Full => RED } }
/// One drive without a box, 40 points high. Lights up under the mouse.
pub fn disk_line(ui: &Ui, rect: Rect, d: &Disk, lift: f32) {
    let p = ui.painter();
    if lift > 0.0 { p.rect_filled(rect, 14, Color32::from_white_alpha((lift * 16.0) as u8)); }
    let r = rect.shrink2(vec2(18.0, 5.0));
    p.text(r.left_top() + vec2(0.0, 2.0), Align2::LEFT_TOP, format!("Disk {}:", d.letter), reg(12.5), MUTED);
    let of = format!("of {}", disks::size(d.total));
    let right = if rect.width() < 230.0 { r.right() } else { p.text(r.right_top() + vec2(0.0, 2.0), Align2::RIGHT_TOP, of, reg(12.5), MUTED).left() - 6.0 };
    p.text(pos2(right, r.top()), Align2::RIGHT_TOP, format!("{} free", disks::size(d.free)), semi(14.0), low(d.level()));
    let (a, b) = match d.level() { Level::Fine => (Color32::from_rgb(60, 200, 150), CYAN), Level::Low => (Color32::from_rgb(255, 160, 70), GOLD), Level::Full => (Color32::from_rgb(255, 120, 90), HOT) };
    glass::bar(p, Rect::from_min_max(pos2(r.left(), r.bottom() - 6.0), r.right_bottom()), d.used(), a, b);
}
pub fn gauge(ui: &Ui, rect: Rect, title: &str, value: &str, note: &str, used: f32, colors: (Color32, Color32)) {
    let p = ui.painter();
    glass::panel(p, rect, 20.0, clear(0.3));
    let r = rect.shrink2(vec2(18.0, 14.0));
    p.text(r.left_top(), Align2::LEFT_TOP, title, reg(12.5), MUTED);
    p.text(pos2(r.left(), r.top() + 18.0), Align2::LEFT_TOP, value, semi(22.0), TEXT);
    p.text(pos2(r.right(), r.top() + 26.0), Align2::RIGHT_TOP, note, reg(12.5), MUTED);
    let (a, b) = fill(used, colors);
    glass::bar(p, Rect::from_min_max(pos2(r.left(), r.bottom() - 6.0), r.right_bottom()), used, a, b);
}
/// One line with a name, an amount and a percentage, and its bar below. 30 points high.
pub fn meter(ui: &Ui, rect: Rect, title: &str, amount: &str, percent: Option<f32>, colors: (Color32, Color32)) {
    let p = ui.painter();
    p.text(rect.left_top(), Align2::LEFT_TOP, title, reg(12.5), MUTED);
    let t = p.text(rect.right_top() - vec2(0.0, 1.0), Align2::RIGHT_TOP, percent.map_or("–".into(), share_text), semi(13.5), TEXT);
    p.text(pos2(t.left() - 10.0, rect.top()), Align2::RIGHT_TOP, amount, reg(12.5), MUTED);
    let used = percent.unwrap_or(0.0) / 100.0;
    let (a, b) = fill(used, colors);
    glass::bar(p, Rect::from_min_size(pos2(rect.left(), rect.top() + 23.0), vec2(rect.width(), 6.0)), used, a, b);
}

/// The app icons, drawn for the scaling of the screen the window is on.
#[derive(Default)]
pub struct Icons { scale: f32, tex: Vec<TextureHandle> }
impl Icons {
    pub const SIZE: f32 = 34.0;
    pub fn paint(&mut self, ui: &Ui, app: usize, center: Pos2) {
        // The Store only takes pictures we made or may use, and logos belong to their owners.
        if crate::STORE { ui.painter().text(center, Align2::CENTER_CENTER, &APPS[app].name[..1], semi(24.0), accent(app)); return; }
        let scale = ui.ctx().pixels_per_point();
        if self.scale != scale || self.tex.len() != N {
            self.scale = scale;
            // Replacing the handles frees the old pictures on the graphics card.
            self.tex = APPS.iter().map(|a| ui.ctx().load_texture(a.name, icons::render(a.icon, (Self::SIZE * scale).round() as usize, a.color), TextureOptions::LINEAR)).collect();
        }
        // On whole pixels, so it stays sharp.
        let at = center - Vec2::splat(Self::SIZE / 2.0);
        let r = Rect::from_min_size(pos2((at.x * scale).round() / scale, (at.y * scale).round() / scale), self.tex[app].size_vec2() / scale);
        ui.painter().image(self.tex[app].id(), r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn percentages() {
        let nothing: f32 = [0.0_f32; 0].iter().sum();
        for (c, share, cpu) in [(nothing, "0.0%", "0%"), (0.0, "0.0%", "0%"), (0.05, "<0.1%", "<1%"), (3.42, "3.4%", "3%"), (100.0, "100%", "100%")] { assert_eq!((share_text(c).as_str(), cpu_text(c).as_str()), (share, cpu), "{c}"); }
    }
}
