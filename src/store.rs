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
fn is_on(state: i32) -> bool { matches!(state, 2 | 4) }
/// Only the user can switch it on again, in Settings.
fn is_blocked(state: i32) -> bool { matches!(state, 1 | 3) }

/// What was last heard from Windows, so it costs nothing to ask in every frame.
pub fn starts_with_windows() -> bool { is_on(STATE.load(Relaxed)) }
pub fn autostart_blocked() -> bool { is_blocked(STATE.load(Relaxed)) }
pub fn autostart(on: bool) -> bool { crate::tray::startup(Some(on)); true }
/// It may have been switched in Windows meanwhile.
pub fn look() { crate::tray::startup(None); }
pub fn autostart_unblock() { if autostart_blocked() { crate::tray::show_startup(); } }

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
    STATE.store(s.unwrap_or(-1), Relaxed);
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
        for (s, on, blocked) in [(-1, false, false), (0, false, false), (1, false, true), (2, true, false), (3, false, true), (4, true, false)] { assert_eq!((is_on(s), is_blocked(s)), (on, blocked), "{s}"); }
    }
    /// Without a package Windows says no. That must neither crash nor count as on.
    #[test]
    fn outside_the_store() { assert!(!at_sign_in()); update(None); assert!(!starts_with_windows() && !autostart_blocked()); }
    #[test]
    fn the_manifest_knows_the_task() { assert!(include_str!("../store/AppxManifest.xml").contains(&format!("TaskId=\"{TASK}\""))); }
}
