//! The apps on the dashboard. Everything else in the program works from this list and knows no app by name.
//!
//! To add one: put its SVG in `assets/icons`, write a file like `mobalytics.rs`, and add it to `APPS`.
//! `rules.rs` stays in charge of safety, so an app can never claim Vanguard or a part of Windows.
mod league;
mod mobalytics;
use std::path::{Path, PathBuf};

/// How to start an app.
pub struct Start { pub exe: PathBuf, pub args: &'static str }

/// Names and paths always arrive in lower case, with `\` between folders. An unreadable path is empty.
#[cfg_attr(feature = "side-by-side", allow(dead_code))] // the test copy only knows dummies
pub struct App {
    pub name: &'static str,
    pub icon: &'static str,
    /// Used for the icon where the SVG names no color, and for the glow.
    pub color: [u8; 3],
    /// Whether a process belongs to this app: (name, path).
    pub owns: fn(&str, &str) -> bool,
    /// Whether ending this process would drop the user from a match. It takes a second click then. The texts in
    /// `ui.rs`, `tray.rs` and `worker.rs` speak of a match, so change those first if something else can be lost.
    pub risky: fn(&str, &str) -> bool,
    /// A readable name for a process.
    pub label: fn(&str) -> Option<&'static str>,
    /// Order in the list and when ending. Whatever restarts the others has to come first.
    pub rank: fn(&str) -> u8,
    /// The processes whose location helps to find the app again.
    pub launchers: &'static [&'static str],
    /// Finds the app on this PC. Gets the path of a launcher that was running.
    pub find: fn(Option<&str>) -> Option<Start>,
    /// Record it in the history when a window stops responding.
    pub freezes: bool,
    /// Show whether Vanguard is running.
    pub vanguard: bool,
    /// What else closes, or stays, with this app.
    pub about: &'static str,
}

pub static APPS: [&App; 2] = [&league::APP, &mobalytics::APP];
pub const N: usize = APPS.len();
/// The app that Ctrl+Alt+F10 closes.
pub const SHORTCUT: usize = 0;

fn file(p: impl AsRef<Path>) -> Option<PathBuf> { let p = p.as_ref(); (p.is_absolute() && p.is_file()).then(|| p.to_path_buf()) }
/// A path that starts with an environment variable, such as `LOCALAPPDATA`.
fn under(var: &str, rest: &str) -> Option<PathBuf> { Some(PathBuf::from(std::env::var_os(var)?).join(rest)) }
