//! Decides which app a process belongs to, and which processes are never touched. The last word on safety.
use crate::apps::APPS;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { /** Number in `APPS`. */ App(usize), Vanguard, Other }

#[cfg_attr(feature = "side-by-side", allow(dead_code))]
const VANGUARD: [&str; 3] = ["vgc.exe", "vgtray.exe", "vgm.exe"];

#[cfg_attr(feature = "side-by-side", allow(dead_code))]
fn norm(path: Option<&str>) -> String { path.unwrap_or("").replace('/', "\\").to_lowercase() }

/// The development copy only knows its own dummy processes, so testing it can never end anything real.
#[cfg(feature = "side-by-side")]
pub fn classify(name: &str, _: Option<&str>) -> Kind {
    // `LcTest` and the first four letters of the app, such as `LcTestMoba.exe`. Anything else counts as the first app.
    let Some(rest) = name.strip_prefix("LcTest") else { return Kind::Other };
    Kind::App(APPS.iter().position(|a| a.name.get(..4).is_some_and(|n| rest.starts_with(n))).unwrap_or(0))
}
#[cfg(feature = "side-by-side")]
pub fn is_match(name: &str, _: Option<&str>) -> bool { name == "LcTestMatch.exe" }

#[cfg(not(feature = "side-by-side"))]
pub fn classify(name: &str, path: Option<&str>) -> Kind {
    let n = name.to_lowercase();
    let p = norm(path);
    // Vanguard always wins, whatever an app claims.
    if VANGUARD.contains(&n.as_str()) || p.contains("\\riot vanguard\\") { return Kind::Vanguard; }
    // Neither can an app ever claim a part of Windows.
    if p.get(1..).is_some_and(|p| p.starts_with(":\\windows\\")) { return Kind::Other; }
    APPS.iter().position(|a| (a.owns)(&n, &p)).map_or(Kind::Other, Kind::App)
}

/// Ending this one would lose a match, so it asks for a second click.
#[cfg(not(feature = "side-by-side"))]
pub fn is_match(name: &str, path: Option<&str>) -> bool { let (n, p) = (name.to_lowercase(), norm(path)); APPS.iter().any(|a| (a.risky)(&n, &p)) }

pub fn label(app: usize, name: &str) -> String { (APPS[app].label)(&name.to_lowercase()).map_or_else(|| name.trim_end_matches(".exe").to_string(), Into::into) }
/// For places that only know the name, such as the history.
pub fn any_label(name: &str) -> String { label(APPS.iter().position(|a| (a.label)(&name.to_lowercase()).is_some()).unwrap_or(0), name) }

#[cfg(all(test, not(feature = "side-by-side")))]
mod tests {
    use super::*;
    const LOL: Kind = Kind::App(0);
    const MOBA: Kind = Kind::App(1);
    #[test]
    fn rules() {
        use Kind::*;
        for (n, p, k) in [
            ("LeagueClient.exe", Some(r"C:\Riot Games\League of Legends\LeagueClient.exe"), LOL),
            ("anything.exe", Some(r"D:\Riot Games\Teamfight Tactics\anything.exe"), LOL),
            ("League of Legends.exe", None, LOL),
            ("RiotClientCrashHandler.exe", None, LOL),
            ("vgc.exe", None, Vanguard),
            ("VGTRAY.exe", Some(r"C:\Program Files\Riot Vanguard\vgtray.exe"), Vanguard),
            ("vgc.exe", Some(r"C:\Riot Games\vgc.exe"), Vanguard),
            ("log-uploader.exe", Some(r"C:\Program Files\Riot Vanguard\log-uploader.exe"), Vanguard),
            ("LeagueClientUx.exe", Some(r"D:\Games\LoL\LeagueClientUx.exe"), LOL),
            ("LeagueClientHelper.exe", Some(r"C:\Tools\LeagueClientHelper.exe"), Other),
            ("VALORANT-Win64-Shipping.exe", Some(r"C:\Riot Games\VALORANT\live\VALORANT-Win64-Shipping.exe"), Other),
            ("tool.exe", Some("D:/Riot Games/Riot Client/tool.exe"), LOL),
            ("Riot Client.exe", None, LOL),
            ("chrome.exe", Some(r"C:\Program Files\Google\chrome.exe"), Other),
            ("notes.exe", Some(r"C:\Users\x\Riot Games notes\notes.exe"), Other),
            ("LeagueCloser.exe", Some(r"C:\Users\x\Desktop\LeagueCloser.exe"), Other),
            // Mobalytics, Overwolf and what runs in it.
            ("Mobalytics.exe", Some(r"C:\Users\x\AppData\Local\Programs\mobalytics-desktop\Mobalytics.exe"), MOBA),
            ("moba-cap.exe", Some(r"C:\Users\x\AppData\Local\Programs\mobalytics-desktop\resources\data\plugins\moba-cap\1.0.0\moba-cap.exe"), MOBA),
            ("OverwolfBrowser.exe", Some(r"C:\Program Files (x86)\Overwolf\0.319.0.6\OverwolfBrowser.exe"), MOBA),
            ("OverwolfHelper64.exe", None, MOBA),
            ("Overwolf.exe", Some(r"D:\Apps\OW\Overwolf.exe"), MOBA),
            ("ow-obs.exe", Some(r"C:\Users\x\AppData\Local\Overwolf\Extensions\abc\319.0.2\obs\bin\64bit\ow-obs.exe"), MOBA),
            ("Outplayed.exe", Some(r"C:\Users\x\AppData\Local\Overwolf\PackagesCache\abc\Outplayed.exe"), MOBA),
            ("anything.exe", Some(r"C:\Program Files\Overwolf\anything.exe"), MOBA),
            ("OverwolfHelper.exe", Some(r"C:\Program Files (x86)\Common Files\Overwolf\0.319.0.6\OverwolfHelper.exe"), MOBA),
            ("ow-overlay.exe", Some(r"C:\Program Files (x86)\Common Files\Overwolf\0.319.0.6\ow-overlay.exe"), MOBA),
            // Another app's own copy of the overlay.
            ("ow-overlay.exe", Some(r"C:\Users\x\AppData\Local\Programs\other-app\ow-overlay.exe"), Other),
            ("ow-overlay.exe", None, Other),
            ("elevate.exe", Some(r"C:\Users\x\AppData\Local\Programs\mobalytics-desktop\resources\elevate.exe"), Other),
            // Installers, updaters and files that only have the name in their path.
            ("OverwolfUpdater.exe", Some(r"C:\Program Files (x86)\Common Files\Overwolf\OverwolfUpdater.exe"), Other),
            ("OverwolfUpdater.exe", None, Other),
            ("OverwolfSetup.exe", Some(r"C:\ProgramData\Overwolf\Setup\0.319.0.6\OverwolfSetup.exe"), Other),
            ("OWUninstaller.exe", Some(r"C:\Program Files (x86)\Overwolf\OWUninstaller.exe"), Other),
            ("Uninstall Mobalytics.exe", Some(r"C:\Users\x\AppData\Local\Programs\mobalytics-desktop\Uninstall Mobalytics.exe"), Other),
            ("notes.exe", Some(r"C:\Users\x\Documents\overwolf\notes.exe"), Other),
            ("obs64.exe", Some(r"C:\Program Files\obs-studio\bin\64bit\obs64.exe"), Other),
            // Windows itself is never touched, whatever the name.
            ("overwolf.exe", Some(r"C:\Windows\System32\overwolf.exe"), Other),
            ("LeagueClient.exe", Some(r"C:\Windows\LeagueClient.exe"), Other),
        ] { assert_eq!(classify(n, p), k, "{n} {p:?}"); }
        assert!(!is_match("Mobalytics.exe", None)); assert!(!is_match("Overwolf.exe", None));
        assert!(is_match("League of Legends.exe", None));
        assert!(is_match("x.exe", Some(r"C:\Riot Games\Teamfight Tactics\Live\x.exe")));
        // Everything that counts as a TFT process is protected as a match, whatever the folder is called exactly.
        let pbe = Some(r"C:\Riot Games\Teamfight Tactics (PBE)\Live\x.exe");
        assert_eq!(classify("x.exe", pbe), LOL); assert!(is_match("x.exe", pbe));
        assert!(!is_match("CrashHandler.exe", Some(r"C:\Riot Games\Teamfight Tactics\Live\CrashHandler.exe")));
        assert!(!is_match("VALORANT-Win64-Shipping.exe", Some(r"C:\Riot Games\VALORANT\live\VALORANT-Win64-Shipping.exe")));
        assert!(!is_match("LeagueClient.exe", Some(r"C:\Riot Games\League of Legends\LeagueClient.exe")));
    }
    /// Holds for every app that is added later as well.
    #[test]
    fn no_app_claims_vanguard_or_another_apps_process() {
        for n in VANGUARD { for a in APPS { assert!(!(a.owns)(n, ""), "{} claims {n}", a.name); } }
        for (n, p) in [("leagueclient.exe", ""), ("riotclientservices.exe", ""), ("overwolf.exe", ""), ("mobalytics.exe", ""), ("explorer.exe", ""), ("svchost.exe", ""), ("discord.exe", ""), ("", ""),
            ("x.exe", r"c:\riot games\league of legends\x.exe"), ("x.exe", r"c:\riot games\riot client\x.exe"), ("x.exe", r"c:\program files (x86)\overwolf\x.exe"), ("x.exe", r"c:\users\x\appdata\local\programs\mobalytics-desktop\x.exe")] {
            let owners = APPS.iter().filter(|a| (a.owns)(n, p)).count();
            assert!(owners <= 1, "{n} belongs to {owners} apps");
        }
        for n in ["explorer.exe", "svchost.exe", "dwm.exe", "discord.exe", "steam.exe", "leaguecloser.exe", ""] { assert_eq!(classify(n, None), Kind::Other, "{n}"); }
    }
}
