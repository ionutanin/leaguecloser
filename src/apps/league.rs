//! League of Legends, Teamfight Tactics and the Riot Client.
use super::*;

/// Only these folders under "Riot Games" are ours. Valorant and other Riot games are left alone.
const FOLDERS: [&str; 3] = ["league of legends", "teamfight tactics", "riot client"];
/// Exact names, for custom install folders and for processes whose path cannot be read.
const NAMES: [&str; 11] = ["league of legends.exe", "leagueclient.exe", "leagueclientux.exe", "leagueclientuxrender.exe", "leaguecrashhandler.exe", "leaguecrashhandler64.exe",
    "riot client.exe", "riotclientservices.exe", "riotclientux.exe", "riotclientuxrender.exe", "riotclientcrashhandler.exe"];

pub static APP: App = App {
    name: "League of Legends",
    icon: include_str!("../../assets/icons/league.svg"),
    color: [226, 190, 120],
    owns: |n, p| NAMES.contains(&n) || in_riot_games(p).is_some_and(|rest| FOLDERS.iter().any(|f| rest.starts_with(f))),
    // A running game, as opposed to the launcher around it.
    risky: |n, p| n == "league of legends.exe" || (in_riot_games(p).is_some_and(|rest| rest.starts_with("teamfight tactics")) && !n.contains("crash")),
    label: |n| Some(match n {
        "league of legends.exe" => "League match",
        "leagueclient.exe" => "League client",
        "leagueclientux.exe" => "League client window",
        "leagueclientuxrender.exe" => "League client renderer",
        "riotclientservices.exe" | "riot client.exe" => "Riot Client",
        _ if n.contains("crashhandler") => "Crash handler",
        _ => return None,
    }),
    rank: |n| if n.starts_with("league") { 0 } else { 1 },
    launchers: &["RiotClientServices.exe"],
    find,
    freezes: true,
    vanguard: true,
    about: "Vanguard is left alone.",
};

/// The part of a path after the Riot Games folder.
fn in_riot_games(p: &str) -> Option<&str> { p.split_once("\\riot games\\").map(|s| s.1) }

/// Starts League the way its own shortcut does.
fn find(seen: Option<&str>) -> Option<Start> {
    let ok = |p: PathBuf| file(p).filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("RiotClientServices.exe")));
    let listed = || {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(under("ProgramData", r"Riot Games\RiotClientInstalls.json")?).ok()?).ok()?;
        ["rc_live", "rc_default"].iter().filter_map(|k| v.get(k)?.as_str()).find_map(|p| ok(p.replace('/', "\\").into()))
    };
    // Where Riot itself says it is comes first: any program can call itself RiotClientServices.exe.
    let exe = listed().or_else(|| ok(r"C:\Riot Games\Riot Client\RiotClientServices.exe".into())).or_else(|| ok(seen?.into()))?;
    Some(Start { exe, args: "--launch-product=league_of_legends --launch-patchline=live" })
}
