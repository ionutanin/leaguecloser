# Text for the Microsoft Store

For the submission in Partner Center. Not part of the app.

**Name:** League Closer

**Category:** Utilities & tools

**Description**

> See what slows your PC down, and close what games leave running.
>
> League Closer shows the free CPU, memory and disk space and the GPU temperature of your PC. It lists the processes of League of Legends, the Riot Client and Mobalytics, and other open apps with what they use. One click closes them, and one click starts them again.
>
> - Asks a second time before it closes a running match
> - Stays in the tray and uses very little itself
> - Never touches Riot Vanguard, the game's memory or its files
> - No ads, no account, no data collected
>
> League Closer is an independent project. It is not made, endorsed or sponsored by Riot Games, Mobalytics or Overwolf. League of Legends and Riot Games are trademarks of Riot Games, Inc.

**Why it needs `runFullTrust`**

> League Closer is an ordinary desktop program (Win32, written in Rust). It lists the processes of the signed-in user, shows their CPU and memory use, and ends the ones the user chooses. That needs normal desktop rights. It never asks for administrator rights, installs no driver or service, and does not read or change the memory of other programs.

**Notes for the testers**

> No account is needed. Without League of Legends or Mobalytics installed, their cards say "Not found on this PC", and everything else can be tested: CPU, memory, disk, and "Other open apps", where for example Notepad can be closed. X hides the window to the tray. To quit, right-click the tray icon and choose Quit. "Start with Windows" is off until the user confirms it in the box at the first start.

**Also needed**

- Privacy policy, as a web address. Every desktop program needs one, even when it collects nothing.
- At least one picture of the window, 1366 x 768 or larger. Without the logos of others, so from the Store version.
- The questions for the age rating.
