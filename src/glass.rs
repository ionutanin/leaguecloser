//! Glass panels, glows and the aurora backdrop. Everything is plain vertex-coloured
//! geometry: no blur passes, no textures and no continuous animation.
use eframe::egui::{epaint::{Mesh, Shadow}, *};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

pub fn alpha(c: Color32, a: u8) -> Color32 { c.gamma_multiply(a as f32 / 255.0) }

/// Soft radial light with a smooth falloff.
pub fn blob(m: &mut Mesh, at: Pos2, rx: f32, ry: f32, color: Color32, strength: f32, seg: u32, rings: u32) {
    let base = m.vertices.len() as u32;
    m.colored_vertex(at, alpha(color, (255.0 * strength) as u8));
    for r in 1..=rings {
        let t = r as f32 / rings as f32;
        let f = (1.0 - t * t).powi(2) * strength;
        for s in 0..seg {
            let a = s as f32 / seg as f32 * TAU;
            m.colored_vertex(pos2(at.x + a.cos() * rx * t, at.y + a.sin() * ry * t), alpha(color, (255.0 * f) as u8));
            let n = (s + 1) % seg;
            let cur = base + 1 + (r - 1) * seg;
            if r == 1 { m.add_triangle(base, cur + s, cur + n); }
            else { let p = cur - seg; m.add_triangle(p + s, cur + s, cur + n); m.add_triangle(p + s, cur + n, p + n); }
        }
    }
}

/// Backdrop; built once per window size.
pub fn aurora(r: Rect) -> Arc<Mesh> {
    let mut m = Mesh::default();
    let (w, h) = (r.width(), r.height());
    m.add_colored_rect(r, Color32::from_rgb(9, 11, 24));
    let at = |x: f32, y: f32| pos2(r.left() + w * x, r.top() + h * y);
    blob(&mut m, at(0.08, 0.04), w * 0.95, h * 0.52, Color32::from_rgb(88, 70, 255), 0.50, 48, 20);
    blob(&mut m, at(1.02, 0.22), w * 0.80, h * 0.46, Color32::from_rgb(0, 176, 220), 0.26, 48, 20);
    blob(&mut m, at(-0.05, 0.68), w * 0.75, h * 0.42, Color32::from_rgb(0, 140, 190), 0.26, 48, 20);
    blob(&mut m, at(0.95, 0.86), w * 0.95, h * 0.46, Color32::from_rgb(190, 50, 170), 0.34, 48, 20);
    Arc::new(m)
}

/// Rounded outline as (point, outward normal).
fn outline(rect: Rect, r: f32) -> Vec<(Pos2, Vec2)> {
    const N: usize = 7;
    let i = rect.shrink(r);
    let mut v = Vec::with_capacity(4 * (N + 1));
    for (c, start) in [(i.right_bottom(), 0.0), (i.left_bottom(), 1.0), (i.left_top(), 2.0), (i.right_top(), 3.0)] {
        for k in 0..=N { let n = Vec2::angled((start + k as f32 / N as f32) * FRAC_PI_2); v.push((c + n * r, n)); }
    }
    v
}

/// Bright refracted edge, strongest at the top left with a weaker echo opposite.
fn rim(m: &mut Mesh, rect: Rect, r: f32, color: Color32, gain: f32) {
    let o = outline(rect, r);
    let base = m.vertices.len() as u32;
    let light = vec2(-0.45, -0.89);
    for (p, n) in &o {
        let d = n.dot(light);
        let x = (p.x - rect.left()) / rect.width().max(1.0);
        let k = 0.13 + if d > 0.0 { 0.50 * d * d * (1.0 - 0.55 * x) } else { 0.26 * d * d * x };
        let c = alpha(color, (255.0 * (k * gain).min(1.0)) as u8);
        m.colored_vertex(*p + *n * 0.5, Color32::TRANSPARENT);
        m.colored_vertex(*p - *n * 0.3, c);
        m.colored_vertex(*p - *n * 1.0, c);
        m.colored_vertex(*p - *n * 2.2, Color32::TRANSPARENT);
    }
    let len = o.len() as u32;
    for i in 0..len {
        let (a, b) = (base + i * 4, base + (i + 1) % len * 4);
        for k in 0..3 { m.add_triangle(a + k, a + k + 1, b + k + 1); m.add_triangle(a + k, b + k + 1, b + k); }
    }
}

/// Vertical light falloff clipped to the rounded shape.
fn sheen(m: &mut Mesh, rect: Rect, r: f32, color: Color32, top: f32, bottom: f32) {
    let h = rect.height();
    let ys = [0.0, 0.1, 0.3, 0.6, 1.0].map(|t| t * r);
    let base = m.vertices.len() as u32;
    let all = ys.iter().copied().chain([h * 0.5]).chain(ys.iter().rev().map(|y| h - y));
    let mut n = 0;
    for y in all {
        let e = y.min(h - y);
        let inset = if e < r { r - (r * r - (r - e).powi(2)).max(0.0).sqrt() } else { 0.0 };
        let t = y / h;
        let k = if t < 0.5 { top * (1.0 - t * 2.0).powi(2) } else { bottom * (t * 2.0 - 1.0).powi(2) };
        let c = alpha(color, (255.0 * k) as u8);
        m.colored_vertex(pos2(rect.left() + inset, rect.top() + y), c);
        m.colored_vertex(pos2(rect.right() - inset, rect.top() + y), c);
        if n > 0 { let b = base + n * 2; m.add_triangle(b - 2, b - 1, b); m.add_triangle(b - 1, b + 1, b); }
        n += 1;
    }
}

pub struct Glass { pub fill: Color32, pub edge: Color32, pub gain: f32, pub glow: Option<(Color32, u8)> }

pub fn panel(p: &Painter, rect: Rect, r: f32, g: Glass) {
    if !p.clip_rect().intersects(rect.expand(24.0)) { return; }
    if let Some((color, blur)) = g.glow { p.add(Shadow { offset: [0, 0], blur, spread: 0, color }.as_shape(rect, r as u8)); }
    // Dark layer between glow and glass: keeps text readable whatever shines behind it.
    p.rect_filled(rect, r as u8, alpha(Color32::from_rgb(12, 15, 32), 175));
    p.rect_filled(rect, r as u8, g.fill);
    let mut m = Mesh::default();
    let inner = rect.shrink(1.0);
    sheen(&mut m, inner, r - 1.0, g.edge, 0.075 * g.gain, 0.03 * g.gain);
    rim(&mut m, rect, r, g.edge, g.gain);
    p.add(Shape::mesh(m));
}

pub fn light(p: &Painter, at: Pos2, r: f32, color: Color32) {
    let mut m = Mesh::default();
    blob(&mut m, at, r * 3.6, r * 3.6, color, 0.5, 20, 5);
    p.add(Shape::mesh(m));
    p.circle_filled(at, r, color);
    p.circle_filled(at - vec2(r * 0.25, r * 0.3), r * 0.4, Color32::from_white_alpha(150));
}

/// Glowing progress bar with a horizontal gradient.
pub fn bar(p: &Painter, track: Rect, used: f32, from: Color32, to: Color32) {
    let r = track.height() / 2.0;
    p.rect_filled(track, r as u8, Color32::from_black_alpha(90));
    let u = used.clamp(0.0, 1.0);
    if u <= 0.0 { return; }
    let f = Rect::from_min_size(track.min, vec2((track.width() * u).max(track.height()), track.height()));
    p.add(Shadow { offset: [0, 0], blur: 12, spread: 0, color: alpha(to, 120) }.as_shape(f, r as u8));
    p.rect_filled(f, r as u8, from);
    let mut m = Mesh::default();
    let i = Rect::from_min_max(pos2(f.left() + r, f.top()), pos2((f.right() - r).max(f.left() + r), f.bottom()));
    for (x, c) in [(i.left(), from), (i.right(), to)] { m.colored_vertex(pos2(x, i.top()), c); m.colored_vertex(pos2(x, i.bottom()), c); }
    m.add_triangle(0, 1, 2); m.add_triangle(1, 3, 2);
    p.circle_filled(pos2(i.right(), i.center().y), r, to);
    p.add(Shape::mesh(m));
}
