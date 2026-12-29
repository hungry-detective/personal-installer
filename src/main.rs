#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod engine;
mod gui;
mod portable;
mod tray;
mod updater;
mod worker;

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

/// Starts this exe again with the UAC prompt. True if the new copy started.
pub fn relaunch_elevated() -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let Ok(exe) = std::env::current_exe() else { return false };
    let verb = wide("runas".as_ref());
    let file = wide(exe.as_os_str());
    // Pass our own arguments on (e.g. --dir), quoted for paths with spaces.
    let args: Vec<String> = std::env::args().skip(1).map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a }).collect();
    let params = wide(args.join(" ").as_ref());
    // Let the new copy past the single-instance check.
    tray::release_instance();
    let r = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), params.as_ptr(), std::ptr::null(), SW_SHOWNORMAL)
    };
    r as isize > 32
}

/// The real OS architecture (also correct for x64 apps running on ARM64).
pub fn os_arch() -> String {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
    let (mut process, mut native) = (0u16, 0u16);
    let ok = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) } != 0;
    if ok {
        match native {
            0x8664 => return "x64".into(),
            0xAA64 => return "arm64".into(),
            0x014C => return "x86".into(),
            0x01C4 => return "arm".into(),
            _ => {}
        }
    }
    match std::env::var("PROCESSOR_ARCHITECTURE").unwrap_or_default().to_uppercase().as_str() {
        "ARM64" => "arm64".into(),
        "X86" => "x86".into(),
        _ => "x64".into(),
    }
}

/// How far (in pixels) Windows pushes a maximized borderless window past each
/// screen edge: its invisible resize frame. We pad by this so nothing is cut off.
pub fn maximized_overhang_px() -> f32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXPADDEDBORDER, SM_CXSIZEFRAME};
    let px = unsafe { GetSystemMetrics(SM_CXSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER) };
    if px > 0 { px as f32 } else { 8.0 }
}

/// Window size that fits the screen's work area (screen minus taskbar).
/// Called before the window exists, while the process is not yet DPI aware,
/// so Windows reports the area in scaled units, the same units egui uses.
/// Returns (inner size, outer top-left position), centered in the work area.
pub fn fit_to_screen() -> ([f32; 2], [f32; 2]) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
    let mut r = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut r as *mut RECT).cast(), 0) };
    let (x0, y0) = (r.left as f32, r.top as f32);
    let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
    const TITLE_BAR: f32 = 32.0;
    let size = [(w * 0.85).min(810.0), ((h - TITLE_BAR) * 0.9).min(505.0)];
    let pos = [x0 + (w - size[0]) / 2.0, y0 + (h - size[1] - TITLE_BAR) / 2.0];
    (size, pos)
}

/// Settings and the icon cache live in this folder next to the exe (portable).
pub const DATA_DIR: &str = "Personal Installer data";

/// Earlier builds were called Vibetool: keep their settings.
fn migrate_old_name() {
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.to_path_buf())) {
        let (old, new) = (dir.join("Vibetool-settings"), dir.join(DATA_DIR));
        if old.is_dir() && !new.exists() {
            let _ = std::fs::rename(old, new);
        }
    }
    tray::migrate_autostart();
}

fn main() -> eframe::Result {
    updater::wait_for_old_copy();
    migrate_old_name();
    // Installers need admin rights: ask once at startup instead of per app.
    // If the UAC prompt is declined, the app still opens and shows a warning.
    // One copy only: a second launch brings the running one to the front.
    if !tray::claim_instance() {
        return Ok(());
    }
    // Started with Windows (--tray): no UAC prompt at login.
    let no_elevate = std::env::args().any(|a| a == "--no-elevate" || a == "--tray");
    if !is_admin() && !no_elevate && relaunch_elevated() {
        return Ok(());
    }

    // Only now: an earlier exit above must not clear a running copy's download.
    updater::cleanup();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Personal Installer")
            .with_icon(egui::IconData { rgba: include_bytes!("../assets/icon_64.rgba").to_vec(), width: 64, height: 64 })
            .with_inner_size(fit_to_screen().0)
            .with_min_inner_size([720.0, 420.0])
            // Borderless: we draw our own title bar. Never transparent, which is
            // what causes black windows with OpenGL on many Windows 10 PCs.
            .with_decorations(false)
            .with_transparent(false)
            .with_resizable(true),
        centered: true,
        // Always size to the current screen instead of restoring an old size
        // that may not fit (e.g. after moving from a bigger monitor).
        persist_window: false,
        // Portable: settings live next to the exe, nothing in AppData. This must
        // be a file: with a folder, nothing is ever saved.
        persistence_path: std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(DATA_DIR).join("settings.ron"))),
        ..Default::default()
    };
    eframe::run_native("Personal Installer", options, Box::new(|cc| Ok(Box::new(gui::VibeApp::new(cc)))))
}
