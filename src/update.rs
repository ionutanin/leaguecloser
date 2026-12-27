//! Looks for a newer version and installs it when the user clicks the button. Nothing is ever installed unasked.
//!
//! The server is not trusted: a new version only counts when it is signed with the private key that belongs to `KEY`.
//! That key stays with the developer, see `tools/publish.ps1`. It looks only while someone uses the window, so never
//! from the tray, and it sends nothing about the user or the PC.
use crate::{sys, tray};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// Where `latest.json` and the .exe files are, as `https://host/folder/`. Empty means there are no updates.
#[cfg(not(feature = "side-by-side"))]
const FROM: &str = include_str!("../assets/update-address.txt");
/// Public key: 64 bytes (x and y on the curve P-256) in hex. Empty means there are no updates.
#[cfg(not(feature = "side-by-side"))]
const KEY: &str = include_str!("../assets/update-key.txt");
/// The test copy asks a server on this PC, with a key made for the test.
#[cfg(feature = "side-by-side")]
const FROM: &str = "http://127.0.0.1:8765/";
#[cfg(feature = "side-by-side")]
const KEY: &str = match option_env!("LC_TEST_KEY") { Some(k) => k, None => "" };

/// How often it looks while the window is open.
const EVERY: Duration = Duration::from_secs(if cfg!(feature = "side-by-side") { 10 } else { 10 * 60 });
const MOST: usize = 64 << 20;
const NOT_SAVED: &str = "The update could not be saved in the folder of League Closer. Move the app to a folder of your own, such as Documents, and try again";

#[derive(Clone, PartialEq, Debug)]
pub struct Release { pub version: String, size: usize, sha256: [u8; 32] }
/// The click on the button.
pub fn install_now(status: &Shared, ask: &mpsc::Sender<Ask>) {
    let mut s = status.lock().unwrap();
    if let Status::Ready(r) | Status::Failed(r, _) = &*s { let r = r.clone(); *s = Status::Loading(r); let _ = ask.send(Ask::Install); }
}
/// The click on "Check for updates".
pub fn check_now(status: &Shared, ask: &mpsc::Sender<Ask>) {
    let mut s = status.lock().unwrap();
    if matches!(&*s, Status::None | Status::Newest(_) | Status::Silent) { *s = if ask.send(Ask::Check).is_ok() { Status::Checking } else { Status::Silent }; }
}
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Status { #[default] None, /** After a click. */ Checking, /** Nothing newer, with the time of the check. */ Newest(String), /** The server did not answer after a click. */ Silent, Ready(Release), Loading(Release), Failed(Release, &'static str) }
pub enum Ask { /** The window is back. */ Look, /** The user wants to know now. */ Check, Install }
pub type Shared = Arc<Mutex<Status>>;

fn number(v: &str) -> Option<[u32; 3]> {
    let mut p = v.split('.').map(|p| if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) { None } else { p.parse().ok() });
    let n = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(n)
}
fn hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.trim().as_bytes();
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = [0; N];
    if s.len() != N * 2 { return None; }
    for (o, c) in out.iter_mut().zip(s.chunks(2)) { *o = digit(c[0])? << 4 | digit(c[1])?; }
    Some(out)
}
/// Exactly these bytes are signed. `tools/publish.ps1` makes the same ones.
fn signed(version: &str, size: usize, sha256: &str) -> String { format!("League Closer\n{version}\n{size}\n{sha256}") }
/// The release in `latest.json`, if it is signed and newer than `current`.
fn read(text: &[u8], key: &[u8; 64], current: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_slice(text).ok()?;
    let s = |k: &str| v.get(k)?.as_str();
    let (version, sha, size) = (s("version")?, s("sha256")?, v.get("size")?.as_u64()? as usize);
    if number(version)? <= number(current)? || size == 0 || size > MOST { return None; }
    if !sys::verify(key, signed(version, size, sha).as_bytes(), &hex(s("signature")?)?) { return None; }
    Some(Release { version: version.into(), size, sha256: hex(sha)? })
}

fn look(key: &[u8; 64]) -> Option<Option<Release>> { Some(read(&sys::fetch(&format!("{}latest.json", FROM.trim()), 4096, Duration::from_secs(30))?, key, env!("CARGO_PKG_VERSION"))) }

fn beside(exe: &Path, end: &str) -> PathBuf { let mut s = exe.as_os_str().to_owned(); s.push(end); s.into() }
/// Puts the new .exe where this one is, under the same name, so shortcuts and "Start with Windows" keep working.
/// Windows allows renaming a running .exe, but not overwriting it.
fn swap(exe: &Path, new: &[u8]) -> Result<(), &'static str> {
    use std::{fs, io::Write};
    let (tmp, old) = (beside(exe, ".new"), beside(exe, ".old"));
    let _ = fs::remove_file(&old);
    // Really on the disk before it gets the name, or a power cut could leave an empty .exe.
    let written = fs::File::create(&tmp).and_then(|mut f| { f.write_all(new)?; f.sync_all() });
    if written.is_err() || fs::rename(exe, &old).is_err() { let _ = fs::remove_file(&tmp); return Err(NOT_SAVED); }
    // A virus scanner can hold a new file for a moment.
    let retry = |from: &Path| (0..10).any(|i| { if i > 0 { std::thread::sleep(Duration::from_millis(200)); } fs::rename(from, exe).is_ok() });
    if retry(&tmp) { return Ok(()); }
    if !retry(&old) { return Err("The update stopped halfway. In the folder of League Closer, remove .old from the end of the file name to get the app back"); }
    let _ = fs::remove_file(&tmp);
    Err(NOT_SAVED)
}
fn install(r: &Release) -> &'static str {
    let Some(new) = sys::fetch(&format!("{}LeagueCloser-{}.exe", FROM.trim(), r.version), r.size, Duration::from_secs(900)) else { return "The download did not work. Try again later" };
    if new.len() != r.size || sys::sha256(&new) != Some(r.sha256) { return "The download was damaged, so it was not installed" }
    let Ok(exe) = std::env::current_exe() else { return "The update could not be installed" };
    if let Err(why) = swap(&exe, &new) { return why }
    // The new copy waits until this one is gone, like after "Restart as administrator".
    if std::process::Command::new(&exe).arg(crate::ELEVATED).spawn().is_ok() { tray::quit(); }
    "The update is installed. Quit League Closer and open it again to use it"
}

/// One thread that sleeps until the window asks for something, or it is time to look again.
pub fn run(rx: mpsc::Receiver<Ask>, status: Shared, hidden: impl Fn() -> bool) {
    let Some(key) = hex(KEY) else { return };
    if FROM.trim().is_empty() { return; }
    // Left behind by the last update. That copy may still be closing.
    if let Ok(old) = std::env::current_exe().map(|e| beside(&e, ".old")) { for _ in 0..10 { if !old.exists() || std::fs::remove_file(&old).is_ok() { break; } std::thread::sleep(Duration::from_millis(500)); } }
    let set = |s: Status| { let mut g = status.lock().unwrap(); if *g != s { *g = s; drop(g); tray::redraw(); } };
    let mut next: Option<Instant> = None;
    loop {
        // Minimized or in the tray it waits without a limit, until the window is back and says so.
        let ask = match next.filter(|_| !hidden()) {
            Some(t) => match rx.recv_timeout(t.saturating_duration_since(Instant::now())) { Ok(a) => a, Err(mpsc::RecvTimeoutError::Timeout) => if hidden() { continue } else { Ask::Look }, Err(_) => return },
            None => match rx.recv() { Ok(a) => a, Err(_) => return },
        };
        match ask {
            // The window has set `Loading` at the click, so a second click cannot start a second one.
            Ask::Install => { let now = status.lock().unwrap().clone(); if let Status::Loading(r) = now { let why = install(&r); set(Status::Failed(r, why)); } }
            Ask::Look if next.is_some_and(|t| Instant::now() < t) => {}
            Ask::Look | Ask::Check => {
                let at = Instant::now();
                let found = look(&key);
                // Long enough to see that something happened.
                if matches!(ask, Ask::Check) { std::thread::sleep(Duration::from_millis(400).saturating_sub(at.elapsed())); }
                next = Some(Instant::now() + EVERY);
                // Clicked meanwhile: that comes next. Without an answer, what was found before still counts.
                let now = status.lock().unwrap().clone();
                match (found, now) {
                    (_, Status::Loading(_)) => {}
                    (None, Status::Checking) => set(Status::Silent),
                    (None, _) => {}
                    (Some(Some(r)), Status::Failed(o, _)) if o == r => {}
                    (Some(Some(r)), _) => set(Status::Ready(r)),
                    // Hours and minutes of "2026-12-27 19:42:10".
                    (Some(None), _) => set(Status::Newest(sys::clock().get(11..16).unwrap_or_default().into())),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Made once with a throwaway key, by the same code as in `tools/publish.ps1`.
    const TEST: &str = include_str!("../assets/update-test.json");
    #[test]
    fn versions() {
        assert!(number("1.10.0") > number("1.9.9"));
        for bad in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1..3", "1.2.3 ", "+1.2.3", "1.2.123456", "../1.2.3"] { assert_eq!(number(bad), None, "{bad}"); }
    }
    #[test]
    fn only_signed_and_newer() {
        let v: serde_json::Value = serde_json::from_str(TEST).unwrap();
        let key = hex(v["key"].as_str().unwrap()).unwrap();
        let ok = |t: &str, now: &str| read(t.as_bytes(), &key, now).is_some();
        assert!(ok(TEST, "1.6.0"));
        assert!(!ok(TEST, "9.9.9") && !ok(TEST, "10.0.0"), "same or older");
        for (from, to) in [("9.9.9", "9.9.10"), ("\"size\":3", "\"size\":4"), ("ba7816bf", "ba7816be"), ("\"signature\":\"", "\"signature\":\"0")] { assert!(TEST.contains(from), "{from}"); assert!(!ok(&TEST.replace(from, to), "1.6.0"), "{to}"); }
        assert!(read(TEST.as_bytes(), &[7; 64], "1.6.0").is_none(), "another key");
        for t in ["", "{}", "[]", "null", "<html>"] { assert!(!ok(t, "1.6.0")); }
        assert_eq!(sys::sha256(b"abc"), hex(v["sha256"].as_str().unwrap()));
    }
    #[test]
    fn swaps_and_keeps_the_name() {
        let d = std::env::temp_dir().join(format!("lc-swap-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("Closer.exe");
        std::fs::write(&exe, "old").unwrap(); std::fs::write(beside(&exe, ".old"), "older").unwrap();
        assert_eq!(swap(&exe, b"new"), Ok(()));
        assert_eq!((std::fs::read(&exe).unwrap(), std::fs::read(beside(&exe, ".old")).unwrap()), (b"new".to_vec(), b"old".to_vec()));
        assert!(!beside(&exe, ".new").exists() && swap(&d.join("none").join("x.exe"), b"new").is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
