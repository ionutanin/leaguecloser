//! The choices the app remembers: whether its window stays on top, and whether it starts with Windows. Both on unless switched off.
//! Nothing outside the window is set up before the first question is answered, see `asked`.
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings { pub on_top: bool, pub autostart: bool, /** The question of the first start was answered. */ pub asked: bool }

fn file() -> Option<PathBuf> { Some(crate::sys::data_file()?.with_file_name("settings.json")) }
fn read(text: &str) -> Settings {
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let on = |k: &str| v.get(k).and_then(|v| v.as_bool()).unwrap_or(true);
    Settings { on_top: on("on_top"), autostart: on("autostart"), asked: on("asked") }
}
fn text(s: Settings) -> String { serde_json::json!({ "on_top": s.on_top, "autostart": s.autostart, "asked": s.asked }).to_string() }
/// Whoever has settings or a shortcut from before 1.8.3 is not asked: everything is set up there already.
fn first(text: Option<&str>, before: bool) -> Settings { match text { Some(t) => read(t), None => Settings { asked: before, ..read("") } } }
pub fn load() -> Settings { first(file().and_then(|f| std::fs::read_to_string(f).ok()).as_deref(), crate::shortcut::noted()) }
/// Not as administrator, for the same reason as the history: see `sys::may_save`. False when it did not work.
pub fn save(s: Settings) -> bool {
    let Some(f) = file().filter(|_| crate::sys::may_save()) else { return true };
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    std::fs::write(f, text(s)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn on_unless_switched_off() {
        let on = Settings { on_top: true, autostart: true, asked: true };
        for t in ["", "{", "{}", "[]", r#"{"on_top":1,"autostart":null}"#, r#"{"on_top":true}"#] { assert_eq!(read(t), on, "{t}"); }
        // A file from 1.5.6 knows only the first choice.
        assert_eq!(read(r#"{"on_top":false}"#), Settings { on_top: false, ..on });
        // A new PC is asked, also when only "Always on top" was clicked before the answer. One with an older version is not.
        assert_eq!((first(None, false), first(None, true)), (Settings { asked: false, ..on }, on));
        assert!(!first(Some(&text(Settings { asked: false, ..on })), false).asked);
        for s in [on, Settings { autostart: false, ..on }, Settings { on_top: false, ..on }, Settings { asked: false, ..on }] { assert_eq!(read(&text(s)), s); }
    }
}
