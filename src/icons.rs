//! Draws the SVG icons once per screen scaling, at the exact size they are shown. Costs nothing after that.
//! Knows paths with a single color, which is what logos are made of. No gradients, strokes or transforms.
use eframe::egui::{Color32, ColorImage};
use ab_glyph_rasterizer::{point, Rasterizer};

struct Reader<'a> { b: &'a [u8], i: usize }
impl Reader<'_> {
    fn skip(&mut self) { while self.b.get(self.i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') { self.i += 1; } }
    fn command(&mut self) -> Option<u8> { self.skip(); let c = *self.b.get(self.i)?; if c.is_ascii_alphabetic() { self.i += 1; Some(c) } else { None } }
    /// Numbers may touch: `1.5-3` and `.5.5` are two each.
    fn number(&mut self) -> Option<f32> {
        self.skip();
        let from = self.i;
        let (mut dot, mut exp) = (false, false);
        while let Some(&c) = self.b.get(self.i) {
            let first = self.i == from || matches!(self.b[self.i - 1], b'e' | b'E');
            match c { b'0'..=b'9' => {} b'-' | b'+' if first => {} b'.' if !dot && !exp => dot = true, b'e' | b'E' if !exp && !first => exp = true, _ => break }
            self.i += 1;
        }
        std::str::from_utf8(&self.b[from..self.i]).ok()?.parse().ok()
    }
    /// The two switches of an arc are a single digit, and may touch the next number.
    fn switch(&mut self) -> Option<bool> { self.skip(); let c = *self.b.get(self.i)?; self.i += 1; match c { b'0' => Some(false), b'1' => Some(true), _ => None } }
}

type P = (f32, f32);

/// Outlines of a path as straight lines. Stops at the first thing it does not know.
fn outlines(d: &str) -> Vec<Vec<P>> {
    let mut r = Reader { b: d.as_bytes(), i: 0 };
    let mut out: Vec<Vec<P>> = vec![];
    let (mut at, mut start, mut ctrl, mut cmd): (P, P, P, u8) = ((0.0, 0.0), (0.0, 0.0), (0.0, 0.0), 0);
    loop {
        // Numbers without a letter repeat the last command; after a move they are lines.
        let next = r.command();
        let last = cmd;
        cmd = match next { Some(c) => c, None if r.i >= r.b.len() => return out, None => match cmd { b'M' => b'L', b'm' => b'l', b'z' | b'Z' | 0 => return out, c => c } };
        let o = if cmd.is_ascii_lowercase() { at } else { (0.0, 0.0) };
        let step = (|| -> Option<()> {
            let pt = |r: &mut Reader| Some((r.number()? + o.0, r.number()? + o.1));
            let mut curve = |a: P, b: P, c: P, at: P| if let Some(l) = out.last_mut() { for i in 1..=16 {
                let t = i as f32 / 16.0; let u = 1.0 - t;
                let f = |p: f32, a: f32, b: f32, c: f32| u * u * u * p + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * c;
                l.push((f(at.0, a.0, b.0, c.0), f(at.1, a.1, b.1, c.1)));
            } };
            // The smooth forms mirror the last control point, but only after a curve of the same sort.
            let mirror = |of: &[u8]| if of.contains(&last.to_ascii_uppercase()) { (2.0 * at.0 - ctrl.0, 2.0 * at.1 - ctrl.1) } else { at };
            let quad = |q: P, c: P| ((at.0 + (q.0 - at.0) * 2.0 / 3.0, at.1 + (q.1 - at.1) * 2.0 / 3.0), (c.0 + (q.0 - c.0) * 2.0 / 3.0, c.1 + (q.1 - c.1) * 2.0 / 3.0));
            match cmd.to_ascii_uppercase() {
                b'M' => { at = pt(&mut r)?; start = at; out.push(vec![at]); return Some(()); }
                b'Z' => { if let Some(l) = out.last_mut() { l.push(start); } at = start; out.push(vec![at]); return Some(()); }
                b'C' => { let (a, b, c) = (pt(&mut r)?, pt(&mut r)?, pt(&mut r)?); curve(a, b, c, at); ctrl = b; at = c; }
                b'S' => { let a = mirror(b"CS"); let (b, c) = (pt(&mut r)?, pt(&mut r)?); curve(a, b, c, at); ctrl = b; at = c; }
                b'Q' => { let (q, c) = (pt(&mut r)?, pt(&mut r)?); let (a, b) = quad(q, c); curve(a, b, c, at); ctrl = q; at = c; }
                b'T' => { let q = mirror(b"QT"); let c = pt(&mut r)?; let (a, b) = quad(q, c); curve(a, b, c, at); ctrl = q; at = c; }
                k => {
                    let to = match k {
                        b'L' => pt(&mut r)?, b'H' => (r.number()? + o.0, at.1), b'V' => (at.0, r.number()? + o.1),
                        b'A' => { let (rx, ry, turn, large, sweep) = (r.number()?, r.number()?, r.number()?, r.switch()?, r.switch()?); let to = pt(&mut r)?; if let Some(l) = out.last_mut() { arc(l, at, to, rx.abs(), ry.abs(), turn.to_radians(), large, sweep); } to }
                        _ => return None,
                    };
                    if let Some(l) = out.last_mut() { l.push(to); }
                    at = to;
                }
            }
            Some(())
        })();
        if step.is_none() { return out; }
    }
}

/// From the SVG specification, appendix B.2.4.
#[allow(clippy::too_many_arguments)]
fn arc(l: &mut Vec<P>, from: P, to: P, mut rx: f32, mut ry: f32, turn: f32, large: bool, sweep: bool) {
    if rx == 0.0 || ry == 0.0 || from == to { return; }
    let (s, c) = turn.sin_cos();
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x, y) = (c * dx + s * dy, c * dy - s * dx);
    let big = (x / rx).powi(2) + (y / ry).powi(2);
    if big > 1.0 { rx *= big.sqrt(); ry *= big.sqrt(); }
    let k = ((rx * rx * ry * ry - rx * rx * y * y - ry * ry * x * x) / (rx * rx * y * y + ry * ry * x * x)).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (mx, my) = (k * rx * y / ry, -k * ry * x / rx);
    let (cx, cy) = (c * mx - s * my + (from.0 + to.0) / 2.0, s * mx + c * my + (from.1 + to.1) / 2.0);
    let a = ((y - my) / ry).atan2((x - mx) / rx);
    let mut d = ((-y - my) / ry).atan2((-x - mx) / rx) - a;
    if sweep && d < 0.0 { d += std::f32::consts::TAU; }
    if !sweep && d > 0.0 { d -= std::f32::consts::TAU; }
    for i in 1..32 { let (s1, c1) = (a + d * i as f32 / 32.0).sin_cos(); l.push((c * rx * c1 - s * ry * s1 + cx, s * rx * c1 + c * ry * s1 + cy)); }
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> { let (_, rest) = tag.split_once(&format!(" {name}=\""))?; rest.split_once('"').map(|s| s.0) }
/// None for shapes that are not filled.
fn color(fill: Option<&str>, tint: [u8; 3]) -> Option<[u8; 3]> {
    let Some(f) = fill else { return Some(tint) };
    if f == "none" { return None; }
    let h = |i: usize, n: usize| f.get(1 + i * n..1 + (i + 1) * n).and_then(|s| u8::from_str_radix(s, 16).ok()).map(|v| if n == 1 { v * 17 } else { v });
    Some(match f { "white" => [255; 3], "black" => [0; 3], _ if f.starts_with('#') => { let n = if f.len() == 4 { 1 } else { 2 }; [h(0, n)?, h(1, n)?, h(2, n)?] } _ => tint })
}

/// `px` is the width and height of the result. `tint` is for shapes without a color of their own.
pub fn render(svg: &str, px: usize, tint: [u8; 3]) -> ColorImage {
    let view: Vec<f32> = attr(svg, "viewBox").unwrap_or("").split([' ', ',']).filter_map(|n| n.parse().ok()).collect();
    let &[left, top, w, h] = &view[..] else { return ColorImage::new([px, px], Color32::TRANSPARENT) };
    let k = px as f32 / w.max(h).max(0.001);
    let (ox, oy) = ((px as f32 - w * k) / 2.0 - left * k, (px as f32 - h * k) / 2.0 - top * k);
    let to = |p: P| point((p.0 * k + ox).clamp(0.0, px as f32), (p.1 * k + oy).clamp(0.0, px as f32));
    let mut sum = vec![[0.0f32; 4]; px * px];
    let mut ink = Rasterizer::new(px, px);
    for tag in svg.split("<path").skip(1).filter_map(|t| t.split_once('>')).map(|t| t.0) {
        let (Some(d), Some(c)) = (attr(tag, "d"), color(attr(tag, "fill"), tint)) else { continue };
        ink.clear();
        for l in outlines(d) { for (a, b) in l.iter().zip(l.iter().skip(1).chain(l.first())) { ink.draw_line(to(*a), to(*b)); } }
        ink.for_each_pixel(|i, a| if let Some(s) = sum.get_mut(i) { let a = a.min(1.0); for j in 0..3 { s[j] = c[j] as f32 * a + s[j] * (1.0 - a); } s[3] = 255.0 * a + s[3] * (1.0 - a); });
    }
    ColorImage { size: [px, px], pixels: sum.iter().map(|s| Color32::from_rgba_premultiplied(s[0].round() as u8, s[1].round() as u8, s[2].round() as u8, s[3].round() as u8)).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// How much of the picture is covered, from 0 to 1.
    fn covered(d: &str) -> f32 { let i = render(&format!("<svg viewBox=\"0 0 10 10\"><path d=\"{d}\"/></svg>"), 100, [255; 3]); i.pixels.iter().map(|p| p.a() as f32 / 255.0).sum::<f32>() / 1e4 }
    #[test]
    fn paths() {
        for (d, want) in [("M1 1H5V6H1Z", 0.2), ("m1,1 4,0 0,5-4,0z", 0.2), ("M1 1l4 0 0 5-4 0", 0.2), ("m1.5.5h2v2h-2z m4 0h2v2h-2z", 0.08),
            ("M5 1a4 4 0 0 1 0 8a4 4 0 0 1 0-8z", 0.5027), ("M5 1a4 4 0 110 8 4 4 0 010-8z", 0.5027), ("M0 0Q5 10 10 0Z", 0.3333), ("M0 5C0 0 5 0 5 5S10 10 10 5Z", 0.3),
            // A hole, drawn the other way round.
            ("M0 0H10V10H0ZM2 2V8H8V2Z", 0.64), ("", 0.0), ("garbage", 0.0), ("M1", 0.0)] {
            let got = covered(d); assert!((got - want).abs() < 0.004, "{d}: {got}, expected {want}");
        }
    }
    #[test]
    fn every_app_has_an_icon_that_works() {
        for a in crate::apps::APPS { for px in [34, 51, 68] {
            let i = render(a.icon, px, a.color);
            let ink = i.pixels.iter().filter(|p| p.a() > 200).count() as f32 / (px * px) as f32;
            assert!((0.1..0.95).contains(&ink), "{} at {px}: {ink}", a.name);
        } }
    }
}
