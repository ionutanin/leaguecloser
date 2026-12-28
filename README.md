# League Closer

A small Windows app that shows what League of Legends and Mobalytics use, closes everything they leave running, and warns when a full disk is what makes games stall. It waits near the clock and uses next to nothing there.

**Download:** [leaguecloser.devx.ro](https://leaguecloser.devx.ro/), for Windows 10 and 11, 64-bit. One file, nothing to install.

![The League Closer window](web/src/assets/screenshot.png)

## Is it safe?

- **It collects no data.** No account, no ads, no tracking. It goes online only to ask `leaguecloser.devx.ro` for a newer version: see `src/update.rs` and `fetch` in `src/sys.rs`.
- **Settings and history stay on your PC**, in `%LOCALAPPDATA%\LeagueCloser`.
- **Updates are signed.** The app refuses one that does not match the key in `assets/update-key.txt`, and it only updates when you click.
- **Riot Vanguard is never closed**, and the memory of a game is never touched. `src/rules.rs` decides what belongs to which app and what is left alone, with a test for each case.
- **It needs no administrator rights** for normal use.

To check your download, compare its SHA-256 with the one on the website:

```powershell
Get-FileHash .\LeagueCloser-*.exe
```

## Build it yourself

You need Windows, [Rust](https://rustup.rs/) and the C++ build tools of Visual Studio.

```powershell
cargo test
cargo build --release
```

The result is `target\release\LeagueCloser.exe`. It will not have the same SHA-256 as the download, because that depends on the exact versions of the build tools.

| Folder | What is in it |
|---|---|
| `src` | The app. `src/apps` has one file for each app it knows |
| `assets` | Icons, fonts and the public key for updates |
| `tools` | Testing, signing and uploading a version |
| `web` | The download page, made with Astro |

## Names and licences

League Closer is not made or endorsed by Riot Games, Mobalytics or Overwolf. Their names and logos belong to them. The font is [Inter](https://github.com/rsms/inter), under the SIL Open Font License in `assets/Inter-LICENSE.txt`.
