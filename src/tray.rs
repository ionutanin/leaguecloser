//! Tray icon and global shortcut. They live on their own thread and talk straight to the
//! worker, so they keep working while the window is hidden.
use crate::{apps::{APPS, SHORTCUT}, guard::Source, worker::{Cmd, View}};
use eframe::egui::Context;
use std::sync::Arc;
/// What the tray needs from the rest of the app.
pub struct Hooks { pub send: Box<dyn Fn(Cmd) + Send + Sync>, pub view: Box<dyn Fn() -> Arc<View> + Send + Sync> }

/// Empty until the window is made, which is only at the first opening when Windows started the app.
static CTX: std::sync::OnceLock<Context> = std::sync::OnceLock::new();
pub fn attach(ctx: Context) { let _ = CTX.set(ctx); }
/// Redraws, unless nobody can see it. Showing the window again always redraws.
pub fn redraw() { if let (false, Some(c)) = (hidden(), CTX.get()) { c.request_repaint(); } }

/// One frame instead of the two that egui draws by default. Enough when only numbers changed.
pub fn redraw_once() { if let (false, Some(c)) = (hidden(), CTX.get()) { c.request_repaint_after(std::time::Duration::from_millis(1)); } }

#[cfg(windows)]
mod imp {
    use super::*;
    use std::mem::{size_of, zeroed};
    use std::ptr::{null, null_mut};
    use std::sync::{atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst}, mpsc, Condvar, Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use windows_sys::{w, Win32::{Foundation::*, System::{LibraryLoader::GetModuleHandleW, Threading::{CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize}}, UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*}}};

    static HOOKS: OnceLock<Hooks> = OnceLock::new();
    static TRAY: AtomicIsize = AtomicIsize::new(0);
    static MAIN: AtomicIsize = AtomicIsize::new(0);
    static ICON: AtomicBool = AtomicBool::new(false);
    static TRIES: AtomicU32 = AtomicU32::new(0);
    static HIDDEN: AtomicBool = AtomicBool::new(false);
    static KEY: AtomicU32 = AtomicU32::new(0);
    static CREATED: AtomicU32 = AtomicU32::new(0);
    static ARMED: Mutex<Option<Instant>> = Mutex::new(None);
    /// Set when the window is asked for before there is one.
    static OPEN: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
    #[cfg(not(feature = "side-by-side"))]
    const CLASS: *const u16 = w!("LeagueCloserTray");
    #[cfg(not(feature = "side-by-side"))]
    const MUTEX: *const u16 = w!("Local\\LeagueCloserSingleInstance");
    #[cfg(feature = "side-by-side")]
    const CLASS: *const u16 = w!("LeagueCloserTrayTest");
    #[cfg(feature = "side-by-side")]
    const MUTEX: *const u16 = w!("Local\\LeagueCloserTest");
    const CLICK: u32 = WM_APP + 1;
    const SHOW: u32 = WM_APP + 2;
    const RETRY: usize = 1;
    // Menu entries. The number of the app is added to the first two.
    const CLOSE: usize = 100;
    const START: usize = 200;
    const QUIT: usize = 2;

    /// False when another copy is already running; that copy is brought to the front, unless `quiet`.
    pub fn first_instance(wait: bool, quiet: bool) -> bool {
        unsafe {
            for i in 0.. {
                let h = CreateMutexW(null(), 1, MUTEX);
                if !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS { return true; } // held until exit
                if !h.is_null() { CloseHandle(h); }
                // After "Restart as administrator" the old copy needs a moment to leave.
                if !wait || i >= 20 { break; }
                std::thread::sleep(Duration::from_millis(150));
            }
            if quiet { return false; }
            let t = FindWindowW(CLASS, null());
            AllowSetForegroundWindow(ASFW_ANY);
            if t.is_null() || PostMessageW(t, SHOW, 0, 0) == 0 { crate::sys::alert("League Closer is already running. Look for its icon near the clock."); }
            false
        }
    }

    fn put(dst: &mut [u16], s: &str) { let n = dst.len() - 1; for (d, c) in dst[..n].iter_mut().zip(s.encode_utf16()) { *d = c; } }
    unsafe fn data() -> NOTIFYICONDATAW { let mut d: NOTIFYICONDATAW = zeroed(); d.cbSize = size_of::<NOTIFYICONDATAW>() as u32; d.hWnd = TRAY.load(SeqCst) as HWND; d.uID = 1; d }

    unsafe fn add() -> bool {
        let mut d = data();
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = CLICK;
        d.hIcon = LoadIconW(GetModuleHandleW(null()), 1 as *const u16);
        if d.hIcon.is_null() { d.hIcon = LoadIconW(null_mut(), IDI_APPLICATION); }
        put(&mut d.szTip, concat!("League Closer ", env!("CARGO_PKG_VERSION")));
        // Adding fails when the icon is already there, but then updating it works.
        Shell_NotifyIconW(NIM_ADD, &d) != 0 || Shell_NotifyIconW(NIM_MODIFY, &d) != 0
    }
    /// Puts the icon in the tray, and keeps trying while Explorer is not ready for it.
    unsafe fn place(h: HWND) {
        let ok = add();
        ICON.store(ok, SeqCst);
        if ok { TRIES.store(0, SeqCst); KillTimer(h, RETRY); return; }
        let n = TRIES.fetch_add(1, SeqCst);
        SetTimer(h, RETRY, if n < 30 { 1000 } else { 30_000 }, None);
        // A hidden window must not be left without an icon to bring it back. While Windows starts, Explorer gets more time.
        if n == if MAIN.load(SeqCst) == 0 { 30 } else { 5 } && hidden() { show(); }
    }
    /// False without a tray icon, such as in the first moments after signing in.
    pub fn notify(text: &str) -> bool {
        if !ICON.load(SeqCst) { return false; }
        unsafe { let mut d = data(); d.uFlags = NIF_INFO; put(&mut d.szInfoTitle, "League Closer"); put(&mut d.szInfo, text); d.dwInfoFlags = NIIF_USER; Shell_NotifyIconW(NIM_MODIFY, &d) != 0 }
    }
    pub fn shortcut() -> Option<String> { match KEY.load(SeqCst) { 0 => None, k => Some(format!("Ctrl+Alt+F{k}")) } }

    pub fn hidden() -> bool { HIDDEN.load(SeqCst) }
    /// Started by Windows: no window, and no graphics driver in memory, until someone wants to see it.
    pub fn start_hidden() { HIDDEN.store(true, SeqCst); }
    pub fn wait_for_open() { let mut open = OPEN.0.lock().unwrap(); while !*open { open = OPEN.1.wait(open).unwrap(); } }

    /// Hides the window to the tray. False when that is not possible, so the caller can close for real:
    /// a window must never vanish without an icon to bring it back.
    pub fn hide() -> bool {
        // Looked up fresh, so it is always the real window and never winit's helper.
        let Some(h) = crate::sys::main_window() else { return false };
        if !ICON.load(SeqCst) { return false; }
        MAIN.store(h, SeqCst);
        HIDDEN.store(true, SeqCst);
        unsafe { ShowWindowAsync(h as HWND, SW_HIDE); }
        after(Job::Hidden);
        static ONCE: AtomicBool = AtomicBool::new(false);
        if !ONCE.swap(true, SeqCst) { notify(&format!("Still running here.{} To quit, right-click this icon.", shortcut().map_or(String::new(), |k| format!(" {k} closes {}.", APPS[SHORTCUT].name)))); }
        true
    }
    /// eframe 0.31 spins at full speed from the moment a redraw is due until the window is painted,
    /// and Windows never paints a hidden window. So while hidden, deliver that paint message here.
    /// Moving or rescaling a hidden window also makes a redraw due, but egui does not know about that one,
    /// so the worker calls this with `always` on every round. Check this again after an eframe upgrade.
    pub fn settle(always: bool) {
        let h = MAIN.load(SeqCst);
        if hidden() && h != 0 && (always || CTX.get().is_some_and(|c| c.has_requested_repaint())) { unsafe { PostMessageW(h as HWND, WM_PAINT, 0, 0); } }
    }
    fn show() {
        // Not hidden yet since the start: the window can still be found by looking.
        let h = match MAIN.load(SeqCst) { 0 => crate::sys::main_window().unwrap_or(0), h => h } as HWND;
        HIDDEN.store(false, SeqCst);
        if h.is_null() { *OPEN.0.lock().unwrap() = true; OPEN.1.notify_all(); return; }
        unsafe { ShowWindowAsync(h, if IsIconic(h) != 0 { SW_RESTORE } else { SW_SHOW }); SetForegroundWindow(h); }
        if let Some(c) = CTX.get() { c.request_repaint(); }
        // The monitor it was on may be gone, or have another resolution by now.
        after(Job::Fit);
    }
    /// What has to happen shortly after the window changed.
    enum Job { Hidden, Fit, Storage, #[cfg(feature = "store")] Startup(Option<bool>), #[cfg(feature = "store")] ShowStartup }
    /// Asks Windows whether the app starts with it, or switches that first.
    #[cfg(feature = "store")]
    pub fn startup(want: Option<bool>) { after(Job::Startup(want)); }
    #[cfg(feature = "store")]
    pub fn show_startup() { after(Job::ShowStartup); }
    /// Opens Windows' storage page, which can take a while.
    pub fn show_storage() { after(Job::Storage); }
    pub fn fit_soon() { after(Job::Fit); }
    /// One thread for all of it, started once: the graphics driver keeps about 70 KB for every thread that ever ran.
    fn after(job: Job) {
        static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();
        let _ = JOBS.get_or_init(|| { let (tx, rx) = mpsc::channel(); std::thread::spawn(move || while let Ok(j) = rx.recv() { run(j); }); tx }).send(job);
    }
    fn run(job: Job) {
        if matches!(job, Job::Storage) { if !crate::sys::open_storage() { notify("Windows did not open its storage page. You can find it in Settings, under System, Storage."); } return; }
        #[cfg(feature = "store")]
        match job { Job::Startup(want) => { crate::store::update(want); return redraw(); } Job::ShowStartup => { crate::sys::open_startup(); return; } _ => {} }
        let hide = matches!(job, Job::Hidden);
        for n in 1..=if hide { 20 } else { 12 } {
            std::thread::sleep(Duration::from_millis(50));
            if hidden() != hide { return; } // changed again, and that brought its own job
            if hide { settle(false); } else if n % 4 == 0 { crate::sys::fit_on_screen(); }
        }
        // Nobody is looking, so give memory that is not in use back to Windows. What is needed comes back by itself.
        if hide { unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX); } }
    }
    pub fn quit() -> ! { unsafe { Shell_NotifyIconW(NIM_DELETE, &data()); } std::process::exit(0) }

    /// Asks for the shortcut a second time before a match is ended.
    pub fn ask_again() {
        *ARMED.lock().unwrap() = Some(Instant::now());
        notify(&format!("A match is running. Press {} again within 5 seconds to end it.", shortcut().unwrap_or_default()));
    }
    fn hotkey() {
        let Some(k) = HOOKS.get() else { return };
        let playing = (k.view)().apps[SHORTCUT].risky();
        let armed = ARMED.lock().unwrap().take().is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if playing && !armed { ask_again(); return; }
        // The worker looks again. It asks if a match has started since the last scan, and says so if nothing is running.
        (k.send)(Cmd::Close(SHORTCUT, Source::Shortcut, armed));
    }

    unsafe fn menu(h: HWND) {
        let Some(k) = HOOKS.get() else { return };
        let v = (k.view)();
        let m = CreatePopupMenu();
        let item = |id: usize, text: &str| { let t: Vec<u16> = text.encode_utf16().chain([0]).collect(); AppendMenuW(m, MF_STRING, id, t.as_ptr()); };
        item(1, "Open League Closer");
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        // Never grayed out: the last scan can be 3 seconds old.
        for (i, a) in APPS.iter().enumerate() {
            item(CLOSE + i, &format!("Close {}{}", a.name, shortcut().filter(|_| i == SHORTCUT).map_or(String::new(), |k| format!("\t{k}"))));
            item(START + i, &format!("{} {}", if v.apps[i].procs.is_empty() { "Start" } else { "Restart" }, a.name));
            AppendMenuW(m, MF_SEPARATOR, 0, null());
        }
        item(QUIT, "Quit");
        let mut p: POINT = zeroed();
        GetCursorPos(&mut p);
        SetForegroundWindow(h); // otherwise the menu does not close when clicking elsewhere
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, h, null());
        PostMessageW(h, WM_NULL, 0, 0);
        DestroyMenu(m);
        // Asked now, because a match may have started while the menu was open.
        let v = (k.view)();
        let sure = |playing: bool| !playing || MessageBoxW(h, w!("A match is running. This will drop you from it. Continue?"), w!("League Closer"), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES;
        let c = c as usize;
        if c == 1 { show() } else if c == QUIT { quit() }
        for (i, a) in v.apps.iter().enumerate() {
            let playing = a.risky();
            if c == CLOSE + i && sure(playing) { (k.send)(Cmd::Close(i, Source::Menu, playing)); }
            if c == START + i && sure(playing) { (k.send)(Cmd::Restart(i, Source::Menu, playing)); }
        }
    }

    unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            CLICK => { match lp as u32 & 0xffff { WM_LBUTTONUP => show(), WM_RBUTTONUP => menu(h), _ => {} } return 0 }
            SHOW => { show(); return 0 }
            WM_HOTKEY => { hotkey(); return 0 }
            // Asked to close, for example by taskkill. Without this window there would be no icon and no way back.
            WM_CLOSE => quit(),
            WM_TIMER if wp == RETRY => { place(h); return 0 }
            // Explorer restarted, so the icon has to be added again.
            m if m != 0 && m == CREATED.load(SeqCst) => { TRIES.store(0, SeqCst); place(h); return 0 }
            _ => {}
        }
        DefWindowProcW(h, msg, wp, lp)
    }

    pub fn start(hooks: Hooks) {
        if HOOKS.set(hooks).is_err() { return; }
        std::thread::spawn(move || unsafe {
            let inst = GetModuleHandleW(null());
            let mut c: WNDCLASSW = zeroed();
            c.lpfnWndProc = Some(proc); c.hInstance = inst; c.lpszClassName = CLASS;
            RegisterClassW(&c);
            CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), SeqCst);
            // Never shown. A real top-level window, because message-only ones miss TaskbarCreated.
            let h = CreateWindowExW(0, CLASS, w!("League Closer tray"), 0, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());
            if h.is_null() { if hidden() { show(); } return; } // no icon will come, so the window must
            // As administrator, Windows blocks messages from normal programs, such as Explorer, unless allowed.
            for m in [SHOW, CREATED.load(SeqCst)] { if m != 0 { ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, null_mut()); } }
            TRAY.store(h as isize, SeqCst);
            place(h);
            for f in [10u32, 9, 8, 7] { if RegisterHotKey(h, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, (VK_F1 as u32) + f - 1) != 0 { KEY.store(f, SeqCst); break; } }
            redraw();
            let mut m: MSG = zeroed();
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
        });
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    pub fn first_instance(_: bool, _: bool) -> bool { true }
    pub fn start_hidden() {}
    pub fn wait_for_open() {}
    pub fn notify(_: &str) -> bool { true }
    pub fn ask_again() {}
    pub fn settle(_: bool) {}
    pub fn hidden() -> bool { false }
    pub fn fit_soon() {}
    pub fn show_storage() {}
    pub fn hide() -> bool { std::env::var_os("TRAY").is_some() }
    pub fn shortcut() -> Option<String> { Some("Ctrl+Alt+F10".into()) }
    pub fn quit() -> ! { std::process::exit(0) }
    pub fn start(h: Hooks) { let _ = (h.view)(); if false { (h.send)(Cmd::Close(SHORTCUT, Source::Shortcut, false)); (h.send)(Cmd::Restart(0, Source::Menu, false)); } let _ = APPS; redraw(); }
}
pub use imp::*;
