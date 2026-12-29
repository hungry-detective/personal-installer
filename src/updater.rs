//! Self-update for the portable app.
//!
//! Each GitHub release carries `latest.json` (version, zip URL, sha256) next to
//! the zip. It is read from `releases/latest/download/latest.json`, a plain
//! file download that GitHub does not rate-limit (the REST API allows only 60
//! calls an hour per IP). The same file is mirrored in the repo for raw and
//! jsDelivr, and the API is only the last fallback.
//!
//! Installing: download the zip (continuing after a dropped connection), check
//! its sha256, unpack it, then swap every file. A running exe can't be
//! overwritten but can be renamed, so old files become `*.old` (deleted on the
//! next start) and on any error they are put back. Files that aren't in the zip
//! (settings, OBS backups in `archive`) are never touched. Then the new exe
//! starts and this one quits. With "update automatically" on, all of this
//! happens without a click, but never while a job is running.

use crate::engine;
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
    /// Downloaded, waiting for a running install to finish.
    Waiting,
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
    matches!(state(), State::Checking | State::Downloading(_) | State::Waiting | State::Installing)
}

pub fn installing() -> bool {
    matches!(state(), State::Installing)
}

/// Jobs (installs, downloads, mic filter) running right now. The app never
/// restarts itself in the middle of one.
static JOBS: AtomicUsize = AtomicUsize::new(0);
/// "Update Personal Installer automatically" in Settings.
static AUTO: AtomicBool = AtomicBool::new(true);

/// Counts as a running job until dropped.
pub struct JobGuard;

pub fn job() -> JobGuard {
    JOBS.fetch_add(1, Ordering::SeqCst);
    JobGuard
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        JOBS.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn set_auto(on: bool) {
    AUTO.store(on, Ordering::SeqCst);
}

/// True if a found update should install itself. Not right after an update, so
/// a wrongly labelled release can't restart the app over and over.
pub fn auto() -> bool {
    AUTO.load(Ordering::SeqCst) && !std::env::args().any(|a| a == "--updated")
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

/// Reads the newest release info. The release's own file comes first: it is a
/// plain download, not an API call, so GitHub's hourly limit doesn't apply.
/// The mirrors can lag behind, so the newest of them wins. The API is asked
/// only when nothing else answered.
pub fn latest() -> Result<Release, String> {
    let read = |url: &str| -> Result<Release, String> {
        let r: Release = serde_json::from_str(&get_text(url)?).map_err(|e| e.to_string())?;
        if r.version.is_empty() || r.sha256.trim().len() != 64 || !r.url.starts_with("https://") {
            return Err("incomplete latest.json".into());
        }
        Ok(r)
    };
    let mut errors = vec![];
    let main = format!("https://github.com/{REPO}/releases/latest/download/latest.json");
    for attempt in 0..2 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        match read(&main) {
            Ok(r) => return Ok(r),
            Err(e) => errors.push(e),
        }
    }
    let mut best: Option<Release> = None;
    for url in [
        format!("https://raw.githubusercontent.com/{REPO}/main/latest.json"),
        format!("https://cdn.jsdelivr.net/gh/{REPO}@main/latest.json"),
    ] {
        match read(&url) {
            Ok(r) if best.as_ref().is_none_or(|b| engine::compare_versions(&r.version, &b.version) > 0) => best = Some(r),
            Ok(_) => {}
            Err(e) => errors.push(e),
        }
    }
    if let Some(r) = best {
        return Ok(r);
    }
    let api = get_text(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string()))
        .and_then(|v| {
            let url = v["assets"]
                .as_array()
                .and_then(|a| a.iter().find(|x| x["name"] == "latest.json"))
                .and_then(|x| x["browser_download_url"].as_str())
                .ok_or("no latest.json in the release")?
                .to_string();
            read(&url)
        });
    api.map_err(|e| {
        errors.push(e);
        errors.dedup();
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

/// The check at start: installs the update by itself when that is turned on
/// (or `force`d by --update-now).
pub fn check_at_start(force: bool) {
    std::thread::spawn(move || {
        if let Some(r) = check() {
            if force || auto() {
                update_bg(r);
            }
        }
    });
}

fn exe_dir() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    Some((exe, dir))
}

fn work_dir(dir: &Path) -> PathBuf {
    dir.join(crate::DATA_DIR).join("update")
}

/// Downloads, verifies, installs and restarts. Runs on its own thread and
/// waits for running jobs before it touches anything.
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
            loop {
                while JOBS.load(Ordering::SeqCst) > 0 {
                    if !matches!(state(), State::Waiting) {
                        set(State::Waiting);
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                // From here on the window starts no new job; check once more
                // for one that began at the same moment.
                set(State::Installing);
                std::thread::sleep(Duration::from_millis(300));
                if JOBS.load(Ordering::SeqCst) == 0 {
                    break;
                }
            }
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
    fetch(&r.url, &part, &progress)?;
    let got = engine::sha256_file(&part).map_err(|e| e.to_string())?;
    if !got.eq_ignore_ascii_case(r.sha256.trim()) {
        let _ = fs::remove_file(&part);
        return Err("the download's checksum didn't match, so it was not installed".into());
    }
    let _ = fs::remove_file(&zip);
    fs::rename(&part, &zip).map_err(|e| e.to_string())?;
    Ok(zip)
}

/// Downloads `url` to `dest`. A dropped or stalled connection continues where
/// it stopped; it gives up after 4 tries in a row without any progress.
pub(crate) fn fetch(url: &str, dest: &Path, progress: &impl Fn(Option<f32>)) -> Result<(), String> {
    let len = || fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    let (mut stuck, mut last) = (0, String::new());
    for _ in 0..60 {
        let before = len();
        match fetch_once(url, dest, before, progress) {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
        stuck = if len() > before { 0 } else { stuck + 1 };
        if stuck >= 4 {
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    Err(last)
}

fn fetch_once(url: &str, dest: &Path, have: u64, progress: &impl Fn(Option<f32>)) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        // Per try, so a stalled connection can't hang the update forever.
        .timeout_recv_body(Some(Duration::from_secs(120)))
        .user_agent(concat!("PersonalInstaller/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut req = agent.get(url);
    if have > 0 {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let mut resp = match req.call() {
        Ok(r) => r,
        Err(e) => {
            if matches!(e, ureq::Error::StatusCode(416)) {
                let _ = fs::remove_file(dest);
            }
            return Err(e.to_string());
        }
    };
    let header = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
    // 206 = the server continues where we stopped; anything else starts over.
    let resume = resp.status().as_u16() == 206 && header("content-range").is_some_and(|r| r.starts_with(&format!("bytes {have}-")));
    let mut done = if resume { have } else { 0 };
    let total = header("content-length").and_then(|v| v.parse::<u64>().ok()).map(|n| n + done);
    let mut file = fs::OpenOptions::new().create(true).write(true).truncate(false).open(dest).map_err(|e| e.to_string())?;
    file.set_len(done).and_then(|_| file.seek(io::SeekFrom::End(0))).map_err(|e| e.to_string())?;
    let mut reader = resp.body_mut().as_reader();
    let mut buf = vec![0u8; 64 * 1024];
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

/// Every file under `root`, as paths relative to it.
fn files_in(root: &Path) -> io::Result<Vec<PathBuf>> {
    let (mut out, mut dirs) = (vec![], vec![PathBuf::new()]);
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(root.join(&d))? {
            let e = e?;
            let rel = d.join(e.file_name());
            if e.file_type()?.is_dir() {
                dirs.push(rel);
            } else {
                out.push(rel);
            }
        }
    }
    Ok(out)
}

/// Renames, trying again for a moment: antivirus often holds new files.
fn rename_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(_) if tries < 5 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(400));
            }
            r => return r,
        }
    }
}

/// Unpacks `zip` and swaps its files into `dir`. The zip's exe takes the place
/// of `exe` (whatever it's called) and goes last, so a power cut halfway still
/// leaves an exe that starts. Files that aren't in the zip stay. Returns the
/// exe to start.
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
    let mut files = files_in(&root).map_err(|e| e.to_string())?;
    // Never touch the user's settings.
    files.retain(|f| !f.starts_with(crate::DATA_DIR));
    files.sort_by_key(|f| f == Path::new(ZIP_EXE));

    // (target, backup) pairs, to put back if something fails.
    let mut moved: Vec<(PathBuf, Option<PathBuf>)> = vec![];
    let result = (|| -> io::Result<()> {
        for rel in &files {
            let target = if rel == Path::new(ZIP_EXE) { dir.join(&exe_name) } else { dir.join(rel) };
            if let Some(p) = target.parent() {
                fs::create_dir_all(p)?;
            }
            let backup = if target.exists() {
                let b = old_name(&target);
                let _ = fs::remove_file(&b);
                rename_retry(&target, &b)?;
                Some(b)
            } else {
                None
            };
            moved.push((target.clone(), backup));
            rename_retry(&root.join(rel), &target)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        for (target, backup) in moved.into_iter().rev() {
            let _ = fs::remove_file(&target);
            if let Some(b) = backup {
                let _ = rename_retry(&b, &target);
            }
        }
        return Err(format!("couldn't replace the app's files ({e}). The old version was put back."));
    }
    // The running exe can't be deleted yet: cleanup() does it on the next start.
    for (_, b) in &moved {
        if let Some(b) = b {
            let _ = fs::remove_file(b);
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

/// Starts the new exe (same arguments, plus --updated) and quits this one. The
/// new copy waits for this one to finish saving its settings.
fn restart(new_exe: &Path) {
    let mut args = vec![];
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--updated" | "--update-now" | "--tray" | "--no-elevate" => {}
            "--wait-pid" => {
                it.next();
            }
            _ => args.push(a),
        }
    }
    // Come back the way it was: hidden in the tray, or on screen.
    if !crate::tray::window_open() {
        args.push("--tray".into());
    } else if !crate::is_admin() {
        args.push("--no-elevate".into());
    }
    args.extend(["--wait-pid".into(), std::process::id().to_string()]);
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

/// Called first thing in main: `--wait-pid N` waits until the old copy is gone.
pub fn wait_for_old_copy() {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    let pid = std::env::args().skip_while(|a| a != "--wait-pid").nth(1).and_then(|p| p.parse::<u32>().ok());
    if let Some(pid) = pid {
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                WaitForSingleObject(h, 10_000);
                CloseHandle(h);
            }
        }
    }
}

/// Removes leftovers of an earlier update: the download folder, the old exe and
/// old mic filter files. Only names an update makes, never other `*.old` files
/// next to the exe. Call it only in the one running copy.
pub fn cleanup() {
    let Some((exe, dir)) = exe_dir() else { return };
    // Before any new download can start in it.
    let _ = fs::remove_dir_all(work_dir(&dir));
    std::thread::spawn(move || {
        for _ in 0..10 {
            if leftovers(&exe, &dir).iter().filter(|p| fs::remove_file(p).is_err()).count() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

fn leftovers(exe: &Path, dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Some(old_name(exe)).into_iter().filter(|p| p.is_file()).collect();
    let mic = dir.join(engine::MIC_TOOLKIT);
    v.extend(
        files_in(&mic)
            .unwrap_or_default()
            .into_iter()
            .filter(|f| !f.starts_with("archive") && f.to_string_lossy().ends_with(OLD))
            .map(|f| mic.join(f)),
    );
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join("pi-update-test").join(name);
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(p: PathBuf, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn read(p: PathBuf) -> String {
        fs::read_to_string(p).unwrap()
    }

    /// An app folder with an old version, and an update zip in its work folder.
    fn fake(name: &str) -> (PathBuf, PathBuf) {
        let app = temp(name);
        put(app.join("My Installer.exe"), "old exe");
        put(app.join("notes.old"), "user's file");
        put(app.join("OBS Mic Filter/Apply.ps1"), "old script");
        put(app.join("OBS Mic Filter/archive/backup/scene.json"), "obs backup");
        put(app.join(crate::DATA_DIR).join("settings.ron"), "settings");
        let zip = work_dir(&app).join("u.zip");
        fs::create_dir_all(zip.parent().unwrap()).unwrap();
        let mut z = zip::ZipWriter::new(File::create(&zip).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (n, b) in [
            ("App/PersonalInstaller.exe", "new exe"),
            ("App/OBS Mic Filter/Apply.ps1", "new script"),
            ("App/OBS Mic Filter/sub/New.ps1", "added"),
            ("App/Personal Installer data/settings.ron", "must not be used"),
        ] {
            z.start_file(n, o).unwrap();
            z.write_all(b.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        (app, zip)
    }

    #[test]
    fn install_replaces_files_and_keeps_yours() {
        let (app, zip) = fake("ok");
        let exe = install(&zip, &app, &app.join("My Installer.exe")).unwrap();
        assert_eq!(read(exe.clone()), "new exe");
        assert_eq!(read(app.join("OBS Mic Filter/Apply.ps1")), "new script");
        assert_eq!(read(app.join("OBS Mic Filter/sub/New.ps1")), "added");
        assert_eq!(read(app.join("OBS Mic Filter/archive/backup/scene.json")), "obs backup");
        assert_eq!(read(app.join(crate::DATA_DIR).join("settings.ron")), "settings");
        // Only an update's own leftovers are cleaned.
        put(app.join("My Installer.exe.old"), "x");
        put(app.join("OBS Mic Filter/a.dll.old"), "x");
        assert_eq!(leftovers(&exe, &app).len(), 2);
        assert_eq!(read(app.join("notes.old")), "user's file");
    }

    #[test]
    fn failed_install_puts_the_old_version_back() {
        use std::os::windows::fs::OpenOptionsExt;
        let (app, zip) = fake("locked");
        // Open without sharing: the exe (swapped last) can't be renamed.
        let lock = fs::OpenOptions::new().read(true).share_mode(0).open(app.join("My Installer.exe")).unwrap();
        assert!(install(&zip, &app, &app.join("My Installer.exe")).is_err());
        drop(lock);
        assert_eq!(read(app.join("My Installer.exe")), "old exe");
        assert_eq!(read(app.join("OBS Mic Filter/Apply.ps1")), "old script");
        assert!(!app.join("OBS Mic Filter/sub/New.ps1").exists());
        assert_eq!(leftovers(&app.join("My Installer.exe"), &app).len(), 0);
    }

    /// The server drops the connection every 100 kB; the download continues.
    #[test]
    fn download_continues_after_a_dropped_connection() {
        let body: Vec<u8> = (0..250_000u32).map(|i| (i % 251) as u8).collect();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/u.zip", l.local_addr().unwrap());
        let data = body.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                let mut b = [0u8; 4096];
                let n = s.read(&mut b).unwrap();
                let req = String::from_utf8_lossy(&b[..n]).to_ascii_lowercase();
                let from: usize = req.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()?.parse().ok()).unwrap_or(0);
                let head = if from > 0 {
                    format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\n", data.len() - 1, data.len())
                } else {
                    "HTTP/1.1 200 OK\r\n".to_string()
                };
                let _ = write!(s, "{head}Content-Length: {}\r\nConnection: close\r\n\r\n", data.len() - from);
                let _ = s.write_all(&data[from..(from + 100_000).min(data.len())]);
            }
        });
        let dest = temp("resume").join("u.zip.part");
        fetch(&url, &dest, &|_| {}).unwrap();
        assert!(fs::read(&dest).unwrap() == body);
    }

    /// Real GitHub: newest release info, download and install into a fake app
    /// folder (no restart).
    #[test]
    #[ignore]
    fn update_from_github() {
        let r = latest().expect("latest.json");
        println!("latest: {r:?}");
        let app = temp("github");
        put(app.join("My Installer.exe"), "old exe");
        // Start from a cut-off download, to prove GitHub continues it.
        let work = work_dir(&app);
        fs::create_dir_all(&work).unwrap();
        let zip = download(&r, &work, |_| {}).expect("download");
        let part = zip.with_extension("zip.part");
        fs::rename(&zip, &part).unwrap();
        fs::OpenOptions::new().write(true).open(&part).unwrap().set_len(5_000_000).unwrap();
        let zip = download(&r, &work, |_| {}).expect("continued download");
        let exe = install(&zip, &app, &app.join("My Installer.exe")).expect("install");
        assert!(fs::metadata(&exe).unwrap().len() > 1_000_000, "new exe in place");
        assert!(app.join("OBS Mic Filter/Apply-Mic-Filter.ps1").is_file());
    }
}
