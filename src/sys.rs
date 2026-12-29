//! Operating system access: list processes, end one, relaunch elevated.
use std::sync::Arc;
/// A running process of one of the apps. Names are worked out once and then shared, so a copy costs next to nothing.
#[derive(Clone, Debug)]
pub struct Raw { pub pid: u32, /** Number in `APPS`. */ pub app: usize, pub name: Arc<str>, pub path: Option<Arc<str>>, /** Readable name. */ pub label: Arc<str>, /** See `App::rank`. */ pub rank: u8, /** Ending it asks for a second click. */ pub risky: bool,
    /// Memory that only this process uses, as Task Manager shows it.
    pub mem: Option<u64>,
    /// (start time, CPU time used), both in 100 ns units.
    pub times: Option<(u64, u64)> }
impl Raw {
    pub fn new(pid: u32, app: usize, name: &str, path: Option<&str>) -> Self {
        Raw { pid, app, name: name.into(), path: path.map(Into::into), label: crate::rules::label(app, name).into(), rank: (crate::apps::APPS[app].rank)(&name.to_lowercase()), risky: crate::rules::is_match(name, path), mem: None, times: None }
    }
}
/// Whole-PC counters. CPU values are cumulative, in 100 ns units over all cores.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pc { pub idle: u64, pub total: u64, pub mem_free: u64, pub mem_total: u64 }
/// What a program says about itself.
#[derive(Clone, Default, Debug)]
pub struct Program { /** Such as "Google Chrome", as Task Manager shows it. */ pub name: Option<String>, pub maker: String }
#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum EndError { Denied, Failed(u32) }

use crate::detail::{Chain, Chains, Probe, RawThread};
use crate::disks::Disk;
use crate::others::Loose;

#[cfg(windows)]
#[allow(non_upper_case_globals)] // constant names come from Windows
mod imp {
    use super::*;
    use crate::rules::{classify, Kind};
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::{Foundation::*, System::{SystemInformation::*, Threading::*}};

    fn wide(s: &[u16]) -> String { String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())]) }

    fn ft(f: FILETIME) -> u64 { ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64 }

    pub fn pc() -> Option<Pc> {
        unsafe {
            let (mut i, mut k, mut u): (FILETIME, FILETIME, FILETIME) = (zeroed(), zeroed(), zeroed());
            let mut m: MEMORYSTATUSEX = zeroed();
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GetSystemTimes(&mut i, &mut k, &mut u) == 0 || GlobalMemoryStatusEx(&mut m) == 0 { return None; }
            // Kernel time already includes idle time.
            Some(Pc { idle: ft(i), total: ft(k) + ft(u), mem_free: m.ullAvailPhys, mem_total: m.ullTotalPhys })
        }
    }

    /// The drives built into the PC, with the space this user can still fill. A sleeping drive can take seconds to answer.
    pub fn disks() -> Vec<Disk> {
        // Test copy: a file with a drive per line, as letter, free GB and total GB, and the page file as the letter "page".
        #[cfg(feature = "side-by-side")]
        if let Some(t) = std::env::var_os("LC_DISKS").and_then(|f| std::fs::read_to_string(f).ok()) {
            return t.lines().filter(|l| !l.starts_with("page")).filter_map(|l| { let mut p = l.split_whitespace(); let gb = |p: Option<&str>| Some((p?.parse::<f64>().ok()? * 1073741824.0) as u64); let c = p.next()?.chars().next()?; Some(Disk { letter: c, free: gb(p.next())?, total: gb(p.next())? }) }).collect();
        }
        use windows_sys::Win32::Storage::FileSystem::*;
        const FIXED: u32 = 3;
        let all = unsafe { GetLogicalDrives() };
        (0..26u8).filter(|i| all >> i & 1 == 1).filter_map(|i| {
            let root = [(b'A' + i) as u16, b':' as u16, b'\\' as u16, 0];
            let (mut free, mut total) = (0, 0);
            (unsafe { GetDriveTypeW(root.as_ptr()) == FIXED && GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) != 0 }).then_some(Disk { letter: (b'A' + i) as char, free, total })
        }).collect()
    }
    /// How much disk space Windows has set aside to use as extra memory.
    pub fn page_file() -> u64 {
        #[cfg(feature = "side-by-side")]
        if let Some(t) = std::env::var_os("LC_DISKS").and_then(|f| std::fs::read_to_string(f).ok()) {
            return t.lines().find_map(|l| l.strip_prefix("page ")?.trim().parse::<u64>().ok()).unwrap_or(0) << 30;
        }
        unsafe {
            let mut m: MEMORYSTATUSEX = zeroed();
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut m) == 0 { 0 } else { m.ullTotalPageFile.saturating_sub(m.ullTotalPhys) }
        }
    }
    /// The page of Windows' own settings that shows what takes up the space. Not on the UI thread.
    /// Never as administrator: any program can change what `ms-settings` opens for this user, and would get those rights.
    pub fn open_storage() -> bool { open_settings(windows_sys::w!("ms-settings:storagesense")) }
    /// Where Windows keeps what starts with it.
    #[cfg(feature = "store")]
    pub fn open_startup() -> bool { open_settings(windows_sys::w!("ms-settings:startupapps")) }
    fn open_settings(page: *const u16) -> bool {
        use windows_sys::Win32::System::Com::*;
        if cfg!(feature = "side-by-side") || unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } != 0 { return true; }
        unsafe {
            let com = CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) >= 0;
            let ok = windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), windows_sys::w!("open"), page, std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) as isize > 32;
            if com { CoUninitialize(); }
            ok
        }
    }

    unsafe fn image_path(h: HANDLE) -> Option<String> {
        let mut buf = [0u16; 2048];
        let mut len = buf.len() as u32;
        (QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }

    unsafe fn started(h: HANDLE) -> Option<u64> {
        let (mut c, mut x, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) = (zeroed(), zeroed(), zeroed(), zeroed());
        (GetProcessTimes(h, &mut c, &mut x, &mut k, &mut u) != 0).then(|| ft(c))
    }

    /// Finds the processes of all apps. Windows lists everything in one call, with CPU time and memory, so no process
    /// is opened for that. Only a process that was not there before is opened, once, to ask where its file is.
    /// Only programs of the user who sees this window count: someone else signed in on this PC keeps theirs, and
    /// cannot lend a file a name that this app would then start.
    pub struct Scanner { buf: Vec<u64>, known: HashMap<u32, Seen>, round: u32, session: Option<u32>, /** Processes of other apps, from the last scan. */ pub loose: Vec<Loose>, /** This program itself, only to show what it uses. It is never in a list with buttons. */ pub own: Option<Raw> }
    /// Remembered with the start time, because Windows uses process IDs again.
    struct Seen { start: i64, round: u32, tries: u8, kind: Kind, raw: Option<Raw>, /** The file, when `rules::other` allows it. */ other: Option<Arc<str>> }
    impl Scanner {
        pub fn new() -> Self {
            let (mut buf, mut session, me) = (vec![0; 1 << 16], None, std::process::id());
            unsafe { snapshot(&mut buf, |p, _| if p.pid as u32 == me { session = Some(p.session) }); }
            Scanner { buf, known: HashMap::new(), round: 0, session, loose: vec![], own: None }
        }
        /// (processes of the apps, Vanguard is running), or None when Windows gives no answer.
        pub fn scan(&mut self) -> Option<(Vec<Raw>, bool)> {
            self.round = self.round.wrapping_add(1);
            let (mut out, mut loose, mut vanguard, round, known, me, session, own) = (vec![], Vec::with_capacity(self.loose.len() + 8), false, self.round, &mut self.known, std::process::id(), self.session, &mut self.own);
            let ok = unsafe { snapshot(&mut self.buf, |p, _| {
                let (pid, p_session) = (p.pid as u32, p.session);
                let numbers = |r: Raw| Raw { mem: Some(p.ws_private.max(0) as u64), times: Some((p.create as u64, (p.kernel + p.user) as u64)), ..r };
                if pid == me { *own = Some(numbers(own.take().unwrap_or_else(|| Raw::new(pid, 0, "", None)))); }
                if pid == me || pid == 0 { return; }
                let new = || Seen { start: p.create, round, tries: 0, kind: Kind::Other, raw: None, other: None };
                let s = known.entry(pid).or_insert_with(new);
                if s.start != p.create { *s = new(); }
                s.round = round;
                // The path can be missing for a moment while a process starts, and always is for protected ones.
                if s.tries < 3 {
                    let name = image_name(p);
                    let path = path_of(pid);
                    s.tries = if path.is_some() { 3 } else { s.tries + 1 };
                    s.kind = classify(&name, path.as_deref());
                    s.other = path.as_deref().filter(|p| s.kind == Kind::Other && session.is_none_or(|s| s == p_session) && crate::rules::other(p)).map(Into::into);
                    s.raw = match s.kind { Kind::App(a) if session.is_none_or(|s| s == p.session) => Some(Raw::new(pid, a, &name, path.as_deref())), _ => None };
                }
                vanguard |= s.kind == Kind::Vanguard;
                if let Some(f) = &s.other { loose.push(Loose { pid, start: p.create as u64, used: (p.kernel + p.user) as u64, mem: p.ws_private.max(0) as u64, file: f.clone() }); }
                if let Some(r) = &s.raw { out.push(numbers(r.clone())); }
            }) };
            if !ok { return None; }
            self.loose = loose;
            // Forget what has ended, so this never grows.
            known.retain(|_, s| s.round == round);
            // Matches first, then the order the app asks for; stable between scans.
            out.sort_unstable_by(|a, b| (a.app, !a.risky, a.rank, &a.name, a.pid).cmp(&(b.app, !b.risky, b.rank, &b.name, b.pid)));
            Some((out, vanguard))
        }
    }
    fn path_of(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() { return None; }
            let p = image_path(h);
            CloseHandle(h);
            p
        }
    }

    pub fn end(p: &Raw) -> Result<(), EndError> {
        // Both the listed name and the file that is really running must belong to the app it was listed under.
        end_if(p.pid, p.times.map(|t| t.0), |path| classify(&p.name, Some(path)) == Kind::App(p.app) && classify(path.rsplit('\\').next().unwrap_or(""), Some(path)) == Kind::App(p.app))
    }

    /// Ends a process of another app, with everything in it that was not saved.
    pub fn end_other(p: &Loose) -> Result<(), EndError> { end_if(p.pid, Some(p.start), |path| is_other(p, path)) }
    /// The file that is really running is the listed one, and every rule still allows it.
    fn is_other(p: &Loose, path: &str) -> bool { path == &*p.file && crate::rules::other(path) && crate::rules::maker(&program(path).maker) }

    /// Asks an app to close, as its own X does, so it can still ask to save. Never ends anything.
    pub fn ask_to_close(list: &[Loose]) -> Result<(), EndError> {
        let pids: HashSet<u32> = list.iter().map(|p| p.pid).collect();
        let mut refused = Ok(());
        for (h, pid) in app_windows(&pids) {
            let Some(p) = list.iter().find(|p| p.pid == pid) else { continue };
            unsafe {
                // While this handle is open, the PID cannot go to another process.
                let q = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if q.is_null() { continue; }
                let mut owner = 0;
                GetWindowThreadProcessId(h, &mut owner);
                // A window that takes no input is already asking something in another one.
                if owner == pid && started(q) == Some(p.start) && image_path(q).is_some_and(|f| is_other(p, &f)) && windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(h) != 0 && PostMessageW(h, WM_CLOSE, 0, 0) == 0 {
                    refused = match GetLastError() { ERROR_ACCESS_DENIED => Err(EndError::Denied), ERROR_INVALID_WINDOW_HANDLE => refused, c => Err(EndError::Failed(c)) };
                }
                CloseHandle(q);
            }
        }
        refused
    }
    /// Windows a user would call the window of an app: with a title, not owned by another one, and no overlay or tool bar.
    fn app_windows(of: &HashSet<u32>) -> Vec<(HWND, u32)> {
        windows().into_iter().filter(|w| of.contains(&w.1)).map(|w| (w.0, w.1)).filter(|(h, _)| unsafe {
            let style = GetWindowLongW(*h, GWL_EXSTYLE) as u32;
            let extra = style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT) != 0 && style & WS_EX_APPWINDOW == 0;
            !extra && GetWindow(*h, GW_OWNER).is_null() && GetWindowTextLengthW(*h) > 0
        }).collect()
    }
    /// Which of these processes have a window of their own.
    pub fn with_window(list: &[Loose]) -> HashSet<u32> { let of = list.iter().map(|p| p.pid).collect(); app_windows(&of).into_iter().map(|w| w.1).collect() }

    /// Reads the version information in the file. Anyone can write what they like there, so nothing in it is trusted.
    pub fn program(file: &str) -> Program { program_info(file).unwrap_or_default() }
    fn program_info(file: &str) -> Option<Program> {
        use windows_sys::Win32::Storage::FileSystem::*;
        let z = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let file = z(file);
        unsafe {
            let n = GetFileVersionInfoSizeW(file.as_ptr(), std::ptr::null_mut());
            if n == 0 || n > 1 << 20 { return None; }
            // Room to spare: Windows reads and writes a little beyond the size it names for old files.
            let mut data = vec![0u32; n as usize / 2 + 16];
            if GetFileVersionInfoW(file.as_ptr(), 0, n, data.as_mut_ptr().cast()) == 0 { return None; }
            let get = |what: &str| {
                let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
                if VerQueryValueW(data.as_ptr().cast(), z(what).as_ptr(), &mut at, &mut len) == 0 || at.is_null() { return None; }
                // Never beyond what was read, whatever length the file claims.
                let room = (data.len() * 4).checked_sub((at as usize).checked_sub(data.as_ptr() as usize)?)? / 2;
                Some((at as *const u16, (len as usize).min(room)))
            };
            // Language and code page of the first translation; otherwise US English.
            let lang = get(r"\VarFileInfo\Translation").filter(|t| t.1 >= 2).map_or((0x409, 0x4B0), |(t, _)| (t.read_unaligned(), t.add(1).read_unaligned()));
            let text = |what: &str| [lang, (0x409, 0x4B0), (0x409, 0x4E4)].iter().find_map(|l| {
                let (at, len) = get(&format!(r"\StringFileInfo\{:04x}{:04x}\{what}", l.0, l.1))?;
                let name = wide(std::slice::from_raw_parts(at, len.min(200)));
                let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
                (!name.trim().is_empty()).then(|| name.trim().to_string())
            });
            Some(Program { name: text("FileDescription"), maker: text("CompanyName").unwrap_or_default() })
        }
    }

    /// The right to end a process is only asked for once it is certain which process it is.
    fn end_if(pid: u32, start: Option<u64>, target: impl Fn(&str) -> bool) -> Result<(), EndError> {
        let why = |c| match c { ERROR_ACCESS_DENIED => Err(EndError::Denied), c => Err(EndError::Failed(c)) };
        unsafe {
            // This handle can only look. While it is open, the PID cannot go to another process.
            let q = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if q.is_null() { return match GetLastError() { ERROR_INVALID_PARAMETER => Ok(()), c => why(c) }; } // the first means already gone
            // A process that is shutting down has an exit code, and refuses everything else.
            let gone = || { let mut code = 0; GetExitCodeProcess(q, &mut code) != 0 && code != STILL_ACTIVE as u32 };
            let r = match (start, started(q)) {
                (Some(a), Some(b)) if a != b => Ok(()), // another process has this PID now
                (Some(_), Some(_)) if gone() => Ok(()),
                (Some(_), Some(_)) if image_path(q).is_some_and(|f| target(&f)) => {
                    let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
                    let ok = !h.is_null() && TerminateProcess(h, 1) != 0;
                    let err = GetLastError();
                    if !h.is_null() { CloseHandle(h); }
                    if ok || gone() { Ok(()) } else { why(err) }
                }
                // Something could not be read or does not fit: leave it alone.
                _ => if gone() { Ok(()) } else { Err(EndError::Failed(ERROR_INVALID_DATA)) },
            };
            CloseHandle(q);
            r
        }
    }

    /// Keeps the window inside the usable screen area. Must not run on the UI thread. False when there is no window yet.
    pub fn fit_on_screen() -> bool {
        use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};
        unsafe {
            let Some(h) = own_window() else { return false };
            // Maximized on a monitor that is gone: restore it, so the next call can move it.
            if IsZoomed(h) != 0 && MonitorFromWindow(h, MONITOR_DEFAULTTONULL).is_null() { ShowWindowAsync(h, SW_RESTORE); }
            if IsZoomed(h) != 0 || IsIconic(h) != 0 { return true; }
            let mut m: MONITORINFO = zeroed();
            m.cbSize = size_of::<MONITORINFO>() as u32;
            let mut r: RECT = zeroed();
            if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m) == 0 || GetWindowRect(h, &mut r) == 0 { return true; }
            let a = m.rcWork;
            let (w, t) = ((r.right - r.left).min(a.right - a.left), (r.bottom - r.top).min(a.bottom - a.top));
            // Shadow borders reach slightly outside, so ignore tiny overlaps.
            let x = if r.right > a.right + 12 || r.left < a.left - 12 { r.left.min(a.right - w).max(a.left) } else { r.left };
            let y = if r.bottom > a.bottom + 12 || r.top < a.top - 12 { r.top.min(a.bottom - t).max(a.top) } else { r.top };
            if (x, y, w, t) != (r.left, r.top, r.right - r.left, r.bottom - r.top) {
                SetWindowPos(h, std::ptr::null_mut(), x, y, w, t, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            }
            true
        }
    }

    /// This app's real window. winit also owns an invisible helper window that Windows reports
    /// as visible, so matching on the process alone can pick the wrong one.
    fn own_window() -> Option<HWND> {
        let me = std::process::id();
        windows().into_iter().filter(|w| w.1 == me).map(|w| w.0).find(|h| {
            let mut b = [0u16; 64];
            let n = unsafe { GetClassNameW(*h, b.as_mut_ptr(), 64) }.max(0) as usize;
            String::from_utf16_lossy(&b[..n]) == crate::WINDOW_CLASS
        })
    }
    pub fn main_window() -> Option<isize> { own_window().map(|h| h as isize) }

    pub fn clock() -> String {
        unsafe { let mut t: SYSTEMTIME = zeroed(); GetLocalTime(&mut t); format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond) }
    }
    pub fn data_file() -> Option<std::path::PathBuf> { Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(if cfg!(feature = "side-by-side") { "LeagueCloser-test" } else if crate::STORE { "LeagueCloser-Store" } else { "LeagueCloser" }).join("history.json")) }

    /// False after "Run as administrator" on a PC where that gives extra rights. Normal programs control this
    /// user's folders, so writing there with those rights could be redirected to a protected place.
    pub fn may_save() -> bool {
        use windows_sys::Win32::Security::*;
        unsafe {
            let mut t: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t) == 0 { return false; }
            let (mut kind, mut n) = (0i32, 0u32);
            let ok = GetTokenInformation(t, TokenElevationType, &mut kind as *mut i32 as *mut _, 4, &mut n);
            CloseHandle(t);
            ok != 0 && kind != TokenElevationTypeFull
        }
    }

    /// The desktop of this user, also when OneDrive or a company has moved it. A test copy only has one when it is given one.
    pub fn desktop() -> Option<std::path::PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        if cfg!(feature = "side-by-side") { return std::env::var_os("LC_DESKTOP").map(Into::into); }
        unsafe {
            let mut p: *mut u16 = std::ptr::null_mut();
            let ok = windows_sys::Win32::UI::Shell::SHGetKnownFolderPath(&windows_sys::Win32::UI::Shell::FOLDERID_Desktop, 0, std::ptr::null_mut(), &mut p) == 0 && !p.is_null();
            let d = ok.then(|| { let n = (0..).take_while(|i| *p.add(*i) != 0).count(); std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n)).into() });
            // Also after an error, as Windows asks.
            windows_sys::Win32::System::Com::CoTaskMemFree(p as *const _);
            d
        }
    }
    /// Makes or replaces a shortcut. Not on the UI thread. windows-sys has no COM interfaces, so the methods are called by
    /// their place in the table, which never changes for a published interface.
    pub fn make_link(link: &std::path::Path, exe: &std::path::Path) -> bool {
        use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr::null_mut};
        use windows_sys::{core::{GUID, HRESULT}, Win32::System::Com::*};
        type Obj = *mut c_void;
        const LINK: GUID = GUID::from_u128(0x000214F9_0000_0000_C000_000000000046); // IShellLinkW
        const FILE: GUID = GUID::from_u128(0x0000010B_0000_0000_C000_000000000046); // IPersistFile
        let w = |p: &std::path::Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
        let (Some(dir), to, at) = (exe.parent().map(w), w(exe), w(link)) else { return false };
        unsafe fn method(o: Obj, n: usize) -> *const c_void { *(*(o as *const *const *const c_void)).add(n) }
        unsafe fn release(o: Obj) { std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj) -> u32>(method(o, 2))(o); }
        unsafe fn set(o: Obj, n: usize, s: &[u16]) -> HRESULT { std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj, *const u16) -> HRESULT>(method(o, n))(o, s.as_ptr()) }
        unsafe {
            let com = CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) >= 0;
            let (mut l, mut f): (Obj, Obj) = (null_mut(), null_mut());
            let mut ok = false;
            if CoCreateInstance(&windows_sys::Win32::UI::Shell::ShellLink, null_mut(), CLSCTX_INPROC_SERVER, &LINK, &mut l) >= 0 && !l.is_null() {
                // SetPath and SetWorkingDirectory. The picture is the one of the .exe.
                if set(l, 20, &to) >= 0 && set(l, 9, &dir) >= 0
                    && std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj, *const GUID, *mut Obj) -> HRESULT>(method(l, 0))(l, &FILE, &mut f) >= 0 && !f.is_null() {
                    // Save
                    ok = std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj, *const u16, BOOL) -> HRESULT>(method(f, 6))(f, at.as_ptr(), 1) >= 0;
                    release(f);
                }
                release(l);
            }
            if com { CoUninitialize(); }
            ok
        }
    }

    /// Starts an app the way its own shortcut does, and always with normal rights.
    pub fn start(s: &crate::apps::Start, name: &str) -> Result<(), String> {
        let (exe, args) = (&s.exe, s.args);
        if cfg!(feature = "side-by-side") { return Err(format!("Test copy, would start: {} {args}", exe.display())); }
        let dir = exe.parent().map(|d| d.to_path_buf()).unwrap_or_default();
        unsafe {
            if windows_sys::Win32::UI::Shell::IsUserAnAdmin() == 0 {
                return std::process::Command::new(exe).args(args.split_whitespace()).current_dir(dir).spawn().map(|_| ()).map_err(|e| format!("Could not start {name}: {e}"));
            }
            // This app is elevated, but what it starts must not be. Borrow the desktop's normal rights.
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Security::*;
            let fail = |step: &str| Err(format!("Could not start {name} with normal rights ({step}, error {}). Start it from its shortcut.", GetLastError()));
            let mut pid = 0;
            GetWindowThreadProcessId(GetShellWindow(), &mut pid);
            if pid == 0 { return fail("no desktop"); }
            let shell = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if shell.is_null() { return fail("desktop"); }
            let (mut a, mut b): (HANDLE, HANDLE) = (std::ptr::null_mut(), std::ptr::null_mut());
            let opened = OpenProcessToken(shell, TOKEN_DUPLICATE, &mut a);
            CloseHandle(shell);
            if opened == 0 { return fail("token"); }
            let copied = DuplicateTokenEx(a, TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_DUPLICATE | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID, std::ptr::null(), SecurityImpersonation, TokenPrimary, &mut b);
            CloseHandle(a);
            if copied == 0 { return fail("copy"); }
            let z = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
            let mut cmd: Vec<u16> = format!("\"{}\" {args}", exe.display()).encode_utf16().chain([0]).collect();
            let (app, dir) = (z(exe.as_os_str()), z(dir.as_os_str()));
            let mut si: STARTUPINFOW = zeroed();
            si.cb = size_of::<STARTUPINFOW>() as u32;
            let mut pi: PROCESS_INFORMATION = zeroed();
            let done = CreateProcessWithTokenW(b, 0, app.as_ptr(), cmd.as_mut_ptr(), 0, std::ptr::null(), dir.as_ptr(), &si, &mut pi);
            let r = if done == 0 { fail("launch") } else { CloseHandle(pi.hProcess); CloseHandle(pi.hThread); Ok(()) };
            CloseHandle(b);
            r
        }
    }

    #[cfg(feature = "store")]
    pub use crate::store::{autostart, autostart_blocked, autostart_unblock};
    #[cfg(not(feature = "store"))]
    pub use run_key::*;
    #[cfg(not(feature = "store"))]
    mod run_key {
    use super::*;
    #[cfg(not(feature = "side-by-side"))]
    const AUTOSTART: *const u16 = windows_sys::w!("LeagueCloser");
    #[cfg(feature = "side-by-side")]
    const AUTOSTART: *const u16 = windows_sys::w!("LeagueCloserTest");
    const RUN: *const u16 = windows_sys::w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    /// Where Windows keeps what was switched off in Task Manager or in Settings, under Startup apps.
    const APPROVED: *const u16 = windows_sys::w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
    /// Starts this .exe, from where it is now, when this user signs in. Also corrects the entry after the .exe was moved.
    /// Not as administrator, because normal programs control this part of the registry. See `may_save`. False when Windows refuses.
    pub fn autostart(on: bool) -> bool {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::*;
        if !may_save() { return true; }
        unsafe {
            if !on { return matches!(RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, AUTOSTART), 0 | ERROR_FILE_NOT_FOUND); }
            let Ok(exe) = std::env::current_exe() else { return false };
            let want: Vec<u16> = [b'"' as u16].into_iter().chain(exe.as_os_str().encode_wide()).chain(format!("\" {}\0", crate::STARTUP).encode_utf16()).collect();
            let mut now = [0u16; 1024];
            let mut n = size_of::<[u16; 1024]>() as u32;
            let same = RegGetValueW(HKEY_CURRENT_USER, RUN, AUTOSTART, RRF_RT_REG_SZ, std::ptr::null_mut(), now.as_mut_ptr().cast(), &mut n) == 0 && now[..n as usize / 2] == want[..];
            same || RegSetKeyValueW(HKEY_CURRENT_USER, RUN, AUTOSTART, REG_SZ, want.as_ptr().cast(), want.len() as u32 * 2) == 0
        }
    }
    /// Switched off in Windows itself. An odd first byte means off.
    pub fn autostart_blocked() -> bool {
        use windows_sys::Win32::System::Registry::*;
        let mut b = [0u8; 64];
        let mut n = 64u32;
        unsafe { RegGetValueW(HKEY_CURRENT_USER, APPROVED, AUTOSTART, RRF_RT_REG_BINARY, std::ptr::null_mut(), b.as_mut_ptr().cast(), &mut n) == 0 && n > 0 && b[0] & 1 == 1 }
    }
    /// Only for a click on the checkbox: what the user switched off in Windows is never switched on by itself.
    pub fn autostart_unblock() {
        use windows_sys::Win32::System::Registry::*;
        if may_save() { unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, AUTOSTART); } }
    }
    }

    pub fn alert(text: &str) {
        let t: Vec<u16> = text.encode_utf16().chain([0]).collect();
        unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), windows_sys::w!("League Closer"), MB_OK | MB_ICONERROR | MB_TOPMOST); }
    }

    // ---- Details panel. Reads only; nothing here opens or touches process memory. ----
    use std::collections::{HashMap, HashSet};
    use windows_sys::Win32::System::{Diagnostics::Debug::*, LibraryLoader::*};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn on_window(h: HWND, out: LPARAM) -> BOOL {
        if IsWindowVisible(h) != 0 {
            let mut pid = 0;
            let tid = GetWindowThreadProcessId(h, &mut pid);
            (*(out as *mut Vec<(HWND, u32, u32, bool)>)).push((h, pid, tid, IsHungAppWindow(h) != 0));
        }
        1
    }
    fn windows() -> Vec<(HWND, u32, u32, bool)> {
        let mut v: Vec<(HWND, u32, u32, bool)> = vec![];
        unsafe { EnumWindows(Some(on_window), &mut v as *mut _ as LPARAM); }
        v
    }
    /// Which of these processes have a window that stopped responding.
    pub fn hung(of: &[Raw]) -> HashSet<u32> { windows().into_iter().filter(|w| w.3 && of.iter().any(|p| p.pid == w.1)).map(|w| w.1).collect() }

    // Layouts returned by NtQuerySystemInformation(SystemProcessInformation) on 64-bit Windows.
    #[repr(C)] #[derive(Clone, Copy)]
    struct Spi { next: u32, threads: u32, ws_private: i64, hard_faults: u32, high_water: u32, cycles: u64, create: i64, user: i64, kernel: i64,
        name_len: u16, name_max: u16, name: *const u16, base_prio: i32, pid: usize, parent: usize, handles: u32, session: u32, key: usize,
        peak_virtual: usize, virt: usize, faults: u32, peak_ws: usize, ws: usize, quota: [usize; 4], pagefile: usize, peak_pagefile: usize, private: usize, ops: [i64; 3], io: [i64; 3] }
    #[repr(C)] #[derive(Clone, Copy)]
    struct Sti { kernel: i64, user: i64, create: i64, wait: u32, start: usize, pid: usize, tid: usize, prio: i32, base_prio: i32, switches: u32, state: u32, reason: u32 }
    const _: () = assert!(size_of::<Spi>() == 256 && size_of::<Sti>() == 80);
    type NtQuery = unsafe extern "system" fn(i32, *mut core::ffi::c_void, u32, *mut u32) -> i32;

    /// Calls `each` for every process on the PC, with where its threads start. Opens none of them.
    /// `buf` grows when needed and can be used again. False when Windows gives no answer.
    unsafe fn snapshot(buf: &mut Vec<u64>, mut each: impl FnMut(&Spi, &[Sti])) -> bool {
        static F: std::sync::OnceLock<Option<NtQuery>> = std::sync::OnceLock::new();
        let Some(f) = F.get_or_init(|| GetProcAddress(GetModuleHandleW(windows_sys::w!("ntdll.dll")), windows_sys::s!("NtQuerySystemInformation")).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, NtQuery>(f))) else { return false };
        let mut ok = false;
        for _ in 0..6 {
            let mut need = 0;
            let st = f(5, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut need);
            if st == 0 { ok = true; break; }
            if st != 0xC0000004u32 as i32 { return false; }
            // Room for what starts in the meantime. The old one goes first, so there are never two.
            let n = (need as usize / 8 + (1 << 14)).max(buf.len());
            *buf = vec![]; *buf = vec![0; n];
        }
        if !ok { return false; }
        let base = buf.as_ptr() as *const u8;
        let end = buf.len() * 8;
        let mut at = 0usize;
        // Windows aligns every entry to 8 bytes, as the buffer is.
        while at + 256 <= end && at % 8 == 0 {
            let p = &*(base.add(at) as *const Spi);
            each(p, std::slice::from_raw_parts(base.add(at + 256) as *const Sti, (p.threads as usize).min((end - at - 256) / 80)));
            if p.next == 0 { break; }
            at += p.next as usize;
        }
        true
    }
    unsafe fn image_name(p: &Spi) -> String { if p.name.is_null() { String::new() } else { String::from_utf16_lossy(std::slice::from_raw_parts(p.name, p.name_len as usize / 2)) } }
    /// Every process as (header, threads, name), for the details panel.
    fn system() -> Vec<(Spi, Vec<Sti>, String)> {
        let mut out = vec![];
        unsafe { snapshot(&mut vec![0; 1 << 16], |p, t| out.push((*p, t.to_vec(), image_name(p)))); }
        out
    }

    /// Only asks whether ending would be allowed, and only for a process of one of the apps.
    unsafe fn end_refused(pid: u32, name: &str, start: u64) -> Option<EndError> {
        let why = || match GetLastError() { ERROR_ACCESS_DENIED => EndError::Denied, c => EndError::Failed(c) };
        // Holding this handle keeps the PID from being reused while asking.
        let q = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if q.is_null() { return Some(why()); }
        let mut refused = None;
        if started(q) == Some(start) && matches!(classify(name, image_path(q).as_deref()), Kind::App(_)) {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if h.is_null() { refused = Some(why()); } else { CloseHandle(h); }
        }
        CloseHandle(q);
        refused
    }

    pub fn probe(pid: u32, check_end: bool) -> Option<(Probe, HashMap<u32, String>)> {
        let all = system();
        let (p, t, name) = all.iter().find(|x| x.0.pid == pid as usize)?;
        let wins = windows().into_iter().filter(|w| w.1 == pid).map(|(h, _, tid, hung)| {
            // For other processes this reads the stored title and never waits on a frozen window.
            let mut b = [0u16; 200];
            let n = unsafe { GetWindowTextW(h, b.as_mut_ptr(), 200) }.max(0) as usize;
            (if n == 0 { "untitled".into() } else { String::from_utf16_lossy(&b[..n]) }, tid, hung)
        }).collect();
        let (now, can_end) = unsafe {
            let mut f: FILETIME = zeroed();
            GetSystemTimeAsFileTime(&mut f);
            if !check_end { (ft(f), None) } else {
            (ft(f), end_refused(pid, name, p.create as u64)) }
        };
        let probe = Probe {
            name: name.clone(), start: p.create as u64, uptime_s: now.saturating_sub(p.create as u64) / 10_000_000,
            // A parent that started later is just a reused PID.
            parent: all.iter().find(|x| x.0.pid == p.parent && p.parent != 0 && x.0.create <= p.create).map(|x| (x.0.pid as u32, x.2.clone())),
            threads: t.iter().map(|t| RawThread { tid: t.tid as u32, cpu: (t.kernel + t.user) as u64, state: t.state, reason: t.reason, switches: t.switches }).collect(),
            handles: p.handles, private: p.private as u64, working: p.ws as u64, hard_faults: p.hard_faults, read: p.io[0] as u64, written: p.io[1] as u64,
            windows: wins, can_end,
        };
        Some((probe, all.iter().map(|x| (x.0.pid as u32, x.2.clone())).collect()))
    }

    /// Wait Chain Traversal, the same feature Resource Monitor uses for "Analyze Wait Chain".
    pub fn chains(p: &Probe, names: &HashMap<u32, String>, pid: u32) -> Chains {
        let mut out = Chains::default();
        let mut tids: Vec<u32> = p.windows.iter().map(|w| w.1).collect();
        for t in &p.threads { if t.state == 5 && !tids.contains(&t.tid) { tids.push(t.tid); } }
        tids.truncate(96);
        unsafe {
            let s = OpenThreadWaitChainSession(0, None);
            if s.is_null() { out.skipped = Some("Windows would not start a wait chain session"); return out; }
            for tid in tids {
                let mut nodes: [WAITCHAIN_NODE_INFO; 16] = zeroed();
                let (mut n, mut cycle) = (16u32, 0);
                // Without flags it stops at the first thread of another process, so it can never lead into a game or an anti-cheat.
                if GetThreadWaitChain(s, 0, 0, tid, &mut n, nodes.as_mut_ptr(), &mut cycle) == 0 {
                    match GetLastError() { ERROR_ACCESS_DENIED => { out.denied += 1; continue } ERROR_MORE_DATA | 1210 => {} _ => continue }
                }
                let nodes = &nodes[..(n as usize).min(16)];
                if nodes.len() < 2 { continue; } // not blocked, or on something Windows cannot trace
                let mut steps = vec![]; let (mut object, mut owner) = (None, None); let mut wait_ms = 0;
                for (i, node) in nodes.iter().enumerate() {
                    if node.ObjectType == WctThreadType {
                        let t = node.Anonymous.ThreadObject;
                        if i == 0 { wait_ms = t.WaitTime; }
                        let who = if t.ProcessId == pid { format!("thread {}", t.ThreadId) } else {
                            let nm = names.get(&t.ProcessId).filter(|n| !n.is_empty()).map_or("another process", |n| n.as_str());
                            if t.ThreadId != 0 { format!("{nm} ({}), thread {}", t.ProcessId, t.ThreadId) } else { format!("{nm} ({})", t.ProcessId) }
                        };
                        if i > 0 && owner.is_none() { owner = Some(who.clone()); }
                        steps.push(who);
                    } else {
                        let kind = match node.ObjectType {
                            WctCriticalSectionType => "a critical section", WctSendMessageType => "a reply to a window message", WctMutexType => "a mutex",
                            WctAlpcType => "a call to another process", WctComType | WctComActivationType => "a COM call", WctThreadWaitType => "another thread to finish",
                            WctProcessWaitType => "another process to finish", WctSocketIoType => "a network socket", WctSmbIoType => "a network file", _ => "an unknown object" };
                        let nm = if matches!(node.ObjectType, WctMutexType | WctCriticalSectionType | WctAlpcType) { wide(&node.Anonymous.LockObject.ObjectName) } else { String::new() };
                        let mut k = if nm.is_empty() { kind.to_string() } else { format!("{kind} \"{nm}\"") };
                        if node.ObjectStatus == WctStatusAbandoned { k += " (abandoned by a thread that died)"; }
                        if object.is_none() { object = Some(k.clone()); }
                        steps.push(k);
                    }
                }
                let blocked_on = object.map(|o| match owner { Some(w) => format!("{o}, held up by {w}"), None => o });
                out.list.push(Chain { tid, deadlock: cycle != 0, wait_ms, steps, blocked_on });
            }
            CloseThreadWaitChainSession(s);
        }
        out.list.sort_by_key(|c| (!c.deadlock, std::cmp::Reverse(c.wait_ms)));
        out
    }

    /// Temperature and name of the main graphics card, from the interface behind Task Manager's GPU page.
    pub fn gpu() -> Option<(f32, String)> {
        // Test copy: a driver that gives no temperature.
        if cfg!(feature = "side-by-side") && std::env::var_os("LC_NO_TEMP").is_some() { return None; }
        use windows_sys::Wdk::Graphics::Direct3D::*;
        unsafe fn ask<T: Copy>(h: u32, kind: i32) -> Option<T> {
            let mut v: T = zeroed();
            let mut q: D3DKMT_QUERYADAPTERINFO = zeroed();
            q.hAdapter = h; q.Type = kind; q.pPrivateDriverData = &mut v as *mut T as *mut _; q.PrivateDriverDataSize = size_of::<T>() as u32;
            (D3DKMTQueryAdapterInfo(&mut q) >= 0).then_some(v)
        }
        unsafe {
            let mut list: [D3DKMT_ADAPTERINFO; 32] = zeroed();
            let mut e = D3DKMT_ENUMADAPTERS2 { NumAdapters: 32, pAdapters: list.as_mut_ptr() };
            if D3DKMTEnumAdapters2(&mut e) < 0 { return None; }
            let mut best: Option<(u64, f32, String)> = None;
            for a in &list[..(e.NumAdapters as usize).min(32)] {
                let t = ask::<D3DKMT_ADAPTER_PERFDATA>(a.hAdapter, KMTQAITYPE_ADAPTERPERFDATA).map_or(0, |p| p.Temperature);
                // Reported in tenths of a degree; zero means the driver does not provide it.
                if t > 0 && t < 1500 {
                    // With several GPUs, the one with the most memory of its own is the gaming card.
                    let vram = ask::<D3DKMT_SEGMENTSIZEINFO>(a.hAdapter, KMTQAITYPE_GETSEGMENTSIZE).map_or(0, |s| s.DedicatedVideoMemorySize);
                    if best.as_ref().is_none_or(|b| vram > b.0) {
                        let name = ask::<D3DKMT_ADAPTERREGISTRYINFO>(a.hAdapter, KMTQAITYPE_ADAPTERREGISTRYINFO).map(|r| wide(&r.AdapterString)).unwrap_or_default();
                        best = Some((vram, t as f32 / 10.0, name));
                    }
                }
                D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter });
            }
            best.map(|b| (b.1, b.2))
        }
    }

    /// Downloads `https://host[:port]/path`, at most `most` bytes in about `limit`. Windows does the encryption and checks the certificate.
    pub fn fetch(url: &str, most: usize, limit: std::time::Duration) -> Option<Vec<u8>> {
        use windows_sys::Win32::Networking::WinHttp::*;
        struct H(*mut core::ffi::c_void);
        impl Drop for H { fn drop(&mut self) { if !self.0.is_null() { unsafe { WinHttpCloseHandle(self.0); } } } }
        let some = |h: *mut core::ffi::c_void| { let h = H(h); (!h.0.is_null()).then_some(h) };
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let start = std::time::Instant::now();
        let safe = url.starts_with("https://");
        if !safe && !cfg!(any(test, feature = "side-by-side")) { return None; }
        let (host, path) = url.split_once("://")?.1.split_once('/')?;
        let (host, port) = match host.split_once(':') { Some((h, p)) => (h, p.parse().ok()?), None => (host, if safe { 443 } else { 80 }) };
        unsafe {
            let s = some(WinHttpOpen(windows_sys::w!("LeagueCloser"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0))?;
            WinHttpSetTimeouts(s.0, 10_000, 10_000, 10_000, 20_000);
            let c = some(WinHttpConnect(s.0, wide(host).as_ptr(), port, 0))?;
            let r = some(WinHttpOpenRequest(c.0, windows_sys::w!("GET"), wide(&format!("/{path}")).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_REFRESH | if safe { WINHTTP_FLAG_SECURE } else { 0 }))?;
            if WinHttpSendRequest(r.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(r.0, std::ptr::null_mut()) == 0 { return None; }
            let (mut code, mut n) = (0u32, 4u32);
            if WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), (&mut code as *mut u32).cast(), &mut n, std::ptr::null_mut()) == 0 || code != 200 { return None; }
            let (mut out, mut buf) = (vec![], vec![0u8; 1 << 16]);
            loop {
                // Only what is there already: waiting for a full buffer, a very slow server could hold this up for days.
                if start.elapsed() > limit || WinHttpQueryDataAvailable(r.0, &mut n) == 0 { return None; }
                if n == 0 { return Some(out); }
                if WinHttpReadData(r.0, buf.as_mut_ptr().cast(), n.min(buf.len() as u32), &mut n) == 0 || n == 0 { return None; }
                if out.len() + n as usize > most { return None; }
                out.extend_from_slice(&buf[..n as usize]);
            }
        }
    }
    pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
        use windows_sys::Win32::Security::Cryptography::*;
        let mut h = [0; 32];
        let n = u32::try_from(data.len()).ok()?;
        (unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), n, h.as_mut_ptr(), 32) } == 0).then_some(h)
    }
    /// ECDSA with P-256 and SHA-256, done by Windows. `key` is x and y, `signature` is r and s.
    pub fn verify(key: &[u8; 64], data: &[u8], signature: &[u8; 64]) -> bool {
        use windows_sys::Win32::Security::Cryptography::*;
        let Some(h) = sha256(data) else { return false };
        let blob: Vec<u8> = BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes().into_iter().chain(32u32.to_le_bytes()).chain(*key).collect();
        unsafe {
            let mut k: BCRYPT_KEY_HANDLE = zeroed();
            if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, zeroed(), BCRYPT_ECCPUBLIC_BLOB, &mut k, blob.as_ptr(), blob.len() as u32, 0) != 0 { return false; }
            let ok = BCryptVerifySignature(k, std::ptr::null(), h.as_ptr(), 32, signature.as_ptr(), 64, 0) == 0;
            BCryptDestroyKey(k);
            ok
        }
    }
    /// Test copy: takes the graphics connection away as soon as the file named by LC_LOSE_GPU exists, and deletes that file
    /// unless it says "keep". From a timer, so on the UI thread and between two frames, like a real loss.
    #[cfg(feature = "side-by-side")]
    pub fn break_graphics() {
        unsafe extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
            use windows_sys::Win32::Graphics::OpenGL::*;
            let Some(f) = std::env::var_os("LC_LOSE_GPU") else { return };
            let Ok(t) = std::fs::read_to_string(&f) else { return };
            if !t.starts_with("keep") { let _ = std::fs::remove_file(&f); }
            wglDeleteContext(wglGetCurrentContext());
        }
        unsafe { SetTimer(std::ptr::null_mut(), 0, 300, Some(tick)); }
    }
    pub fn relaunch_as_admin() -> bool {
        use std::os::windows::ffi::OsStrExt;
        let Ok(exe) = std::env::current_exe() else { return false };
        let exe: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        let verb: Vec<u16> = "runas\0".encode_utf16().collect();
        unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), exe.as_ptr(), windows_sys::w!("--after-restart"), std::ptr::null(),
                windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) as isize > 32
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        /// A server on this PC that answers right, too much, not at all, and one byte at a time.
        #[test]
        fn fetch_gives_up_in_time() {
            use std::{io::{Read, Write}, time::{Duration, Instant}};
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let at = format!("http://{}/", l.local_addr().unwrap());
            std::thread::spawn(move || for s in l.incoming().flatten() { std::thread::spawn(move || {
                let mut s = s;
                let mut b = [0; 1024];
                let n = s.read(&mut b).unwrap_or(0);
                let slow = b[..n].starts_with(b"GET /slow");
                let _ = s.write_all(if b[..n].starts_with(b"GET /ok") || slow { b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\nConnection: close\r\n\r\n" } else { b"HTTP/1.1 404 Not Found\r\nContent-Length: 50\r\nConnection: close\r\n\r\n" });
                for _ in 0..50 { if slow { std::thread::sleep(Duration::from_millis(100)); }
                    if s.write_all(b"x").is_err() { return; } }
            }); });
            let get = |p: &str, most, ms| fetch(&format!("{at}{p}"), most, Duration::from_millis(ms));
            assert_eq!(get("ok", 50, 5000), Some(vec![b'x'; 50]));
            assert!(get("ok", 49, 5000).is_none() && get("missing", 50, 5000).is_none());
            let t = Instant::now();
            assert!(get("slow", 50, 500).is_none() && t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        }
        /// The one-call list must agree with what Windows says about a process when asked directly.
        #[test]
        fn scan_agrees_with_windows() {
            let mut buf = vec![0; 8]; // far too small, so it has to grow
            let me = std::process::id();
            let mut found = None;
            assert!(unsafe { snapshot(&mut buf, |p, t| if p.pid as u32 == me { found = Some((*p, t.len(), image_name(p))); }) });
            let (p, threads, name) = found.unwrap();
            assert_eq!(Some(p.create as u64), unsafe { started(GetCurrentProcess()) });
            assert!(threads > 0 && p.ws_private > 0 && p.ws_private as usize <= p.ws);
            let path = path_of(me).unwrap();
            assert!(path.ends_with(&name), "{path} {name}");
            let mut s = Scanner::new();
            for _ in 0..3 { assert!(s.scan().unwrap().0.iter().all(|r| r.pid != me)); }
            let own = s.own.as_ref().unwrap();
            assert!(own.pid == me && own.mem.unwrap() > 0 && own.times.unwrap().0 == p.create as u64 && s.loose.iter().all(|l| l.pid != me));
            assert!(s.known.len() > 20 && s.known.values().all(|k| k.round == 3));
        }
        #[test]
        fn program_names() {
            let windows = std::env::var("SystemRoot").unwrap();
            let p = program(&format!(r"{windows}\System32\cmd.exe"));
            assert!(p.name.is_some_and(|n| n.len() > 2 && n.len() < 60) && p.maker.contains("Microsoft"));
            for f in [r"C:\does not exist.exe".into(), format!(r"{windows}\win.ini")] { let p = program(&f); assert!(p.name.is_none() && p.maker.is_empty()); }
        }
        #[test]
        fn drives() {
            let l = disks();
            let c = std::env::var("SystemDrive").unwrap();
            let d = l.iter().find(|d| c.starts_with(d.letter)).unwrap();
            assert!(d.total > d.free && l.iter().all(|d| d.letter.is_ascii_uppercase()));
        }
        /// Only ever ends the process it starts itself.
        #[test]
        fn end_checks_identity() {
            let mut child = std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
            let pid = child.id();
            let start = unsafe { let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid); let s = started(h); CloseHandle(h); s.unwrap() };
            let raw = |times| Raw { times, ..Raw::new(pid, 0, "ping.exe", None) };
            let end_it = |p: &Raw| end_if(p.pid, p.times.map(|t| t.0), |path| path.to_lowercase().ends_with("\\ping.exe"));
            assert_eq!(end_it(&raw(Some((start + 1, 0)))), Ok(())); // another process had this PID
            assert!(matches!(end(&raw(Some((start, 0)))), Err(EndError::Failed(_)))); // not a League process
            assert!(matches!(end(&Raw { name: "LeagueClient.exe".into(), ..raw(Some((start, 0))) }), Err(EndError::Failed(_)))); // listed as League, but another file is running
            assert!(matches!(end_it(&raw(None)), Err(EndError::Failed(_)))); // cannot tell
            // As another app, a part of Windows is refused as well, and so is a file that is not the listed one.
            let loose = |file: &str| Loose { pid, start, used: 0, mem: 0, file: file.into() };
            for f in [path_of(pid).unwrap().as_str(), r"C:\Tools\chrome.exe"] { assert!(matches!(end_other(&loose(f)), Err(EndError::Failed(_))), "{f}"); assert_eq!(ask_to_close(&[loose(f)]), Ok(())); }
            assert!(child.try_wait().unwrap().is_none(), "must still be running");
            assert_eq!(end_it(&raw(Some((start, 0)))), Ok(()));
            // Already ending or gone, while its handle is still open here: not an error, and not 'access denied'.
            assert_eq!(end_it(&raw(Some((start, 0)))), Ok(()));
            child.wait().unwrap();
            assert_eq!(end_it(&raw(Some((start, 0)))), Ok(()));
        }
    }
}

/// Simulated processes, only used to test the interface away from Windows.
#[cfg(not(windows))]
mod imp {
    use super::*;
    use std::sync::Mutex;
    static P: Mutex<Option<Vec<Raw>>> = Mutex::new(None);
    fn now() -> u64 { static T: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new(); (T.get_or_init(std::time::Instant::now).elapsed().as_nanos() / 100) as u64 }
    pub fn pc() -> Option<Pc> { let t = now() * 16; Some(Pc { idle: (t as f64 * 0.74) as u64, total: t, mem_free: 18_400 << 20, mem_total: 32_600 << 20 }) }
    fn list() -> Vec<Raw> {
        P.lock().unwrap().get_or_insert_with(|| {
            let l = r"C:\Riot Games\League of Legends\"; let r = r"C:\Riot Games\Riot Client\"; let m = r"C:\Users\x\AppData\Local\Programs\mobalytics-desktop\"; let o = r"C:\Program Files (x86)\Overwolf\1\";
            let mut n = vec![("LeagueClient.exe", l, 312), ("LeagueClientUx.exe", l, 148), ("LeagueClientUxRender.exe", l, 421), ("LeagueClientUxRender.exe", l, 96),
             ("RiotClientServices.exe", r, 187), ("RiotClientCrashHandler.exe", r, 9), ("Mobalytics.exe", m, 210), ("Mobalytics.exe", m, 140), ("Overwolf.exe", o, 86), ("OverwolfBrowser.exe", o, 126)];
            if std::env::var("MATCH").is_ok() { n.insert(0, ("League of Legends.exe", l, 2214)); }
            n.iter().enumerate().filter_map(|(i, (n, d, m))| { let p = format!("{d}{n}"); let crate::rules::Kind::App(a) = crate::rules::classify(n, Some(&p)) else { return None }; Some(Raw { mem: Some(m << 20), ..Raw::new(4212 + i as u32 * 316, a, n, Some(&p)) }) }).collect()
        }).iter().cloned().map(|mut p| {
            let load = match &*p.name { "League of Legends.exe" => 2.36, "LeagueClientUx.exe" => 1.0, "LeagueClient.exe" => 0.04, "Mobalytics.exe" => 0.2, _ => 0.0 };
            p.times = Some((1, (now() as f64 * load) as u64)); p
        }).collect()
    }
    pub fn disks() -> Vec<Disk> { vec![Disk { letter: 'C', free: 70 << 30, total: 953 << 30 }, Disk { letter: 'D', free: 900 << 30, total: 1863 << 30 }] }
    pub fn page_file() -> u64 { 12 << 30 }
    #[allow(dead_code)]
    pub fn open_storage() -> bool { true }
    static CLOSED: Mutex<Vec<Arc<str>>> = Mutex::new(vec![]);
    /// The first one stays open when asked. Only what `rules::other` allows, as on Windows.
    fn others() -> Vec<Loose> {
        let l = [(r"C:\Program Files\Google\Chrome\Application\chrome.exe", 14, 180, 0.3), (r"C:\Users\x\AppData\Local\Discord\app-1.0\Discord.exe", 6, 95, 0.05), (r"C:\Program Files\Spotify\Spotify.exe", 5, 60, 0.02), (r"C:\Riot Games\VALORANT\live\VALORANT.exe", 1, 900, 1.0)];
        let gone = CLOSED.lock().unwrap();
        l.iter().enumerate().filter(|(_, a)| crate::rules::other(a.0) && !gone.iter().any(|g| &**g == a.0)).flat_map(|(i, a)| (0..a.1).map(move |n| Loose { pid: 90_000 + i as u32 * 100 + n, start: 1, used: (now() as f64 * a.3 / a.1 as f64) as u64, mem: a.2 << 20, file: a.0.into() })).collect()
    }
    pub struct Scanner { pub loose: Vec<Loose>, pub own: Option<Raw> }
    impl Scanner { pub fn new() -> Self { Scanner { loose: vec![], own: Some(Raw { mem: Some(61 << 20), times: Some((1, 0)), ..Raw::new(1, 0, "", None) }) } } pub fn scan(&mut self) -> Option<(Vec<Raw>, bool)> { self.loose = others(); Some((list(), true)) } }
    pub fn end_other(p: &Loose) -> Result<(), EndError> { CLOSED.lock().unwrap().push(p.file.clone()); Ok(()) }
    pub fn ask_to_close(l: &[Loose]) -> Result<(), EndError> { l.first().filter(|p| !p.file.ends_with("chrome.exe")).map_or(Ok(()), end_other) }
    pub fn with_window(l: &[Loose]) -> HashSet<u32> { l.iter().map(|p| p.pid).collect() }
    pub fn program(_: &str) -> Program { Program::default() }
    pub fn clock() -> String { "2026-12-25 23:25:10".into() }
    pub fn data_file() -> Option<std::path::PathBuf> { std::env::var_os("LC_DATA").map(Into::into) }
    pub fn start(_: &crate::apps::Start, _: &str) -> Result<(), String> { *P.lock().unwrap() = None; Ok(()) }
    pub fn fit_on_screen() -> bool { true }
    pub fn may_save() -> bool { true }
    pub fn desktop() -> Option<std::path::PathBuf> { None }
    pub fn make_link(_: &std::path::Path, _: &std::path::Path) -> bool { false }
    pub fn autostart(_: bool) -> bool { true }
    pub fn autostart_blocked() -> bool { false }
    pub fn autostart_unblock() {}
    pub fn alert(text: &str) { eprintln!("{text}"); }
    pub fn end(p: &Raw) -> Result<(), EndError> {
        let pid = p.pid;
        let mut g = P.lock().unwrap(); let v = g.as_mut().unwrap();
        if std::env::var("DENY").is_ok() && v.iter().any(|p| p.pid == pid && p.name.starts_with("RiotClientS")) { return Err(EndError::Denied); }
        v.retain(|p| p.pid != pid); Ok(())
    }
    pub fn fetch(_: &str, _: usize, _: std::time::Duration) -> Option<Vec<u8>> { None }
    pub fn sha256(_: &[u8]) -> Option<[u8; 32]> { None }
    pub fn verify(_: &[u8; 64], _: &[u8], _: &[u8; 64]) -> bool { false }
    pub fn relaunch_as_admin() -> bool { false }
    pub fn gpu() -> Option<(f32, String)> { Some((54.0, "NVIDIA GeForce RTX".into())) }
    use std::collections::{HashMap, HashSet};
    pub fn hung(_: &[Raw]) -> HashSet<u32> { if std::env::var("HANG").is_ok() { list().iter().filter(|p| &*p.name == "LeagueClientUx.exe").map(|p| p.pid).collect() } else { HashSet::new() } }
    pub fn probe(pid: u32, _: bool) -> Option<(Probe, HashMap<u32, String>)> {
        let p = list().into_iter().find(|p| p.pid == pid)?;
        let hang = hung(&[]).contains(&pid); let n = now();
        let mut threads = vec![RawThread { tid: 9120, cpu: 0, state: 5, reason: 6, switches: 5 }, RawThread { tid: 9344, cpu: n, state: 2, reason: 0, switches: n as u32 }];
        for i in 0..22 { threads.push(RawThread { tid: 9400 + i * 4, cpu: 0, state: 5, reason: [15, 37, 6, 4][i as usize % 4], switches: 1 }); }
        Some((Probe { name: p.name.to_string(), parent: Some((4528, "LeagueClient.exe".into())), start: 1, uptime_s: 1534, threads, handles: 1240, private: 210 << 20, working: 148 << 20, hard_faults: 0,
            read: n / 8, written: n / 40, windows: vec![("League of Legends".into(), 9120, hang)], can_end: None }, HashMap::new()))
    }
    pub fn chains(p: &Probe, _: &HashMap<u32, String>, _: u32) -> Chains {
        if !p.windows[0].2 { return Chains::default(); }
        Chains { list: vec![Chain { tid: 9120, deadlock: false, wait_ms: 14200, steps: vec!["thread 9120".into(), "a call to another process".into(), "RiotClientServices.exe (5792), thread 6612".into()],
            blocked_on: Some("a call to another process, held up by RiotClientServices.exe (5792), thread 6612".into()) }], ..Default::default() }
    }
}
pub use imp::*;
