//! A shortcut on the desktop, so nobody has to look for the .exe. Made once: whoever deletes it does not get it back.
use std::path::Path;

/// What was done is remembered next to the settings: the .exe the shortcut was last made for.
const DONE: &str = "shortcut.txt";
#[derive(PartialEq, Debug)]
enum Step { Nothing, /** Only remember where the .exe is now. */ Note, Make }
/// One that is there before this PC made any stays as it is: OneDrive may have brought it from another PC, where it still works.
fn step(done: Option<&str>, exe: &str, there: bool) -> Step {
    match done { Some(d) if d == exe => Step::Nothing, _ if done.is_some() == there => Step::Make, _ => Step::Note }
}

fn note() -> Option<std::path::PathBuf> { crate::sys::data_file().map(|f| f.with_file_name(DONE)) }
/// This PC was dealt with before.
pub fn noted() -> bool { note().is_some_and(|f| f.exists()) }
/// Nobody wants one here: remembered as if it was made and deleted.
pub fn skip() {
    let (Some(f), Ok(exe)) = (note(), std::env::current_exe()) else { return };
    if !crate::sys::may_save() { return; }
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(f, &*exe.to_string_lossy());
}

/// Costs one small file to read. Only the first start, or one from another place, does more, on a thread of its own.
/// Not as administrator, for the same reason as the settings: see `sys::may_save`.
pub fn check() {
    let (Some(f), Ok(exe)) = (note(), std::env::current_exe()) else { return };
    let done = std::fs::read_to_string(&f).ok();
    if done.as_deref() == Some(&*exe.to_string_lossy()) || !crate::sys::may_save() { return; }
    std::thread::spawn(move || { let Some(d) = crate::sys::desktop() else { return }; run(&f, done.as_deref(), &exe, &d.join("League Closer.lnk")); });
}
fn run(f: &Path, done: Option<&str>, exe: &Path, link: &Path) {
    let name = exe.to_string_lossy();
    let what = step(done, &name, link.exists());
    if what == Step::Nothing { return; }
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    // Remembered first. If Windows or a virus scanner does not allow the shortcut, it must not be tried at every start, and
    // without a way to remember it, a deleted one would come back.
    if std::fs::write(f, &*name).is_ok() && what == Step::Make { crate::sys::make_link(link, exe); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn once() {
        for (done, there, s) in [(None, false, Step::Make), (None, true, Step::Note), (Some("a"), false, Step::Nothing), (Some("a"), true, Step::Nothing), (Some("b"), true, Step::Make), (Some("b"), false, Step::Note)] { assert_eq!(step(done, "a", there), s, "{done:?} {there}"); }
    }
    #[cfg(all(windows, not(feature = "side-by-side")))]
    #[test]
    fn desktop() { assert!(crate::sys::desktop().unwrap().is_dir()); }
    #[cfg(windows)]
    #[test]
    fn on_disk() {
        let d = std::env::temp_dir().join(format!("lc-link-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (f, link) = (d.join("new").join(DONE), d.join("Lïnk.lnk"));
        let names = |exe: &str| { let b = std::fs::read(&link).unwrap(); let w: Vec<u8> = exe.encode_utf16().flat_map(u16::to_le_bytes).collect(); b.windows(w.len()).any(|x| x == w) };
        let go = |exe: &str| { let done = std::fs::read_to_string(&f).ok(); run(&f, done.as_deref(), Path::new(exe), &link); };
        let (a, b) = (r"C:\Windows\System32\cmd.exe", r"C:\Windows\notepad.exe");
        go(a); assert!(names("cmd.exe"));
        // Moved: corrected. Deleted: stays away, also after moving again.
        go(b); assert!(names("notepad.exe") && !names("cmd.exe"));
        std::fs::remove_file(&link).unwrap();
        go(b); go(a); go(a); assert!(!link.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
