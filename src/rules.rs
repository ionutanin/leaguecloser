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

/// Parts of Windows outside its own folder, and anti-cheats. Closing those breaks something or looks like cheating.
#[cfg(not(feature = "side-by-side"))]
const KEEP: [&str; 15] = [r"\windows defender", r"\windows security", r"\windowsapps\microsoftwindows.", r"\windowsapps\microsoft.windows.", r"\microsoft\edgewebview\", r"\common files\microsoft shared\",
    "easyanticheat", "easy anti-cheat", "battleye", "anticheat", "anti-cheat", r"\faceit ac\", "punkbuster", r"\gameguard\", r"\xigncode"];
/// Ending these halfway could break the app they work on.
#[cfg(not(feature = "side-by-side"))]
const BUSY: [&str; 6] = ["setup", "install", "unins", "updater", "update.exe", "upgrad"];
/// Riot's games when they are not in its own folder. Their files do not all name Riot as the maker.
#[cfg(not(feature = "side-by-side"))]
const RIOT: [&str; 8] = [r"\riot games\", r"\riot client\", r"\valorant\", r"\league of legends", r"\teamfight tactics", r"\2xko\", r"\lor\live\", r"\legends of runeterra"];
#[cfg(not(feature = "side-by-side"))]
const RIOT_FILES: [&str; 7] = ["riot", "valorant", "league", "tftclient", "lor.exe", "2xko", "lion-"];
/// The second check, on who made the file. Reading that takes longer, so it only follows on `other`.
pub fn maker(company: &str) -> bool { let c = company.to_lowercase(); !["riot games", "easyanticheat", "easy anti-cheat", "battleye", "faceit"].iter().any(|m| c.contains(m)) }

/// Whether this may be listed under the other open apps, and closed from there. Without a readable path, never.
#[cfg(not(feature = "side-by-side"))]
pub fn other(path: &str) -> bool {
    let p = norm(Some(path));
    let n = p.rsplit('\\').next().unwrap_or("");
    // Nothing from Riot: what may be closed there is on a card, and the rest, such as Valorant, is no target at all.
    let riot = RIOT.iter().any(|w| p.contains(w)) || RIOT_FILES.iter().any(|w| n.starts_with(w));
    // A short name such as `RIOTGA~1` hides which folder it is. Installers can run as `.tmp`.
    n.len() > 4 && n.ends_with(".exe") && !p.contains('~') && p.get(1..).is_some_and(|p| p.starts_with(":\\") && !p.starts_with(r":\windows\")) && classify(n, Some(&p)) == Kind::Other
        && !riot && !KEEP.iter().any(|w| p.contains(w)) && !BUSY.iter().any(|w| n.contains(w))
}
#[cfg(feature = "side-by-side")]
pub fn other(path: &str) -> bool { path.rsplit('\\').next().is_some_and(|n| n.starts_with("LcOther")) }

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
    #[test]
    fn other_apps() {
        for p in [r"C:\Program Files\Google\Chrome\Application\chrome.exe", r"C:\Users\x\AppData\Local\Discord\app-1.0.9\Discord.exe", r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe",
            r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.2_x64__zpdnekdrzrea0\Spotify.exe", r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_11.2_x64__8wekyb3d8bbwe\Notepad\Notepad.exe",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", r"D:\Games\Some Game\game.exe", r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE", "D:/tools/Tool.exe"] { assert!(other(p), "{p}"); }
        for p in [
            // Vanguard, Riot and Valorant, wherever they are.
            r"C:\Program Files\Riot Vanguard\vgtray.exe", r"C:\Program Files\Riot Vanguard\anything.exe", r"D:\Elsewhere\vgc.exe", r"D:\Elsewhere\VGM.EXE", r"C:\Riot Games\VALORANT\live\VALORANT.exe",
            r"C:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe", r"D:\Elsewhere\VALORANT-Win64-Shipping.exe", r"C:\Riot Games\Something New\game.exe", r"D:\Elsewhere\RiotClientServices.exe",
            r"D:\Games\LoR\live\Game\LoR.exe", r"D:\Games\2XKO\live\Lion\Binaries\Win64\Lion-Win64-Shipping.exe", r"D:\Games\Teamfight Tactics\Live\TFTClient-Win64-Shipping.exe", r"D:\Games\Teamfight Tactics\Live\anything.exe", r"C:\RIOTGA~1\LoR\x.exe", r"C:\PROGRA~1\WINDOW~1\x.exe",
            // On a card already.
            r"C:\Riot Games\League of Legends\Game\League of Legends.exe", r"D:\Games\LoL\LeagueClientUx.exe", r"C:\Program Files (x86)\Overwolf\Overwolf.exe", r"C:\Users\x\AppData\Local\Programs\mobalytics-desktop\Mobalytics.exe",
            // This app, also another copy of it.
            r"C:\Projects\LeagueCloser\dist\LeagueCloser-1.6.0.exe",
            // Windows.
            r"C:\Windows\explorer.exe", r"C:\WINDOWS\System32\svchost.exe", r"C:\Windows\SystemApps\Microsoft.Windows.Search_cw5n1h2txyewy\SearchApp.exe", r"C:\Program Files\Windows Defender\MsMpEng.exe", r"C:\ProgramData\Microsoft\Windows Defender\Platform\4.18\MsMpEng.exe",
            r"C:\Program Files\WindowsApps\MicrosoftWindows.Client.WebExperience_424_x64__cw5n1h2txyewy\Dashboard\Widgets.exe", r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\130.0\msedgewebview2.exe",
            // Other anti-cheats.
            r"C:\Program Files (x86)\EasyAntiCheat_EOS\EasyAntiCheat_EOS.exe", r"C:\Program Files (x86)\Common Files\BattlEye\BEService.exe", r"C:\Program Files\FACEIT AC\faceitclient.exe",
            // Halfway through changing an app.
            r"C:\Users\x\Downloads\ChromeSetup.exe", r"C:\Users\x\AppData\Local\Discord\Update.exe", r"C:\Program Files\Tool\unins000.exe", r"C:\Users\x\AppData\Local\Temp\is-A1B2C.tmp\Git-2.47-64-bit.tmp", r"C:\Program Files (x86)\WindowsInstallationAssistant\Windows10UpgraderApp.exe", r"D:\Game\GameGuard\GameMon.des",
            // No usable path.
            "", "chrome.exe", r"\\server\share\tool.exe", r"\Device\Mup\tool.exe", r"C:\", r"C:\Program Files\\",
        ] { assert!(!other(p), "{p}"); }
        for (c, ok) in [("Riot Games, Inc.", false), ("RIOT GAMES", false), ("BattlEye Innovations e.K.", false), ("Google LLC", true), ("Epic Games, Inc.", true), ("", true)] { assert_eq!(maker(c), ok, "{c}"); }
        // Whatever an app claims now or later is never listed twice.
        for n in VANGUARD { assert!(!other(&format!(r"C:\x\{n}"))); }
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
