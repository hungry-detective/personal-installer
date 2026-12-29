//! System tray: icon with a menu, background update checks, Windows
//! notifications, one running copy, and "Start with Windows". Plain Win32.
//!
//! The tray window is a message-only window on the GUI thread, so the GUI's
//! own message loop delivers its clicks. The update check runs on its own
//! thread, so it works while the main window is hidden (hidden windows
//! don't repaint, so the GUI can't drive it).

use crate::config::AppDef;
use crate::engine;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "PersonalInstallerTray";
const WM_TRAY: u32 = WM_APP + 1;
/// Sent by a second copy of the app: "show yourself".
const WM_SHOW: u32 = WM_APP + 2;
const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;
const ID_OPEN: usize = 1;
const ID_CHECK: usize = 2;
const ID_QUIT: usize = 3;
/// Background checks: shortly after start, then every 12 hours.
const FIRST_CHECK: Duration = Duration::from_secs(120);
const CHECK_EVERY: Duration = Duration::from_secs(12 * 3600);

struct State {
    main: AtomicIsize,
    tray: AtomicIsize,
    instance: AtomicIsize,
    egui: Mutex<Option<egui::Context>>,
    apps: Mutex<Vec<AppDef>>,
    auto: AtomicBool,
    check_now: AtomicBool,
    quitting: AtomicBool,
    shown: AtomicBool,
    updates: AtomicUsize,
}

static S: LazyLock<State> = LazyLock::new(|| State {
    main: AtomicIsize::new(0),
    tray: AtomicIsize::new(0),
    instance: AtomicIsize::new(0),
    egui: Mutex::new(None),
    apps: Mutex::new(vec![]),
    auto: AtomicBool::new(true),
    check_now: AtomicBool::new(false),
    quitting: AtomicBool::new(false),
    shown: AtomicBool::new(false),
    updates: AtomicUsize::new(0),
});

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_into(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

// ---------------------------------------------------------------- one copy

/// True if this is the only running copy. Otherwise asks the running copy to
/// show its window and returns false.
pub fn claim_instance() -> bool {
    let name = wide("Local\\PersonalInstallerSingleInstance");
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let cls = wide(CLASS);
            let w = FindWindowExW(HWND_MESSAGE, std::ptr::null_mut(), cls.as_ptr(), std::ptr::null());
            if !w.is_null() {
                PostMessageW(w, WM_SHOW, 0, 0);
            }
            if !h.is_null() {
                CloseHandle(h);
            }
            return false;
        }
        S.instance.store(h as isize, Ordering::SeqCst);
    }
    true
}

/// Lets a new copy start (used right before restarting as administrator).
pub fn release_instance() {
    let h = S.instance.swap(0, Ordering::SeqCst);
    if h != 0 {
        unsafe { CloseHandle(h as _) };
    }
}

// ---------------------------------------------------------------- tray icon

fn nid(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = hwnd;
    n.uID = 1;
    n
}

/// Creates the tray icon. `main` is the app window's HWND.
pub fn init(main: isize, ctx: egui::Context) {
    if S.tray.load(Ordering::SeqCst) != 0 {
        return;
    }
    S.main.store(main, Ordering::SeqCst);
    *S.egui.lock().unwrap() = Some(ctx);
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide(CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinst;
        wc.lpszClassName = cls.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(0, cls.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), hinst, std::ptr::null());
        if hwnd.is_null() {
            return;
        }
        // An admin copy must still hear "show yourself" from a normal copy.
        ChangeWindowMessageFilterEx(hwnd, WM_SHOW, MSGFLT_ALLOW, std::ptr::null_mut());
        S.tray.store(hwnd as isize, Ordering::SeqCst);

        let mut n = nid(hwnd);
        n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        n.uCallbackMessage = WM_TRAY;
        let size = GetSystemMetrics(SM_CXSMICON);
        // Resource 1 is the app icon embedded by build.rs.
        n.hIcon = LoadImageW(hinst, 1 as _, IMAGE_ICON, size, size, 0) as _;
        copy_into(&mut n.szTip, "Personal Installer");
        Shell_NotifyIconW(NIM_ADD, &n);
    }
    start_checker();
}

/// Removes the tray icon (call on exit).
pub fn shutdown() {
    let h = S.tray.swap(0, Ordering::SeqCst);
    if h != 0 {
        let n = nid(h as HWND);
        unsafe { Shell_NotifyIconW(NIM_DELETE, &n) };
    }
}

pub fn active() -> bool {
    S.tray.load(Ordering::SeqCst) != 0
}

/// Shows a Windows notification from the tray icon.
pub fn notify(title: &str, text: &str) {
    let h = S.tray.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    let mut n = nid(h as HWND);
    n.uFlags = NIF_INFO;
    n.dwInfoFlags = NIIF_INFO;
    copy_into(&mut n.szInfoTitle, title);
    copy_into(&mut n.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) };
}

fn set_tip(text: &str) {
    let h = S.tray.load(Ordering::SeqCst);
    if h == 0 {
        return;
    }
    let mut n = nid(h as HWND);
    n.uFlags = NIF_TIP;
    copy_into(&mut n.szTip, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) };
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            match lp as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => show_main(),
                WM_RBUTTONUP => unsafe { menu(h) },
                _ => {}
            }
            0
        }
        WM_SHOW => {
            show_main();
            0
        }
        WM_COMMAND => {
            match wp & 0xffff {
                ID_OPEN => show_main(),
                ID_CHECK => S.check_now.store(true, Ordering::SeqCst),
                ID_QUIT => quit(),
                _ => {}
            }
            0
        }
        _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
}

unsafe fn menu(h: HWND) {
    unsafe {
        let m = CreatePopupMenu();
        let n = S.updates.load(Ordering::SeqCst);
        let open = wide(if n > 0 { "Open Personal Installer (updates ready)" } else { "Open Personal Installer" });
        let check = wide("Check for updates now");
        let quit = wide("Quit");
        AppendMenuW(m, MF_STRING, ID_OPEN, open.as_ptr());
        AppendMenuW(m, MF_STRING, ID_CHECK, check.as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(m, MF_STRING, ID_QUIT, quit.as_ptr());
        SetMenuDefaultItem(m, ID_OPEN as u32, 0);
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        SetForegroundWindow(h);
        TrackPopupMenu(m, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, 0, h, std::ptr::null());
        PostMessageW(h, WM_NULL, 0, 0);
        DestroyMenu(m);
    }
}

// ---------------------------------------------------------------- main window

fn repaint() {
    if let Some(c) = S.egui.lock().unwrap().as_ref() {
        c.request_repaint();
    }
}

pub fn show_main() {
    let h = S.main.load(Ordering::SeqCst) as HWND;
    if h.is_null() {
        return;
    }
    unsafe {
        ShowWindow(h, SW_SHOW);
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
    }
    S.shown.store(true, Ordering::SeqCst);
    repaint();
}

pub fn hide_main() {
    let h = S.main.load(Ordering::SeqCst) as HWND;
    if !h.is_null() {
        unsafe { ShowWindow(h, SW_HIDE) };
    }
}

fn main_visible() -> bool {
    let h = S.main.load(Ordering::SeqCst) as HWND;
    !h.is_null() && unsafe { IsWindowVisible(h) != 0 && IsIconic(h) == 0 && GetForegroundWindow() == h }
}

/// The window is on screen or minimized, not hidden in the tray.
pub fn window_open() -> bool {
    let h = S.main.load(Ordering::SeqCst) as HWND;
    !h.is_null() && unsafe { IsWindowVisible(h) != 0 }
}

/// True once after the window was brought back from the tray.
pub fn take_shown() -> bool {
    S.shown.swap(false, Ordering::SeqCst)
}

/// Quit for real (tray menu, or restarting as administrator).
pub fn quit() {
    S.quitting.store(true, Ordering::SeqCst);
    let h = S.main.load(Ordering::SeqCst) as HWND;
    // A hidden window can't run a frame to close itself: show it first.
    show_main();
    if !h.is_null() {
        unsafe { PostMessageW(h, WM_CLOSE, 0, 0) };
    }
    // Safety net: if the window doesn't close, end the process.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(4));
        shutdown();
        std::process::exit(0);
    });
}

pub fn quitting() -> bool {
    S.quitting.load(Ordering::SeqCst)
}

// ---------------------------------------------------------------- background checks

/// The GUI keeps the app list here so background checks see changes.
pub fn set_apps(apps: &[AppDef]) {
    *S.apps.lock().unwrap() = apps.to_vec();
}

pub fn set_auto(on: bool) {
    S.auto.store(on, Ordering::SeqCst);
}

pub fn check_now() {
    S.check_now.store(true, Ordering::SeqCst);
}

fn start_checker() {
    std::thread::spawn(|| {
        let start = Instant::now();
        let mut last: Option<Instant> = None;
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let asked = S.check_now.swap(false, Ordering::SeqCst);
            let due = S.auto.load(Ordering::SeqCst)
                && match last {
                    None => start.elapsed() >= FIRST_CHECK,
                    Some(t) => t.elapsed() >= CHECK_EVERY,
                };
            if !asked && !due {
                continue;
            }
            last = Some(Instant::now());
            // A new version of this app itself.
            if let Some(r) = crate::updater::check() {
                // By itself, unless the user is looking at the app right now.
                if crate::updater::auto() && !main_visible() {
                    crate::updater::update_bg(r);
                    continue;
                }
                notify(
                    &format!("Personal Installer {} is available", r.version),
                    "Open the app and click \"Update\" in the title bar. It restarts by itself.",
                );
            }
            let apps = S.apps.lock().unwrap().clone();
            let found = find_updates(&apps);
            S.updates.store(found.len(), Ordering::SeqCst);
            if found.is_empty() {
                set_tip("Personal Installer · all apps up to date");
                if asked {
                    notify("All apps are up to date", "Personal Installer checked your apps. Nothing to update.");
                }
                continue;
            }
            let n = found.len();
            set_tip(&format!("Personal Installer · {n} update{} ready", if n == 1 { "" } else { "s" }));
            // No pop-up while the user is already looking at the app.
            if asked || !main_visible() {
                let mut text: Vec<String> = found.iter().take(4).map(|(a, from, to)| format!("{a}  {from} → {to}")).collect();
                if n > 4 {
                    text.push(format!("and {} more", n - 4));
                }
                text.push("Click to open Personal Installer.".into());
                notify(&format!("{n} update{} ready", if n == 1 { "" } else { "s" }), &text.join("\n"));
            }
        }
    });
}

/// Installed apps with a newer version on winget: (name, installed, latest).
fn find_updates(apps: &[AppDef]) -> Vec<(String, String, String)> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::SeqCst);
                let Some(app) = apps.get(k) else { break };
                if let Some((from, to)) = engine::app_update(app) {
                    out.lock().unwrap().push((k, app.name.clone(), from, to));
                }
            });
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|(_, a, b, c)| (a, b, c)).collect()
}

// ---------------------------------------------------------------- start with Windows

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn autostart() -> bool {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>("Personal Installer"))
        .is_ok()
}

/// Earlier builds were called Vibetool: move their "Start with Windows"
/// entry to the new name and exe.
pub fn migrate_autostart() {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_ALL_ACCESS) else { return };
    if key.get_value::<String, _>("Vibetool").is_ok() {
        let _ = key.delete_value("Vibetool");
        let _ = set_autostart(true);
    }
}

pub fn set_autostart(on: bool) -> std::io::Result<()> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY)?;
    if on {
        let exe: PathBuf = std::env::current_exe()?;
        key.set_value("Personal Installer", &format!("\"{}\" --tray", exe.display()))
    } else {
        match key.delete_value("Personal Installer") {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
}
