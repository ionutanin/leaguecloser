# League Closer

A small Windows app that shows what League of Legends and Mobalytics use, closes everything they leave running, and warns when a full disk is what makes games stall. It waits near the clock and uses next to nothing there.

**Get it**, for Windows 10 and 11, 64-bit:

- **[Microsoft Store](https://apps.microsoft.com/detail/9N5BMR1PFG7G)**, the easiest way: signed by Microsoft, and the Store keeps it up to date.
- **[leaguecloser.devx.ro](https://leaguecloser.devx.ro/)**, as a single .exe with nothing to install.

We offer it nowhere else.

[What is new](CHANGELOG.md) · [Report a problem](https://github.com/ionutanin/leaguecloser/issues) · [VirusTotal report](https://www.virustotal.com/gui/file/d20aaaae77555c3fa17956a913f0534a4ae4cf5a066ac7d5e9a4f49406ae367a)

![The League Closer window](web/src/assets/screenshot.png)

## What it does

- **Closes it all with one click**: League of Legends, TFT, the Riot Client, Mobalytics and Overwolf, including the parts that keep running after you quit.
- **Shows what slows the PC down**: free CPU and RAM, GPU temperature, and the other open apps that use a lot.
- **Warns when a disk is nearly full**, before a game runs out of room and stalls.
- **Stays light**: it waits near the clock and uses next to nothing there.

## Which one?

| | Microsoft Store | The .exe |
|---|---|---|
| Windows warning at the first start | No | Possible |
| Updates | By the Store | By the app, when you click |
| Closes programs that run as administrator | No, it only names them | Yes, after Windows asks you |
| Goes online | Never | Only to look for a newer version |
| Shortcut on the desktop | No, it is in the Start menu | If you want it |
| Shows League and Mobalytics with | Letters | Their logos |
| Needs | Windows 10 version 1809 or newer | Windows 10 or newer |

Only one of them runs at a time. If you change from one to the other, remove the old one first.

## The first start of the .exe

1. Put the file where you want to keep it, then open it.
2. Windows may say that it protected your PC. It says this about new apps that few people have downloaded yet, not because it found something. Choose **More info**, then **Run anyway**.
3. It asks whether to start with Windows and make a shortcut on the desktop. Nothing is set up before you click **Done**.
4. It looks for new versions while its window is open, and only updates when you click.

## Is it safe?

- **It collects no data.** No account, no ads, no tracking. The Store version never goes online. The .exe does so only to ask `leaguecloser.devx.ro` for a newer version: see `src/update.rs` and `fetch` in `src/sys.rs`. Details are in the [privacy policy](https://leaguecloser.devx.ro/privacy).
- **Settings and history stay on your PC**, for the .exe in `%LOCALAPPDATA%\LeagueCloser`.
- **Updates are signed.** The Store checks its own. The .exe refuses one that does not match the key in `assets/update-key.txt`, and it only updates when you click.
- **Nothing is set up without asking.** The first start asks before it makes a shortcut or starts with Windows.
- **Riot Vanguard is never closed**, and the memory of a game is never touched. `src/rules.rs` decides what belongs to which app and what is left alone, with a test for each case. Riot Games has not reviewed or approved the app.
- **It needs no administrator rights** for normal use.

### What virus scanners say

This is about the .exe from the website. The Store version is a different file.

<!-- scan: written by tools/scan.ps1 -->
[VirusTotal](https://www.virustotal.com/gui/file/d20aaaae77555c3fa17956a913f0534a4ae4cf5a066ac7d5e9a4f49406ae367a) checks a file with many scanners at once. For version 1.8.3, on 30 December 2026, 68 of 69 found nothing. 1 raised an alarm: SecureAge.

We believe this alarm is wrong. We reported versions 1.8.2 and 1.8.3 to Microsoft on 29 December 2026. Microsoft checked 1.8.2 and found that it is not malware, and its scanner no longer raises an alarm for 1.8.3.
<!-- /scan -->

The app is new, few people have it, and it does things that harmful programs do too. Here is where to read what each of them does:

| What it does | Why | Where |
|---|---|---|
| Closes other programs | That is what it is for | `src/rules.rs` decides which, `src/sys.rs` does it |
| Starts with Windows | Only if you want it, with a checkbox | `autostart` in `src/sys.rs`, `setup` in `src/ui.rs` |
| Updates itself (not the Store version) | Only when you click, and only with a valid signature | `src/update.rs` |
| Starts apps with normal rights | So that League does not get administrator rights when this app has them | `start` in `src/sys.rs` |

### Is your file the original?

To check an .exe, compare its SHA-256 with the one on the website:

```powershell
Get-FileHash .\LeagueCloser-*.exe
```

## Remove it

**From the Store:** uninstall it in Windows, and everything goes with it.

**The .exe:** switch off **Start with Windows** in the app, choose **Quit** from its icon near the clock, then delete the file and the shortcut. Settings and history are in `%LOCALAPPDATA%\LeagueCloser`, which you can delete too.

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

League Closer is not made or endorsed by Riot Games, Mobalytics or Overwolf. Their names and logos belong to them, as do those of GitHub and VirusTotal. The font is [Inter](https://github.com/rsms/inter), under the SIL Open Font License in `assets/Inter-LICENSE.txt`.
