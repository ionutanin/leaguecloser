//! What is different in the version for the Microsoft Store (feature `store`): Windows itself starts it at sign-in, after
//! a yes from the user, and keeps the switch for it in Settings, under Apps, Startup. That switch is the only truth here.
//! The Store also does the updates, and there is no restart as administrator, because its rules do not allow one.
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::{ffi::c_void, ptr::null_mut, time::Duration};
use windows_sys::core::{GUID, HRESULT};

type HString = *mut c_void;
const RO_INIT_MULTITHREADED: i32 = 1;
// windows-sys leaves these out. All are in every Windows since 8.
#[link(name = "combase", kind = "raw-dylib")]
extern "system" {
    fn RoInitialize(kind: i32) -> HRESULT;
    fn RoUninitialize();
    fn RoGetActivationFactory(class: HString, id: *const GUID, factory: *mut *mut c_void) -> HRESULT;
    fn WindowsCreateString(text: *const u16, len: u32, out: *mut HString) -> HRESULT;
    fn WindowsDeleteString(text: HString) -> HRESULT;
}

/// The same name as in `store/AppxManifest.xml`.
const TASK: &str = "LeagueCloserStartup";
/// Windows' StartupTaskState: 0 off, 1 switched off by the user in Windows, 2 on, 3 and 4 off or on by a company. -1 is not known.
static STATE: AtomicI32 = AtomicI32::new(-1);
/// What the user clicked and did not get: 1 on, 0 off, -1 nothing.
static WANT: AtomicI32 = AtomicI32::new(-1);
fn is_on(state: i32) -> bool { matches!(state, 2 | 4) }
/// Why the switch is not where the user wanted it. None once it is, also when that was done in Settings.
fn why(state: i32, want: i32) -> Option<&'static str> {
    if want < 0 || is_on(state) == (want == 1) { return None; }
    Some(match state {
        1 => "Windows has this switched off. Switch it on in Settings, under Apps, Startup",
        3 | 4 => "Your organization decides what starts with Windows on this PC",
        _ => crate::ui::NO_AUTOSTART,
    })
}

/// What was last heard from Windows, so it costs nothing to ask in every frame.
pub fn starts_with_windows() -> bool { is_on(STATE.load(Relaxed)) }
pub fn trouble() -> Option<&'static str> { why(STATE.load(Relaxed), WANT.load(Relaxed)) }
/// Windows answers later, so what goes wrong is in `trouble`.
pub fn autostart(on: bool) -> bool { crate::tray::startup(Some(on)); true }
pub fn autostart_blocked() -> bool { false }
/// It may have been switched in Windows meanwhile.
pub fn look() { crate::tray::startup(None); }
/// After the user switched it off in Windows, only they can switch it on again, in Settings.
pub fn autostart_unblock() { if STATE.load(Relaxed) == 1 { crate::tray::show_startup(); } }

type Obj = *mut c_void;
/// Lets go of the object at the end.
struct Own(Obj);
impl Drop for Own { fn drop(&mut self) { unsafe { std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj) -> u32>(method(self.0, 2))(self.0); } } }
unsafe fn method(o: Obj, n: usize) -> *const c_void { *(*(o as *const *const *const c_void)).add(n) }
/// Calls method `n`, which gives back an object.
unsafe fn object(o: &Own, n: usize) -> Option<Own> {
    let mut r: Obj = null_mut();
    (std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj, *mut Obj) -> HRESULT>(method(o.0, n))(o.0, &mut r) >= 0 && !r.is_null()).then(|| Own(r))
}
/// Calls method `n`, which gives back a number.
unsafe fn number(o: &Own, n: usize) -> Option<i32> {
    let mut r = 0;
    (std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj, *mut i32) -> HRESULT>(method(o.0, n))(o.0, &mut r) >= 0).then_some(r)
}
struct Text(HString);
impl Text { unsafe fn new(s: &str) -> Option<Self> { let w: Vec<u16> = s.encode_utf16().collect(); let mut h = null_mut(); (WindowsCreateString(w.as_ptr(), w.len() as u32, &mut h) >= 0).then_some(Text(h)) } }
impl Drop for Text { fn drop(&mut self) { unsafe { WindowsDeleteString(self.0); } } }
unsafe fn factory(class: &str, id: u128) -> Option<Own> {
    let mut r: Obj = null_mut();
    (RoGetActivationFactory(Text::new(class)?.0, &GUID::from_u128(id), &mut r) >= 0 && !r.is_null()).then(|| Own(r))
}
/// Waits for something Windows does in the background, but never for long.
unsafe fn done(o: &Own) -> bool {
    let mut r: Obj = null_mut();
    let info = GUID::from_u128(0x00000036_0000_0000_C000_000000000046); // IAsyncInfo
    if std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj, *const GUID, *mut Obj) -> HRESULT>(method(o.0, 0))(o.0, &info, &mut r) < 0 || r.is_null() { return false; }
    let info = Own(r);
    for _ in 0..200 { match number(&info, 7) { Some(0) => std::thread::sleep(Duration::from_millis(10)), s => return s == Some(1) } }
    false
}
/// Not on the main thread, which winit sets up for windows in another way.
fn with_windows<T>(f: impl FnOnce() -> Option<T>) -> Option<T> { unsafe { let ok = RoInitialize(RO_INIT_MULTITHREADED) >= 0; let r = f(); if ok { RoUninitialize(); } r } }

/// Asks Windows, or switches it first. Slow, so only from the helper thread in `tray.rs`.
pub fn update(want: Option<bool>) {
    let s = with_windows(|| unsafe {
        let all = factory("Windows.ApplicationModel.StartupTask", 0xee5b60bd_a148_41a7_b26e_e8b88a1e62f8)?;
        let (name, mut op) = (Text::new(TASK)?, null_mut());
        if std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj, HString, *mut Obj) -> HRESULT>(method(all.0, 7))(all.0, name.0, &mut op) < 0 || op.is_null() { return None; }
        let op = Own(op);
        let task = if done(&op) { object(&op, 8)? } else { return None };
        let now = number(&task, 8)?;
        match want {
            // For desktop apps Windows shows no question of its own. Ours was answered before.
            Some(true) if now == 0 => { let op = object(&task, 6)?; if done(&op) { return number(&op, 8); } }
            Some(false) if now == 2 => { std::mem::transmute::<*const c_void, unsafe extern "system" fn(Obj) -> HRESULT>(method(task.0, 7))(task.0); }
            _ => {}
        }
        number(&task, 8)
    });
    // No answer says nothing new about the switch.
    if let Some(s) = s { STATE.store(s, Relaxed); }
    if let Some(on) = want { WANT.store(on as i32, Relaxed); }
    // Forgotten once it is right, so switching it later in Windows brings no message.
    if trouble().is_none() { WANT.store(-1, Relaxed); }
}

/// Starts this app again inside its package. Windows starts it outside otherwise, where it finds neither its settings
/// nor its startup switch.
pub fn again(args: &[&str]) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::*};
    let Ok(exe) = std::env::current_exe() else { return false };
    let app: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut cmd: Vec<u16> = [34].into_iter().chain(exe.as_os_str().encode_wide()).chain([34]).chain(args.iter().flat_map(|a| [32].into_iter().chain(a.encode_utf16()))).chain([0]).collect();
    unsafe {
        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
        // Numbers, not bytes, because Windows wants it aligned.
        let mut room = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = room.as_mut_ptr().cast();
        if size == 0 || InitializeProcThreadAttributeList(list, 1, 0, &mut size) == 0 { return false; }
        let inside = 4_u32; // PROCESS_CREATION_DESKTOP_APP_BREAKAWAY_OVERRIDE
        let mut si: STARTUPINFOEXW = std::mem::zeroed();
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.lpAttributeList = list;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY as usize, (&inside as *const u32).cast(), 4, null_mut(), std::ptr::null()) != 0
            && CreateProcessW(app.as_ptr(), cmd.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, EXTENDED_STARTUPINFO_PRESENT, std::ptr::null(), std::ptr::null(), &si.StartupInfo, &mut pi) != 0;
        DeleteProcThreadAttributeList(list);
        if ok { CloseHandle(pi.hProcess); CloseHandle(pi.hThread); }
        ok
    }
}
/// Windows started it at sign-in, so it goes straight to the tray. The Store version gets no `--startup`.
pub fn at_sign_in() -> bool {
    std::thread::spawn(|| with_windows(|| unsafe { number(&object(&factory("Windows.ApplicationModel.AppInstance", 0x9d11e77f_9ea6_47af_a6ec_46784c5ba254)?, 7)?, 6) }) == Some(1020)).join().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn states() {
        for (s, on) in [(-1, false), (0, false), (1, false), (2, true), (3, false), (4, true)] { assert_eq!(is_on(s), on, "{s}"); }
    }
    #[test]
    fn says_what_did_not_work() {
        for s in -1..=4 { assert_eq!(why(s, -1), None, "{s}"); }
        for (s, want) in [(2, 1), (4, 1), (0, 0), (1, 0), (3, 0), (-1, 0)] { assert_eq!(why(s, want), None, "{s} {want}"); }
        for (s, want, says) in [(1, 1, "Settings"), (3, 1, "organization"), (4, 0, "organization"), (0, 1, "not allow"), (-1, 1, "not allow"), (2, 0, "not allow")] { assert!(why(s, want).unwrap().contains(says), "{s} {want}"); }
    }
    /// Without a package Windows says no. That must neither crash nor count as on.
    #[test]
    fn outside_the_store() { assert!(!at_sign_in()); update(None); assert!(!starts_with_windows() && trouble().is_none()); update(Some(true)); assert!(trouble().is_some()); }
    #[test]
    fn the_manifest_knows_the_task() { assert!(include_str!("../store/AppxManifest.xml").contains(&format!("TaskId=\"{TASK}\""))); }
}
