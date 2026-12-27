//! The choices the app remembers: whether its window stays on top, and whether it starts with Windows. Both on unless switched off.
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings { pub on_top: bool, pub autostart: bool }

fn file() -> Option<PathBuf> { Some(crate::sys::data_file()?.with_file_name("settings.json")) }
fn read(text: &str) -> Settings {
    let v: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let on = |k: &str| v.get(k).and_then(|v| v.as_bool()).unwrap_or(true);
    Settings { on_top: on("on_top"), autostart: on("autostart") }
}
fn text(s: Settings) -> String { serde_json::json!({ "on_top": s.on_top, "autostart": s.autostart }).to_string() }
pub fn load() -> Settings { read(&file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default()) }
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
        let on = Settings { on_top: true, autostart: true };
        for t in ["", "{", "{}", "[]", r#"{"on_top":1,"autostart":null}"#, r#"{"on_top":true}"#] { assert_eq!(read(t), on, "{t}"); }
        // A file from 1.5.6 knows only the first choice.
        assert_eq!(read(r#"{"on_top":false}"#), Settings { on_top: false, autostart: true });
        for s in [on, Settings { autostart: false, ..on }, Settings { on_top: false, ..on }] { assert_eq!(read(&text(s)), s); }
    }
}
