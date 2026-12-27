//! Mobalytics, as its own app and as an Overwolf app, together with Overwolf and everything that runs in it, such as Outplayed.
use super::*;

const OVERWOLF: [&str; 4] = [r":\program files (x86)\overwolf\", r":\program files\overwolf\", r":\program files (x86)\common files\overwolf\", r"\appdata\local\overwolf\"];
const OWN: &str = r"\programs\mobalytics-desktop\";
/// Exact names, for custom install folders and for processes whose path cannot be read.
/// `ow-overlay.exe` is not among them: other apps can bring their own copy.
const NAMES: [&str; 7] = ["mobalytics.exe", "overwolf.exe", "overwolflauncher.exe", "overwolfbrowser.exe", "overwolfhelper.exe", "overwolfhelper64.exe", "outplayed.exe"];
/// Ending an installer, an updater or an uninstaller halfway could break the app.
const LEAVE: [&str; 5] = ["uninstall", "setup", "updater", "cleanup", "elevate"];

pub static APP: App = App {
    name: "Mobalytics",
    icon: include_str!("../../assets/icons/mobalytics.svg"),
    color: [150, 130, 255],
    owns: |n, p| !LEAVE.iter().any(|w| n.contains(w)) && (NAMES.contains(&n) || p.contains(OWN) || OVERWOLF.iter().any(|f| p.contains(f))),
    risky: |_, _| false,
    label: |n| Some(match n {
        "mobalytics.exe" => "Mobalytics",
        "overwolf.exe" => "Overwolf",
        "overwolfbrowser.exe" => "Overwolf app window",
        "outplayed.exe" => "Outplayed",
        "ow-overlay.exe" => "Overwolf overlay",
        "ow-obs.exe" | "owobs-ffmpeg-mux.exe" => "Outplayed recorder",
        "moba-cap.exe" => "Mobalytics recorder",
        _ if n.contains("crashhandler") => "Crash handler",
        _ if n.starts_with("overwolfhelper") => "Overwolf helper",
        _ => return None,
    }),
    rank: |n| match n { "mobalytics.exe" => 0, "overwolf.exe" => 1, _ => 2 },
    launchers: &["Mobalytics.exe", "Overwolf.exe"],
    find,
    freezes: false,
    vanguard: false,
    about: "Closes Overwolf and its apps too, such as Outplayed",
};

/// The version that was running, or else the one that needs no Overwolf, because that one is lighter.
fn find(seen: Option<&str>) -> Option<Start> {
    let own = || Some(Start { exe: file(under("LOCALAPPDATA", r"Programs\mobalytics-desktop\Mobalytics.exe")?)?, args: "" });
    let overwolf = || {
        under("LOCALAPPDATA", r"Overwolf\Extensions\kccgdmdllebbgifgafjfmcjdgmhoknfhjdnobcho").filter(|p| p.is_dir())?;
        // Next to the running Overwolf.exe or one folder up, because that one can be in a folder per version.
        let near = seen.filter(|p| p.to_lowercase().ends_with(r"\overwolf.exe")).and_then(|p| Path::new(p).ancestors().skip(1).take(2).find_map(|d| file(d.join("OverwolfLauncher.exe"))));
        Some(Start { exe: under("ProgramFiles(x86)", r"Overwolf\OverwolfLauncher.exe").and_then(file).or(near)?, args: "-launchapp kccgdmdllebbgifgafjfmcjdgmhoknfhjdnobcho" })
    };
    if seen.is_some_and(|p| p.to_lowercase().ends_with(r"\overwolf.exe")) { overwolf().or_else(own) } else { own().or_else(overwolf) }
}
