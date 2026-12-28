//! Free space on the drives, and a warning before one is full. A full drive stalls games and Windows just like
//! too little RAM does, but nothing on the screen says so.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Disk { pub letter: char, pub free: u64, pub total: u64 }
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug, Default)]
pub enum Level { #[default] Fine, /** Nine tenths in use. */ Low, /** Games can run into the end of it. */ Full }

const GB: u64 = 1 << 30;
const FULL: u64 = 10 * GB;
/// Clearly better again, so the warning does not come back for every few megabytes.
const RELIEF: u64 = 15 * GB;
/// Smaller ones hold no games, such as recovery partitions, and are often full on purpose.
const SMALL: u64 = 32 * GB;
const WINDOW: Duration = Duration::from_secs(600);
const FELL: u64 = 2 * GB;
const GREW: u64 = GB;

impl Disk {
    pub fn used(&self) -> f32 { if self.total == 0 { 0.0 } else { 1.0 - self.free as f32 / self.total as f32 } }
    pub fn level(&self) -> Level { if self.free < FULL { Level::Full } else if self.free / 10 <= self.total / 100 { Level::Low } else { Level::Fine } }
}
/// As Windows counts: 1 GB is 1024 MB.
pub fn size(b: u64) -> String { let g = b as f64 / GB as f64; if g >= 1000.0 { format!("{:.1} TB", g / 1024.0) } else if g >= 9.95 { format!("{g:.0} GB") } else { format!("{g:.1} GB") } }

/// What the window shows.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct View { pub list: Vec<Disk>, pub level: Level, /** Said when a drive is low, with the likely reason. */ pub note: Option<String> }

#[derive(Default)]
pub struct Disks { /** Measurements of the last ten minutes: drives, and the size of the page file. */ past: VecDeque<(Instant, Vec<Disk>, u64)>, /** The user knows about these. */ warned: Vec<char>, /** The drive with the page file. */ pub system: char }
impl Disks {
    pub fn update(&mut self, now: Instant, mut list: Vec<Disk>, page_file: u64) -> View {
        list.retain(|d| d.total >= SMALL);
        while self.past.front().is_some_and(|p| now - p.0 > WINDOW) { self.past.pop_front(); }
        self.past.push_back((now, list.clone(), page_file));
        // A drive that is missing for a while, such as an external one, is not new when it comes back.
        self.warned.retain(|l| !list.iter().any(|d| d.letter == *l && d.free >= RELIEF));
        let worst = worst(&list);
        View { level: worst.map_or(Level::Fine, |d| d.level()), note: worst.map(|d| self.text(d)), list }
    }
    /// Tells the user about one drive that has become nearly full, once. `seen`: the note of the last picture is on the screen
    /// in front of them. `send` returns false when it did not work, and then it tries again the next time.
    pub fn warn(&mut self, seen: bool, send: impl Fn(&str) -> bool) {
        let Some((_, list, _)) = self.past.back() else { return };
        if let Some(d) = worst(list).filter(|d| seen && d.level() == Level::Full && !self.warned.contains(&d.letter)) { self.warned.push(d.letter); return; }
        if let Some(d) = list.iter().find(|d| d.level() == Level::Full && !self.warned.contains(&d.letter)) { if send(&self.text(d)) { self.warned.push(d.letter); } }
    }
    fn text(&self, d: &Disk) -> String {
        let most = self.past.iter().flat_map(|p| &p.1).filter(|o| o.letter == d.letter).map(|o| o.free).max().unwrap_or(d.free);
        let (least, page_file) = (self.past.iter().map(|p| p.2).min().unwrap_or(0), self.past.back().map_or(0, |p| p.2));
        let mut s = if d.level() == Level::Full { format!("{}: has only {} left. Games can freeze or crash when it is full.", d.letter, size(d.free)) } else { format!("{}: is {:.0}% full.", d.letter, (d.used() * 100.0).floor()) };
        if most - d.free >= FELL { s += &format!(" It lost {} in the last 10 minutes.", size(most - d.free)); }
        // Only where it explains the loss.
        if d.letter == self.system && page_file - least >= GREW && most - d.free >= page_file - least { s += &format!(" Windows took {} more as extra memory.", size(page_file - least)); }
        s
    }
}
/// The one that will be full first.
fn worst(list: &[Disk]) -> Option<&Disk> { list.iter().filter(|d| d.level() != Level::Fine).min_by_key(|d| d.free) }
/// The drives to show when there is room for `n`: the ones with the least space, by letter.
pub fn pick(list: &[Disk], n: usize) -> Vec<Disk> { let mut l = list.to_vec(); l.sort_by_key(|d| d.free); l.truncate(n); l.sort_by_key(|d| d.letter); l }

#[cfg(test)]
mod tests {
    use super::*;
    fn d(letter: char, free: u64, total: u64) -> Disk { Disk { letter, free: free * GB, total: total * GB } }
    #[test]
    fn levels() {
        for (free, total, l) in [(110, 953, Level::Fine), (95, 953, Level::Low), (100, 1000, Level::Low), (10, 1000, Level::Low), (9, 1000, Level::Full), (9, 40, Level::Full), (300, 4000, Level::Low)] { assert_eq!(d('C', free, total).level(), l, "{free} of {total}"); }
        assert_eq!(Disk { letter: 'C', free: 0, total: 0 }.used(), 0.0);
        for (b, s) in [(0, "0.0 GB"), (GB * 42 / 10, "4.2 GB"), (110 * GB, "110 GB"), (1863 * GB, "1.8 TB")] { assert_eq!(size(b), s); }
    }
    fn at(o: &mut Disks, t: Instant, min: u64, list: &[(char, u64, u64)], page: u64) -> View { o.update(t + Duration::from_secs(min * 60), list.iter().map(|&(l, f, a)| d(l, f, a)).collect(), page * GB) }
    /// What a notification says, if there is one.
    fn told(o: &mut Disks, seen: bool) -> Option<String> { let s = std::cell::RefCell::new(None); o.warn(seen, |t| { *s.borrow_mut() = Some(t.to_string()); true }); s.into_inner() }
    fn new() -> (Instant, Disks) { (Instant::now(), Disks { system: 'C', ..Default::default() }) }
    #[test]
    fn notes() {
        let (t, mut o) = new();
        let mut go = |min, free, page| at(&mut o, t, min, &[('C', free, 953), ('D', 500, 1000), ('R', 0, 1)], page);
        let v = go(0, 110, 12);
        assert_eq!((v.list.len(), v.level, v.note), (2, Level::Fine, None), "a small partition is left out");
        assert_eq!(go(1, 100, 12).note, None, "falls fast, but there is enough");
        let v = go(2, 80, 20);
        assert_eq!((v.level, v.note.unwrap()), (Level::Low, "C: is 91% full. It lost 30 GB in the last 10 minutes. Windows took 8.0 GB more as extra memory.".into()));
        let v = go(3, 4, 20);
        assert!(v.level == Level::Full && v.note.unwrap().starts_with("C: has only 4.0 GB left. Games can freeze or crash when it is full. It lost 106 GB"));
        assert_eq!(go(30, 9, 20).note.unwrap(), "C: has only 9.0 GB left. Games can freeze or crash when it is full.", "long after, no reason");
        // The page file is on another drive, or explains nothing here.
        let (t, mut o) = new();
        at(&mut o, t, 0, &[('C', 80, 953), ('D', 90, 1000)], 12);
        assert_eq!(at(&mut o, t, 1, &[('C', 200, 953), ('D', 60, 1000)], 20).note.unwrap(), "D: is 94% full. It lost 30 GB in the last 10 minutes.");
        assert_eq!(at(&mut o, t, 2, &[('C', 80, 953), ('D', 500, 1000)], 300).note.unwrap(), "C: is 91% full. It lost 120 GB in the last 10 minutes.");
    }
    #[test]
    fn warns_once() {
        let (t, mut o) = new();
        let mut go = |min, free| { at(&mut o, t, min, &[('C', free, 953)], 0); told(&mut o, false).is_some() };
        // Not again when it moves around the limit, but again after space was made.
        assert_eq!([go(0, 110), go(1, 80), go(2, 4), go(3, 3), go(4, 12), go(5, 9), go(6, 60), go(7, 5)], [false, false, true, false, false, false, false, true]);
        // Two at once, and one while the other is known.
        let (t, mut o) = new();
        at(&mut o, t, 0, &[('C', 8, 953), ('D', 9, 1000), ('E', 40, 1000)], 0);
        assert!(told(&mut o, false).unwrap().starts_with("C:") && told(&mut o, false).unwrap().starts_with("D:") && told(&mut o, false).is_none());
        at(&mut o, t, 1, &[('C', 8, 953), ('D', 9, 1000), ('E', 9, 1000)], 0);
        assert!(told(&mut o, false).unwrap().starts_with("E:"));
        // Unplugged and back.
        at(&mut o, t, 2, &[('C', 8, 953)], 0);
        at(&mut o, t, 3, &[('C', 8, 953), ('E', 9, 1000)], 0);
        assert_eq!(told(&mut o, false), None);
    }
    #[test]
    fn seen_or_not_sent() {
        let (t, mut o) = new();
        at(&mut o, t, 0, &[('C', 8, 953), ('D', 9, 1000)], 0);
        assert_eq!(told(&mut o, true), None, "the note on the screen names C");
        assert!(told(&mut o, true).unwrap().starts_with("D:"), "but not D");
        // No tray icon yet: again later, unless there is space by then.
        let (t, mut o) = new();
        at(&mut o, t, 0, &[('C', 8, 953)], 0);
        o.warn(false, |_| false);
        assert!(told(&mut o, false).is_some());
        let (t, mut o) = new();
        at(&mut o, t, 0, &[('C', 8, 953)], 0);
        o.warn(false, |_| false);
        at(&mut o, t, 1, &[('C', 200, 953)], 0);
        assert_eq!(told(&mut o, false), None);
    }
    #[test]
    fn picks_the_fullest() {
        let l = [d('C', 100, 953), d('D', 900, 1000), d('E', 5, 1000)];
        assert_eq!(pick(&l, 2).iter().map(|d| d.letter).collect::<String>(), "CE");
        assert_eq!(pick(&l, 9).len(), 3);
    }
    /// Windows cuts a notification off after 255 characters.
    #[test]
    fn fits_a_notification() {
        let (t, mut o) = new();
        at(&mut o, t, 0, &[('C', 999, 1000)], 0);
        at(&mut o, t, 10, &[('C', 1, 1000)], 998);
        let s = told(&mut o, false).unwrap();
        assert!(s.len() < 256 && s.contains("extra memory"));
        for i in 0..5000 { o.update(t + WINDOW + Duration::from_secs(i * 10), vec![d('C', 500, 1000)], 0); }
        assert!(o.past.len() <= 61);
    }
}
