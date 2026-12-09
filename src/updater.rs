//! Self-update for the portable app.
//!
//! Each GitHub release carries `latest.json` (version, zip URL, sha256) next to
//! the zip. It is read from `releases/latest/download/latest.json`, a plain
//! file download that GitHub does not rate-limit (the REST API allows only 60
//! calls an hour per IP). The same file is mirrored in the repo for raw and
//! jsDelivr, and the API is only the last fallback.
//!
//! Installing: download the zip, check its sha256, unpack it, then swap every
//! file and folder next to the exe. A running exe can't be overwritten but can
//! be renamed, so old files become `*.old` (deleted on the next start) and on
//! any error they are put back. Then the new exe starts and this one quits.

use crate::engine;
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;

pub const REPO: &str = "hungry-detective/personal-installer";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Name of the exe inside the release zip.
const ZIP_EXE: &str = "PersonalInstaller.exe";
const OLD: &str = ".old";

#[derive(Clone, Debug, Deserialize)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Clone, Debug, Default)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    /// Download progress 0..1 (None while the size is unknown).
    Downloading(Option<f32>),
    Installing,
    Failed(String),
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::Idle));
static UI: OnceLock<egui::Context> = OnceLock::new();

pub fn state() -> State {
    STATE.lock().unwrap().clone()
}

fn set(s: State) {
    *STATE.lock().unwrap() = s;
    if let Some(c) = UI.get() {
        c.request_repaint();
    }
}

pub fn set_ui(ctx: &egui::Context) {
    let _ = UI.set(ctx.clone());
}

pub fn busy() -> bool {
    matches!(state(), State::Checking | State::Downloading(_) | State::Installing)
}

fn agent(timeout: Option<u64>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(timeout.map(Duration::from_secs))
        .user_agent(concat!("PersonalInstaller/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn get_text(url: &str) -> Result<String, String> {
    agent(Some(20)).get(url).call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())
}

/// Reads the newest release info, trying sources that don't count against
/// GitHub's API limit first.
pub fn latest() -> Result<Release, String> {
    let sources = [
        format!("https://github.com/{REPO}/releases/latest/download/latest.json"),
        format!("https://raw.githubusercontent.com/{REPO}/main/latest.json"),
        format!("https://cdn.jsdelivr.net/gh/{REPO}@main/latest.json"),
    ];
    let mut errors = vec![];
    for url in &sources {
        match get_text(url).and_then(|t| serde_json::from_str::<Release>(&t).map_err(|e| e.to_string())) {
            Ok(r) if !r.version.is_empty() && r.url.starts_with("https://") => return Ok(r),
            Ok(_) => errors.push("incomplete latest.json".to_string()),
            Err(e) => errors.push(e),
        }
    }
    // Last resort: the API (rate-limited) pointing at the release's latest.json.
    let api = get_text(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string()))
        .and_then(|v| {
            let url = v["assets"]
                .as_array()
                .and_then(|a| a.iter().find(|x| x["name"] == "latest.json"))
                .and_then(|x| x["browser_download_url"].as_str())
                .ok_or("no latest.json in the release")?
                .to_string();
            serde_json::from_str::<Release>(&get_text(&url)?).map_err(|e| e.to_string())
        });
    api.map_err(|e| {
        errors.push(e);
        errors.join("; ")
    })
}

pub fn is_newer(r: &Release) -> bool {
    engine::compare_versions(r.version.trim_start_matches('v'), VERSION) > 0
}

/// Checks on this thread and updates the shared state. Some(release) when an
/// update is available.
pub fn check() -> Option<Release> {
    if busy() {
        return None;
    }
    set(State::Checking);
    match latest() {
        Ok(r) if is_newer(&r) => {
            set(State::Available(r.clone()));
            Some(r)
        }
        Ok(_) => {
            set(State::UpToDate);
            None
        }
        Err(e) => {
            set(State::Failed(format!("Couldn't check for updates: {e}")));
            None
        }
    }
}

pub fn check_bg() {
    std::thread::spawn(check);
}

fn exe_dir() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    Some((exe, dir))
}

fn work_dir(dir: &Path) -> PathBuf {
    dir.join(crate::DATA_DIR).join("update")
}

/// Downloads, verifies, installs and restarts. Runs on its own thread.
pub fn update_bg(r: Release) {
    if busy() {
        return;
    }
    set(State::Downloading(None));
    std::thread::spawn(move || {
        let Some((exe, dir)) = exe_dir() else {
            set(State::Failed("Couldn't find where the app is".into()));
            return;
        };
        match download(&r, &work_dir(&dir), |p| set(State::Downloading(p))).and_then(|zip| {
            set(State::Installing);
            install(&zip, &dir, &exe)
        }) {
            Ok(new_exe) => restart(&new_exe),
            Err(e) => set(State::Failed(format!("Update failed: {e}"))),
        }
    });
}

/// Downloads the release zip into `work` and checks its sha256.
pub fn download(r: &Release, work: &Path, progress: impl Fn(Option<f32>)) -> Result<PathBuf, String> {
    fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let zip = work.join(format!("PersonalInstaller-{}.zip", r.version));
    let part = zip.with_extension("zip.part");
    let mut last_err = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        match fetch(&r.url, &part, &progress) {
            Ok(()) => {
                last_err.clear();
                break;
            }
            Err(e) => last_err = e,
        }
    }
    if !last_err.is_empty() {
        return Err(last_err);
    }
    let got = engine::sha256_file(&part).map_err(|e| e.to_string())?;
    if !got.eq_ignore_ascii_case(r.sha256.trim()) {
        let _ = fs::remove_file(&part);
        return Err("the download's checksum didn't match, so it was not installed".into());
    }
    let _ = fs::remove_file(&zip);
    fs::rename(&part, &zip).map_err(|e| e.to_string())?;
    Ok(zip)
}

pub(crate) fn fetch(url: &str, dest: &Path, progress: &impl Fn(Option<f32>)) -> Result<(), String> {
    let mut resp = agent(None).get(url).call().map_err(|e| e.to_string())?;
    let total: Option<u64> = resp.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok());
    let mut file = File::create(dest).map_err(|e| e.to_string())?;
    let mut reader = resp.body_mut().as_reader();
    let (mut buf, mut done) = (vec![0u8; 64 * 1024], 0u64);
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        progress(total.map(|t| (done as f32 / t as f32).min(1.0)));
    }
    if total.is_some_and(|t| done < t) {
        return Err("the connection closed early".into());
    }
    Ok(())
}

/// Unpacks `zip` and swaps its contents into `dir`. The zip's exe takes the
/// place of `exe` (whatever it's called). Returns the exe to start.
pub fn install(zip: &Path, dir: &Path, exe: &Path) -> Result<PathBuf, String> {
    let work = zip.parent().ok_or("bad update folder")?;
    let unpacked = work.join("new");
    let _ = fs::remove_dir_all(&unpacked);
    let f = File::open(zip).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(f).and_then(|mut a| a.extract(&unpacked)).map_err(|e| format!("couldn't unpack: {e}"))?;
    // A zip with one top folder: use what's inside it.
    let mut root = unpacked.clone();
    let entries: Vec<_> = fs::read_dir(&root).map_err(|e| e.to_string())?.flatten().collect();
    if entries.len() == 1 && entries[0].path().is_dir() {
        root = entries[0].path();
    }
    if !root.join(ZIP_EXE).is_file() {
        return Err(format!("{ZIP_EXE} is missing from the update"));
    }
    let exe_name = exe.file_name().ok_or("bad exe path")?.to_os_string();
    let data = std::ffi::OsString::from(crate::DATA_DIR);

    // (target, backup) pairs, to put back if something fails.
    let mut moved: Vec<(PathBuf, Option<PathBuf>)> = vec![];
    let result = (|| -> io::Result<()> {
        for e in fs::read_dir(&root)?.flatten() {
            let name = e.file_name();
            // Never touch the user's settings.
            if name == data {
                continue;
            }
            let target = if name == ZIP_EXE { dir.join(&exe_name) } else { dir.join(&name) };
            let backup = if target.exists() {
                let b = old_name(&target);
                remove_any(&b);
                fs::rename(&target, &b)?;
                Some(b)
            } else {
                None
            };
            moved.push((target.clone(), backup));
            fs::rename(e.path(), &target)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        for (target, backup) in moved.into_iter().rev() {
            remove_any(&target);
            if let Some(b) = backup {
                let _ = fs::rename(b, &target);
            }
        }
        return Err(format!("couldn't replace the app's files ({e}). Nothing was changed."));
    }
    // Old folders aren't in use: remove them now. The old exe goes next start.
    for (_, b) in &moved {
        if let Some(b) = b {
            if b.is_dir() {
                let _ = fs::remove_dir_all(b);
            }
        }
    }
    let _ = fs::remove_dir_all(&unpacked);
    let _ = fs::remove_file(zip);
    Ok(dir.join(exe_name))
}

fn old_name(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(OLD);
    PathBuf::from(s)
}

fn remove_any(p: &Path) {
    if p.is_dir() {
        let _ = fs::remove_dir_all(p);
    } else if p.exists() {
        let _ = fs::remove_file(p);
    }
}

/// Starts the new exe (same arguments, plus --updated) and quits this one.
fn restart(new_exe: &Path) {
    let args: Vec<String> = std::env::args().skip(1).filter(|a| a != "--updated" && a != "--update-now").collect();
    crate::tray::release_instance();
    match std::process::Command::new(new_exe).args(&args).arg("--updated").spawn() {
        Ok(_) => {
            crate::tray::quit();
        }
        Err(e) => {
            // Files are already new: the next manual start runs the new version.
            let _ = crate::tray::claim_instance();
            set(State::Failed(format!("Updated, but couldn't restart ({e}). Please start the app again.")));
        }
    }
}

/// Removes leftovers of an earlier update (old exe, old folders, download
/// folder). The old exe may still be closing, so this retries for a while.
pub fn cleanup() {
    let Some((_, dir)) = exe_dir() else { return };
    std::thread::spawn(move || {
        for _ in 0..10 {
            let mut left = false;
            for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.to_string_lossy().ends_with(OLD) {
                    remove_any(&p);
                    left |= p.exists();
                }
            }
            if !left {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        let w = work_dir(&dir);
        if w.is_dir() {
            // Keep a half-finished download? No: versions change; start clean.
            let _ = fs::remove_dir_all(w);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real GitHub: newest release info, download, and install into a fake
    /// app folder (no restart).
    #[test]
    #[ignore]
    fn update_from_github() {
        let r = latest().expect("latest.json");
        println!("latest: {r:?}");
        let base = std::env::temp_dir().join("pi-update-test");
        let _ = fs::remove_dir_all(&base);
        let app = base.join("app");
        fs::create_dir_all(app.join("OBS Mic Filter")).unwrap();
        fs::write(app.join("My Installer.exe"), b"old exe").unwrap();
        fs::write(app.join("OBS Mic Filter").join("stale.txt"), b"old").unwrap();
        fs::create_dir_all(app.join(crate::DATA_DIR)).unwrap();
        fs::write(app.join(crate::DATA_DIR).join("keep.txt"), b"settings").unwrap();
        let zip = download(&r, &work_dir(&app), |_| {}).expect("download");
        let exe = install(&zip, &app, &app.join("My Installer.exe")).expect("install");
        assert!(fs::metadata(&exe).unwrap().len() > 1_000_000, "new exe in place");
        assert!(app.join("OBS Mic Filter").join("Apply-Mic-Filter.ps1").is_file());
        assert!(!app.join("OBS Mic Filter").join("stale.txt").exists(), "old folder replaced");
        assert_eq!(fs::read(app.join(crate::DATA_DIR).join("keep.txt")).unwrap(), b"settings");
        assert!(app.join("My Installer.exe.old").is_file(), "old exe kept until next start");
        println!("ok: {}", exe.display());
    }
}
