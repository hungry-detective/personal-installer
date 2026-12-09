//! Everything that touches the system: winget, the registry, installer files,
//! silent installs. All functions here block, so they only ever run on the
//! worker thread, never on the UI thread.

use crate::config::AppDef;
use regex::Regex;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;

// ---------------------------------------------------------------- events

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Head,
    Info,
    Action,
    Ok,
    Warn,
    Err,
    Dim,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Queued,
    Checking,
    Downloading,
    Installing,
    Copying,
    UpToDate,
    Updated,
    Installed,
    Skipped(String),
    Failed(String),
}

pub enum Event {
    Log(Level, String, String),
    Installed(usize, Option<String>),
    Local(usize, Option<String>, Option<String>),
    Latest(usize, Option<String>),
    Phase(usize, Phase),
    Progress(usize, Option<f32>),
    Overall(usize, usize, String),
    Winget(Option<String>),
    Search(String, Vec<SearchHit>),
    /// Live download detail for one row: (index, "12.3 / 40.0 MB", MB/s).
    Detail(usize, String, f32),
    /// Full info for the detail panel.
    Details(usize, Box<AppDetails>),
    /// App icon as 32x32 RGBA pixels.
    Icon(usize, Vec<u8>),
    /// OBS mic filter setup state.
    MicStatus(MicStatus),
    /// Browse page icon by winget Id.
    WebIcon(String, Vec<u8>),
    Finished,
}

/// Shared handle the worker uses to report back to the window and the log file.
#[derive(Clone)]
pub struct Ctx {
    pub dir: PathBuf,
    pub arch: String,
    pub tx: Sender<Event>,
    pub log_file: Arc<Mutex<Option<File>>>,
    pub egui: egui::Context,
    pub cancel: Arc<AtomicBool>,
}

impl Ctx {
    pub fn send(&self, ev: Event) {
        let _ = self.tx.send(ev);
        self.egui.request_repaint();
    }
    pub fn log(&self, lvl: Level, msg: impl Into<String>) {
        let msg = msg.into();
        write_log_file(&self.log_file, &msg);
        self.send(Event::Log(lvl, chrono::Local::now().format("%H:%M:%S").to_string(), msg));
    }
    pub fn phase(&self, i: usize, p: Phase) {
        self.send(Event::Phase(i, p));
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

pub fn write_log_file(file: &Mutex<Option<File>>, msg: &str) {
    if let Ok(mut g) = file.lock() {
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "[{}] {}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), msg);
        }
    }
}

// ---------------------------------------------------------------- processes

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn cmd(program: impl AsRef<OsStr>) -> Command {
    let mut c = Command::new(program);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

fn winget(args: &[&str]) -> Command {
    let mut c = cmd("winget");
    c.args(args);
    c
}

pub struct Out {
    pub code: i32,
    pub text: String,
}

/// Runs a command and streams its output line by line (`\r` counts as a line
/// break too, so winget's progress bar arrives as separate updates).
fn run_capture(mut c: Command, mut on_line: impl FnMut(&str)) -> io::Result<Out> {
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn()?;
    let mut stderr = child.stderr.take().expect("piped stderr");
    let err_thread = thread::spawn(move || {
        let mut b = Vec::new();
        let _ = stderr.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut text = String::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    let mut flush = |pending: &mut Vec<u8>, text: &mut String| {
        if pending.is_empty() {
            return;
        }
        let line = String::from_utf8_lossy(pending).into_owned();
        pending.clear();
        on_line(&line);
        text.push_str(&line);
        text.push('\n');
    };
    loop {
        let n = match stdout.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for &b in &buf[..n] {
            if b == b'\r' || b == b'\n' {
                flush(&mut pending, &mut text);
            } else {
                pending.push(b);
            }
        }
    }
    flush(&mut pending, &mut text);
    let status = child.wait()?;
    text.push_str(&err_thread.join().unwrap_or_default());
    Ok(Out { code: status.code().unwrap_or(-1), text })
}

fn capture(c: Command) -> String {
    run_capture(c, |_| {}).map(|o| o.text).unwrap_or_default()
}

/// Runs an installer without capturing output. Installers often start the
/// installed app at the end, which would keep a captured pipe open forever.
fn run_quiet(mut c: Command) -> io::Result<i32> {
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(c.status()?.code().unwrap_or(-1))
}

// ---------------------------------------------------------------- helpers

static RE_SIZE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)([\d.]+)\s*(KB|MB|GB)\s*/\s*([\d.]+)\s*(KB|MB|GB)").unwrap());
static RE_PCT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\D{0,40}?(\d{1,3})\s*%\s*$").unwrap());
static RE_SHOW_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^Version:\s*(\S+)").unwrap());
static RE_ANY_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+(?:\.\d+)+)").unwrap());
static RE_APPX_DEP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)0x80073CF0|0x80073CFB|0x80073CF3|0x80073D02|dependency|dependencies").unwrap());

fn parse_progress(line: &str) -> Option<f32> {
    let unit = |u: &str| match u.to_ascii_uppercase().as_str() {
        "GB" => 1024.0 * 1024.0,
        "MB" => 1024.0,
        _ => 1.0,
    };
    if let Some(c) = RE_SIZE.captures(line) {
        let done: f32 = c[1].parse().ok()?;
        let total: f32 = c[3].parse().ok()?;
        let (d, t) = (done * unit(&c[2]), total * unit(&c[4]));
        if t > 0.0 {
            return Some((d / t).clamp(0.0, 1.0));
        }
    }
    let t = line.trim();
    if let Some(c) = RE_PCT.captures(t) {
        let p: f32 = c[1].parse().ok()?;
        return Some((p / 100.0).clamp(0.0, 1.0));
    }
    None
}

fn is_noise(line: &str) -> bool {
    let t = line.trim();
    t.is_empty()
        || t.chars().all(|ch| "-\\|/ ".contains(ch))
        || t.contains('█')
        || t.contains('▒')
        || parse_progress(t).is_some()
}

/// Case-insensitive match with `*` and `?` wildcards.
pub fn wildcard(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let s: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut si) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(sp) = star {
            pi = sp + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// "2.2.0" -> "2.2" so an MSI's 2.2.0 equals winget's 2.2.
fn normalize(v: &str) -> String {
    let s = v.replace('_', ".");
    let mut parts: Vec<&str> = s.split('.').collect();
    while parts.len() > 2 && parts.last().is_some_and(|p| !p.is_empty() && p.chars().all(|c| c == '0')) {
        parts.pop();
    }
    parts.join(".")
}

/// 0 = equal, positive = `a` is newer, negative = `b` is newer (or unknown).
pub fn compare_versions(a: &str, b: &str) -> i32 {
    let (a, b) = (normalize(a), normalize(b));
    let nums = |s: &str| -> Option<Vec<u64>> {
        let v: Option<Vec<u64>> = s.split('.').map(|p| p.parse().ok()).collect();
        v.filter(|v| !v.is_empty() && v.len() <= 6)
    };
    if let (Some(x), Some(y)) = (nums(&a), nums(&b)) {
        for i in 0..x.len().max(y.len()) {
            let (l, r) = (x.get(i).copied().unwrap_or(0), y.get(i).copied().unwrap_or(0));
            if l != r {
                return if l > r { 1 } else { -1 };
            }
        }
        return 0;
    }
    if a.eq_ignore_ascii_case(&b) { 0 } else { -1 }
}

// ---------------------------------------------------------------- queries

pub fn winget_version() -> Option<String> {
    let out = run_capture(winget(&["--version"]), |_| {}).ok()?;
    let v = out.text.trim().to_string();
    (out.code == 0 && !v.is_empty()).then_some(v)
}

fn parse_list_version(out: &str, id: &str) -> Option<String> {
    let re = Regex::new(&format!(r"(?i){}\s+(?:[<>]\s+)?(\S+)", regex::escape(id))).ok()?;
    out.lines().find_map(|l| re.captures(l).map(|c| c[1].to_string()))
}

fn winget_installed(id: &str, store: bool) -> Option<String> {
    let mut args = vec!["list", "--id", id, "--exact"];
    if store {
        args.extend(["--source", "msstore"]);
    }
    args.extend(["--disable-interactivity", "--accept-source-agreements"]);
    parse_list_version(&capture(winget(&args)), id)
}

pub fn winget_latest(id: &str) -> Option<String> {
    let out = capture(winget(&["show", "--id", id, "--exact", "--disable-interactivity", "--accept-source-agreements"]));
    RE_SHOW_VERSION.captures(&out).map(|c| c[1].to_string())
}

/// Installed Store/MSIX package version for this user, read from the
/// AppModel repository in the registry (the same data Get-AppxPackage reads).
fn appx_version(name: &str) -> Option<String> {
    appx_packages(name).into_iter().map(|(v, _)| v).max_by(|a, b| compare_versions(a, b).cmp(&0))
}

/// (version, package folder) of main packages whose name contains `name`.
/// Key names look like "Publisher.Name_1.2.3.0_x64__publisherid".
fn appx_packages(name: &str) -> Vec<(String, Option<PathBuf>)> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let want = name.to_ascii_lowercase().replace(' ', "");
    let Ok(repo) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages")
    else {
        return vec![];
    };
    repo.enum_keys()
        .flatten()
        .filter_map(|k| {
            let parts: Vec<&str> = k.split('_').collect();
            // name, version, arch, resource id (empty = main package), publisher id
            if parts.len() != 5 || !parts[3].is_empty() || !parts[0].to_ascii_lowercase().contains(&want) {
                return None;
            }
            let root = repo.open_subkey(&k).and_then(|s| s.get_value::<String, _>("PackageRootFolder")).ok().map(PathBuf::from);
            Some((parts[1].to_string(), root))
        })
        .collect()
}

/// Add/Remove Programs lookup: catches apps installed outside winget.
fn arp_version(patterns: &[String], exclude: Option<&str>) -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const U: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const U32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    let roots = [(HKEY_LOCAL_MACHINE, U), (HKEY_LOCAL_MACHINE, U32), (HKEY_CURRENT_USER, U)];
    for pat in patterns {
        for (root, path) in roots {
            let Ok(key) = RegKey::predef(root).open_subkey(path) else { continue };
            for name in key.enum_keys().flatten() {
                let Ok(sub) = key.open_subkey(&name) else { continue };
                let Ok(display) = sub.get_value::<String, _>("DisplayName") else { continue };
                if wildcard(pat, &display) && !exclude.is_some_and(|e| wildcard(e, &display)) {
                    let v = sub.get_value::<String, _>("DisplayVersion").ok().filter(|v| !v.trim().is_empty());
                    return Some(v.unwrap_or_else(|| "installed".into()));
                }
            }
        }
    }
    None
}

/// Installed version, or None when the app is not installed.
/// winget first, then AppX (MSIX), then Add/Remove Programs.
pub fn installed_version(app: &AppDef) -> Option<String> {
    if app.store {
        return winget_installed(&app.id, true);
    }
    if !app.id.is_empty() {
        if let Some(v) = winget_installed(&app.id, false) {
            return Some(v);
        }
    }
    if let Some(n) = &app.appx_name {
        if let Some(v) = appx_version(n) {
            return Some(v);
        }
    }
    if !app.installed_name.is_empty() {
        return arp_version(&app.installed_name, app.installed_exclude.as_deref());
    }
    None
}

const INSTALLER_EXTS: [&str; 6] = ["exe", "msi", "msix", "msixbundle", "appx", "appxbundle"];

fn is_installer(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| INSTALLER_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Newest installer in the folder that matches one of the patterns.
pub fn local_file(dir: &Path, patterns: &[String]) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            patterns.iter().any(|p| wildcard(p, &n))
        })
        .filter(|e| is_installer(&e.path()))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

fn msi_version(path: &Path) -> Option<String> {
    let mut pkg = msi::open(path).ok()?;
    let q = msi::Select::table("Property").with(msi::Expr::col("Property").eq(msi::Expr::string("ProductVersion")));
    let rows = pkg.select_rows(q).ok()?;
    for row in rows {
        if let Some(s) = row["Value"].as_str() {
            return Some(s.to_string());
        }
    }
    None
}

fn version_from_name(name: &str, regex: Option<&str>) -> Option<String> {
    if let Some(re) = regex.and_then(|r| Regex::new(r).ok()) {
        if let Some(c) = re.captures(name) {
            let v = c.get(1)?.as_str().replace('_', ".");
            let v = v.trim_end_matches('.');
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    RE_ANY_VERSION.captures(name).map(|c| c[1].to_string())
}

/// MSI: trust the embedded ProductVersion. EXE: the file name is the only signal.
pub fn local_version(path: &Path, regex: Option<&str>) -> Option<String> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("msi")) {
        if let Some(v) = msi_version(path) {
            return Some(v);
        }
    }
    version_from_name(&path.file_name()?.to_string_lossy(), regex)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// ---------------------------------------------------------------- actions

/// Removes leftovers from earlier runs (.yaml sidecars, temp download folders)
/// and refreshes winget's sources.
pub fn cleanup(c: &Ctx) {
    if let Ok(entries) = fs::read_dir(&c.dir) {
        let yamls: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("yaml")))
            .collect();
        if !yamls.is_empty() {
            let n = yamls.iter().filter(|p| fs::remove_file(p).is_ok()).count();
            c.log(Level::Dim, format!("Cleaned {n} stale .yaml sidecar file(s) from a previous run."));
        }
    }
    if let Ok(entries) = fs::read_dir(std::env::temp_dir()) {
        let mut count = 0;
        let mut freed: u64 = 0;
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() && e.file_name().to_string_lossy().starts_with("dl_") {
                freed += dir_size(&p);
                if fs::remove_dir_all(&p).is_ok() {
                    count += 1;
                }
            }
        }
        if count > 0 {
            c.log(Level::Dim, format!("Cleaned {count} leftover download folder(s) from %TEMP% ({} MB freed).", freed / 1_048_576));
        }
    }
    if let Ok(entries) = fs::read_dir(c.dir.join(PARTIAL)) {
        let week = std::time::Duration::from_secs(7 * 86400);
        for e in entries.flatten() {
            if e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > week) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    c.log(Level::Dim, "Refreshing winget sources...");
    let _ = capture(winget(&["source", "update", "--disable-interactivity"]));
}

fn dir_size(p: &Path) -> u64 {
    fs::read_dir(p)
        .map(|rd| {
            rd.flatten()
                .map(|e| {
                    let p = e.path();
                    if p.is_dir() { dir_size(&p) } else { e.metadata().map(|m| m.len()).unwrap_or(0) }
                })
                .sum()
        })
        .unwrap_or(0)
}

fn find_downloaded(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_installer(p))
        .max_by_key(|p| p.metadata().map(|m| m.len()).unwrap_or(0))
}

/// Older installers go to "Previous\" (one per app) so an update can be rolled back.
pub const PREVIOUS: &str = "Previous";
/// Unfinished downloads wait here so they can resume later.
pub const PARTIAL: &str = ".partial";

fn retire_old_installers(c: &Ctx, patterns: &[String], keep: &Path) {
    let Ok(entries) = fs::read_dir(&c.dir) else { return };
    let old: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p != keep && is_installer(p) && patterns.iter().any(|pat| wildcard(pat, &file_name(p))))
        .collect();
    if old.is_empty() {
        return;
    }
    let prev = c.dir.join(PREVIOUS);
    let _ = fs::create_dir_all(&prev);
    if let Ok(entries) = fs::read_dir(&prev) {
        for e in entries.flatten() {
            if patterns.iter().any(|pat| wildcard(pat, &e.file_name().to_string_lossy())) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    for p in old {
        let n = file_name(&p);
        if fs::rename(&p, prev.join(&n)).is_err() && fs::remove_file(&p).is_err() {
            c.log(Level::Warn, format!("Kept for now (locked by another process): {n}"));
        }
    }
}

/// The installer kept from before the last update, if any.
pub fn previous_file(dir: &Path, app: &AppDef) -> Option<PathBuf> {
    local_file(&dir.join(PREVIOUS), &app.patterns)
}

/// Phase 1 for one app: make sure the folder holds the latest installer.
/// Returns the installer to use (new or existing), if any.
pub fn update_one(c: &Ctx, i: usize, app: &AppDef) -> Option<PathBuf> {
    c.phase(i, Phase::Checking);
    let local = local_file(&c.dir, &app.patterns);
    let local_ver = local.as_deref().and_then(|f| local_version(f, app.version_regex.as_deref()));
    c.send(Event::Local(i, local.as_deref().map(file_name), local_ver.clone()));

    let latest = winget_latest(&app.id);
    c.send(Event::Latest(i, latest.clone()));
    let Some(latest) = latest else {
        c.log(Level::Warn, format!("{}: could not get the latest version from winget, keeping the local file.", app.name));
        c.phase(i, Phase::Failed("winget lookup failed".into()));
        return local;
    };
    let latest = latest.replace('_', ".");

    if let (Some(_), Some(lv)) = (&local, &local_ver) {
        let cmp = compare_versions(lv, &latest);
        if cmp >= 0 {
            if cmp == 0 {
                c.log(Level::Ok, format!("{} {lv} is up to date.", app.name));
            } else {
                c.log(Level::Ok, format!("{}: local {lv} is newer than winget {latest}, keeping it.", app.name));
            }
            c.phase(i, Phase::UpToDate);
            return local;
        }
    }

    let from = match (&local, &local_ver) {
        (Some(f), v) => format!("{} ({})", file_name(f), v.as_deref().unwrap_or("?")),
        _ => "(missing)".into(),
    };
    c.log(Level::Action, format!("{}: {from} → {latest}. Downloading...", app.name));
    c.phase(i, Phase::Downloading);
    c.send(Event::Progress(i, None));

    let safe: String = app.name.chars().map(|ch| if ch.is_alphanumeric() { ch } else { '_' }).collect();
    let tmp = std::env::temp_dir().join(format!("dl_{safe}"));
    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::create_dir_all(&tmp);
    let tmp_s = tmp.to_string_lossy().into_owned();

    // Pass 1: this PC's architecture. Pass 2: winget's default, for packages
    // that only publish x86 installers (Avro, IDM).
    // Our own downloader first (real progress), winget's as the fallback.
    let mut downloaded = direct_download(c, i, app, &tmp);
    for arch in [Some(c.arch.as_str()), None] {
        if downloaded.is_some() || c.cancelled() {
            break;
        }
        let mut args = vec!["download", "--id", app.id.as_str(), "--exact"];
        if let Some(a) = arch {
            args.extend(["--architecture", a]);
        }
        args.extend([
            "--download-directory",
            tmp_s.as_str(),
            "--disable-interactivity",
            "--accept-source-agreements",
            "--accept-package-agreements",
            "--skip-dependencies",
        ]);
        let res = run_capture(winget(&args), |line| {
            if let Some(p) = parse_progress(line) {
                c.send(Event::Progress(i, Some(p)));
            } else if !is_noise(line) {
                c.log(Level::Dim, format!("    {}", line.trim()));
            }
        });
        if let Err(e) = res {
            c.log(Level::Err, format!("{}: could not run winget: {e}", app.name));
        }
        downloaded = find_downloaded(&tmp);
        if downloaded.is_some() {
            break;
        }
        if let Some(a) = arch {
            c.log(Level::Dim, format!("{}: no {a} installer, retrying with winget's default...", app.name));
        }
    }

    let Some(dl) = downloaded else {
        c.log(Level::Err, format!("{}: winget download produced no installer (kept the local file).", app.name));
        c.phase(i, Phase::Failed("Download failed".into()));
        let _ = fs::remove_dir_all(&tmp);
        return local;
    };

    // Copy the new file in first, then retire the old ones: a locked old file
    // must never stop the new one from arriving.
    let dest = c.dir.join(file_name(&dl));
    if let Err(e) = fs::rename(&dl, &dest).or_else(|_| fs::copy(&dl, &dest).map(|_| ())) {
        c.log(Level::Err, format!("{}: could not copy the download into the folder: {e}", app.name));
        c.phase(i, Phase::Failed("Copy failed".into()));
        let _ = fs::remove_dir_all(&tmp);
        return local;
    }
    retire_old_installers(c, &app.patterns, &dest);
    let _ = fs::remove_dir_all(&tmp);
    c.log(Level::Ok, format!("{} saved as {}", app.name, file_name(&dest)));
    match signature(&dest) {
        Some(sig) if sig.status == "HashMismatch" => {
            c.log(Level::Err, format!("{}: the installer's signature is broken (the file was changed). Deleted it.", app.name));
            let _ = fs::remove_file(&dest);
            c.phase(i, Phase::Failed("Signature broken".into()));
            return local;
        }
        Some(sig) if sig.valid() => c.log(Level::Dim, format!("    Signed by {}", sig.signer)),
        Some(_) => c.log(Level::Dim, "    Not digitally signed by the publisher (common for open-source apps)."),
        None => {}
    }
    let new_ver = local_version(&dest, app.version_regex.as_deref());
    c.send(Event::Local(i, Some(file_name(&dest)), new_ver));
    c.send(Event::Progress(i, None));
    c.phase(i, Phase::Updated);
    Some(dest)
}

pub enum Outcome {
    Installed,
    Skipped,
    Failed,
}

/// Phase 2 for one app: install it silently unless it is already installed.
pub fn install_one(c: &Ctx, i: usize, app: &AppDef, force: bool) -> Outcome {
    c.phase(i, Phase::Checking);
    if !force {
        if let Some(v) = installed_version(app) {
            c.log(Level::Warn, format!("Skipped {}: already installed ({v}). Turn on \"Force reinstall\" to reinstall.", app.name));
            c.send(Event::Installed(i, Some(v)));
            c.phase(i, Phase::Skipped("Already installed".into()));
            return Outcome::Skipped;
        }
    }

    if app.store {
        return install_via_winget(c, i, app);
    }

    let mut file = local_file(&c.dir, &app.patterns);
    if file.is_none() && !app.id.is_empty() {
        c.log(Level::Dim, format!("{}: installer not in the folder, downloading it now...", app.name));
        file = update_one(c, i, app).filter(|f| f.exists()).or_else(|| local_file(&c.dir, &app.patterns));
    }
    if c.cancelled() {
        return Outcome::Skipped;
    }
    // Apps added from Browse: the installer type is in the file name we gave
    // it ("..._nullsoft.exe"). Unknown types are left to winget.
    let mut app = app.clone();
    if app.silent.eq_ignore_ascii_case("WINGET") {
        let kind = file.as_deref().and_then(kind_from_file_name);
        match kind {
            Some(k) => app.silent = k.to_string(),
            None => return install_via_winget(c, i, &app),
        }
    }
    let Some(file) = file else {
        c.log(Level::Err, format!("{}: installer not found.", app.name));
        c.phase(i, Phase::Failed("Installer not found".into()));
        return Outcome::Failed;
    };
    run_installer(c, i, &app, &file)
}

/// Installs the previous installer kept in "Previous\".
pub fn rollback(c: &Ctx, i: usize, app: &AppDef) -> Outcome {
    let Some(file) = previous_file(&c.dir, app) else {
        c.log(Level::Err, format!("{}: there is no previous installer to roll back to.", app.name));
        return Outcome::Failed;
    };
    let mut app = app.clone();
    if app.silent.eq_ignore_ascii_case("WINGET") {
        match kind_from_file_name(&file) {
            Some(k) => app.silent = k.to_string(),
            None => {
                c.log(Level::Err, format!("{}: this installer type can't be rolled back automatically. Run it by hand: {}", app.name, file.display()));
                c.phase(i, Phase::Failed("Can't roll back".into()));
                return Outcome::Failed;
            }
        }
    }
    c.log(Level::Head, format!("Rolling back {} to {}", app.name, file_name(&file)));
    run_installer(c, i, &app, &file)
}

/// Runs one installer file silently, using the app's silent style.
fn run_installer(c: &Ctx, i: usize, app: &AppDef, file: &Path) -> Outcome {
    let file = file.to_path_buf();
    c.log(Level::Action, format!("Installing {} [{}]...", app.name, file_name(&file)));
    c.phase(i, Phase::Installing);
    c.send(Event::Progress(i, None));

    let is_msi = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("msi"));
    let code: i32 = if app.silent.eq_ignore_ascii_case("MSIX") {
        install_msix(c, app, &file)
    } else if is_msi || app.silent.eq_ignore_ascii_case("MSI") {
        let mut m = cmd("msiexec.exe");
        m.arg("/i").arg(&file).args(["/qn", "/norestart"]);
        run_quiet(m).unwrap_or(-1)
    } else {
        let args: &[&str] = match app.silent.to_ascii_uppercase().as_str() {
            "INNO" => &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"],
            "BURN" => &["/install", "/passive", "/norestart"],
            "BURNQ" => &["/install", "/quiet", "/norestart"],
            "IDM" => &["/SKIPDLG"],
            // AutoHotkey's installer is an AHK script, not NSIS: it rejects /S.
            "AHK" => &["/silent"],
            _ => &["/S"],
        };
        let mut e = cmd(&file);
        e.args(args);
        match run_quiet(e) {
            Ok(code) => code,
            Err(err) => {
                c.log(Level::Err, format!("    could not start the installer: {err}"));
                -1
            }
        }
    };

    if code == 0 || code == 3010 {
        let note = if code == 3010 { " A restart is needed to finish." } else { "" };
        c.log(Level::Ok, format!("Installed {}.{note}", app.name));
        c.send(Event::Installed(i, installed_version(app).or_else(|| Some("installed".into()))));
        c.phase(i, Phase::Installed);
        Outcome::Installed
    } else {
        c.log(Level::Err, format!("{} failed (exit code {code}). Run it manually: {}", app.name, file.display()));
        c.phase(i, Phase::Failed(format!("Exit code {code}")));
        Outcome::Failed
    }
}

/// Silent style from the installer type we stored in the file name.
fn kind_from_file_name(p: &Path) -> Option<&'static str> {
    let stem = p.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let kind = stem.rsplit('_').next()?;
    Some(match kind {
        "nullsoft" => "NSIS",
        "inno" => "INNO",
        "msi" | "wix" => "MSI",
        "burn" => "BURNQ",
        "msix" | "appx" => "MSIX",
        _ => return None,
    })
}

/// MSIX has no silent switch: Add-AppxPackage is the install.
fn install_msix(c: &Ctx, app: &AppDef, file: &Path) -> i32 {
    // Like Unblock-File: drop the "downloaded from the internet" mark.
    let _ = fs::remove_file(format!("{}:Zone.Identifier", file.display()));
    match add_package(file) {
        Ok(()) => 0,
        Err((code, msg)) => {
            // 0x80073D06: a higher version is already installed.
            if code == 0x80073D06 || msg.contains("higher version") {
                return 0;
            }
            let full = format!("0x{code:08X} {msg}");
            if RE_APPX_DEP.is_match(&full) {
                c.log(Level::Dim, format!("{}: the package needs other components, retrying with winget...", app.name));
                return run_capture(
                    winget(&[
                        "install", "--id", &app.id, "--exact", "--silent", "--disable-interactivity",
                        "--accept-source-agreements", "--accept-package-agreements",
                    ]),
                    |_| {},
                )
                .map(|o| o.code)
                .unwrap_or(-1);
            }
            c.log(Level::Err, format!("    {}", full.split_whitespace().collect::<Vec<_>>().join(" ")));
            1
        }
    }
}

/// Windows' own package installer API (what Add-AppxPackage uses).
fn add_package(file: &Path) -> Result<(), (u32, String)> {
    use windows::Foundation::Collections::IIterable;
    use windows::Foundation::Uri;
    use windows::Management::Deployment::{DeploymentOptions, PackageManager};
    use windows::core::HSTRING;
    let err = |e: windows::core::Error| (e.code().0 as u32, e.message().to_string());
    unsafe {
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
    }
    let uri = Uri::CreateUri(&HSTRING::from(file.as_os_str())).map_err(err)?;
    let pm = PackageManager::new().map_err(err)?;
    let op = pm
        .AddPackageAsync(&uri, None::<&IIterable<Uri>>, DeploymentOptions::ForceTargetApplicationShutdown)
        .map_err(err)?;
    let result = op.join().map_err(err)?;
    let code = result.ExtendedErrorCode().map(|h| h.0 as u32).unwrap_or(0);
    if code == 0 {
        Ok(())
    } else {
        Err((code, result.ErrorText().map(|t| String::from_utf16_lossy(&t)).unwrap_or_default()))
    }
}

// ---------------------------------------------------------------- direct download

/// What `winget show` says about the installer winget would pick.
#[derive(Debug, Clone)]
pub struct InstallerInfo {
    pub package: String,
    pub version: String,
    pub url: String,
    pub sha256: Option<String>,
    pub kind: String,
}

fn parse_show(out: &str) -> Option<InstallerInfo> {
    let field = |key: &str| {
        out.lines()
            .find_map(|l| l.trim().strip_prefix(key).map(|v| v.trim().to_string()))
            .filter(|v| !v.is_empty())
    };
    let package = out
        .lines()
        .find_map(|l| l.trim().strip_prefix("Found ").map(|r| r.rsplit_once(" [").map_or(r, |(n, _)| n).trim().to_string()))?;
    Some(InstallerInfo {
        package,
        version: field("Version:")?,
        url: field("Installer Url:")?,
        sha256: field("Installer SHA256:").map(|s| s.to_ascii_lowercase()),
        kind: field("Installer Type:").unwrap_or_else(|| "exe".into()).to_ascii_lowercase(),
    })
}

pub fn show_installer(id: &str, arch: Option<&str>) -> Option<InstallerInfo> {
    let mut args = vec!["show", "--id", id, "--exact"];
    if let Some(a) = arch {
        args.extend(["--architecture", a]);
    }
    args.extend(["--disable-interactivity", "--accept-source-agreements"]);
    parse_show(&capture(winget(&args)))
}

/// winget-style name, "Package_Version_Arch_Type.ext", so the app's
/// "Package_*" patterns find it and the installer type is kept for later.
fn installer_file_name(info: &InstallerInfo, arch: &str) -> String {
    let url_ext = info
        .url
        .split(['?', '#'])
        .next()
        .and_then(|p| p.rsplit('/').next())
        .and_then(|f| f.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()))
        .filter(|e| INSTALLER_EXTS.contains(&e.as_str()));
    let ext = url_ext.unwrap_or_else(|| match info.kind.as_str() {
        "msi" | "wix" => "msi".into(),
        "msix" | "appx" => "msix".into(),
        _ => "exe".into(),
    });
    let safe = |s: &str| s.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect::<String>();
    format!("{}_{}_{}_{}.{ext}", safe(&info.package), safe(&info.version), arch.to_ascii_uppercase(), info.kind)
}

pub(crate) fn sha256_file(p: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut f = File::open(p)?;
    let (mut h, mut buf) = (Sha256::new(), vec![0u8; 256 * 1024]);
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// One HTTP pass into `part`, continuing from its current size when the
/// server allows it (Range request).
fn fetch_into(c: &Ctx, i: usize, url: &str, part: &Path) -> Result<(), String> {
    use std::time::Instant;
    let have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let mut req = ureq::get(url);
    if have > 0 {
        req = req.header("Range", &format!("bytes={have}-"));
    }
    let resp = match req.call() {
        Ok(r) => r,
        // Already complete from an earlier run.
        Err(ureq::Error::StatusCode(416)) if have > 0 => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let resumed = have > 0 && resp.status().as_u16() == 206;
    let len: Option<u64> = resp.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok());
    let total = len.map(|l| if resumed { l + have } else { l });
    let mut file = if resumed { fs::OpenOptions::new().append(true).open(part) } else { File::create(part) }.map_err(|e| e.to_string())?;
    let mut done = if resumed { have } else { 0 };
    let start_done = done;
    if resumed {
        c.log(Level::Dim, format!("    Resuming from {:.1} MB", have as f64 / 1_048_576.0));
    }
    let mut reader = resp.into_body().into_reader();
    let mut buf = vec![0u8; 64 * 1024];
    let (start, mut last) = (Instant::now(), Instant::now());
    let mb = |b: u64| b as f64 / 1_048_576.0;
    loop {
        if c.cancelled() {
            return Err("Stopped".into());
        }
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if last.elapsed().as_millis() >= 150 {
            last = Instant::now();
            let speed = mb(done - start_done) / start.elapsed().as_secs_f64().max(0.001);
            c.send(Event::Progress(i, total.map(|t| (done as f32 / t as f32).min(1.0))));
            let size = match total {
                Some(t) => format!("{:.1} / {:.1} MB", mb(done), mb(t)),
                None => format!("{:.1} MB", mb(done)),
            };
            c.send(Event::Detail(i, size, speed as f32));
        }
    }
    if total.is_some_and(|t| done < t) {
        return Err("the connection closed early".into());
    }
    Ok(())
}

/// Downloads with live progress. A dropped connection resumes where it
/// stopped (3 retries); Stop keeps the partial file so the next run resumes.
/// The finished file is checked against winget's SHA256.
fn http_download(c: &Ctx, i: usize, url: &str, sha256: Option<&str>, dest: &Path) -> Result<(), String> {
    let part = dest.with_file_name(format!("{}.part", file_name(dest)));
    let mut err = None;
    for attempt in 0..4 {
        if attempt > 0 {
            if c.cancelled() {
                break;
            }
            c.log(Level::Dim, format!("    Connection dropped, retrying ({attempt}/3)..."));
            std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
        }
        match fetch_into(c, i, url, &part) {
            Ok(()) => {
                err = None;
                break;
            }
            Err(e) => {
                let stop = e == "Stopped";
                err = Some(e);
                if stop {
                    break;
                }
            }
        }
    }
    c.send(Event::Detail(i, String::new(), 0.0));
    if let Some(e) = err {
        return Err(e);
    }
    if let Some(want) = sha256 {
        let got = sha256_file(&part).map_err(|e| e.to_string())?;
        if got != want {
            let _ = fs::remove_file(&part);
            return Err("the file's checksum didn't match, so it was deleted".into());
        }
    }
    fs::rename(&part, dest).map_err(|e| e.to_string())
}

/// Download through our own HTTP client (real progress). Returns None when
/// winget has no direct URL for this package, so the caller can fall back.
fn direct_download(c: &Ctx, i: usize, app: &AppDef, tmp: &Path) -> Option<PathBuf> {
    let (info, arch) = match show_installer(&app.id, Some(&c.arch)) {
        Some(info) => (info, c.arch.clone()),
        None => (show_installer(&app.id, None)?, "neutral".to_string()),
    };
    // Downloads land in the folder's ".partial" (same drive: no slow copy, and
    // an unfinished file survives for resuming).
    let _ = tmp;
    let part_dir = c.dir.join(PARTIAL);
    let _ = fs::create_dir_all(&part_dir);
    hide(&part_dir);
    let dest = part_dir.join(installer_file_name(&info, &arch));
    c.log(Level::Dim, format!("    {}", info.url));
    match http_download(c, i, &info.url, info.sha256.as_deref(), &dest) {
        Ok(()) => {
            c.log(Level::Dim, if info.sha256.is_some() { "    Checksum verified" } else { "    Downloaded" });
            Some(dest)
        }
        Err(e) => {
            c.log(Level::Warn, format!("{}: direct download failed ({e}). Trying winget...", app.name));
            None
        }
    }
}

fn hide(p: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, SetFileAttributesW};
    let w: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe { SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_HIDDEN) };
}

// ---------------------------------------------------------------- signatures

#[derive(Clone, Debug)]
pub struct Signature {
    /// Valid, NotSigned, HashMismatch, UnknownError, ...
    pub status: String,
    pub signer: String,
}

impl Signature {
    pub fn valid(&self) -> bool {
        self.status == "Valid"
    }
}

/// Authenticode check with Windows' own WinVerifyTrust (no PowerShell), plus
/// the signer's name from the certificate. Offline: no revocation lookups.
pub fn signature(path: &Path) -> Option<Signature> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
    use windows_sys::Win32::Security::WinTrust::*;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let mut file: WINTRUST_FILE_INFO = std::mem::zeroed();
        file.cbStruct = std::mem::size_of::<WINTRUST_FILE_INFO>() as u32;
        file.pcwszFilePath = wide.as_ptr();
        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut file;
        data.dwStateAction = WTD_STATEACTION_VERIFY;
        data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let hr = WinVerifyTrust(std::ptr::null_mut(), &mut action, (&mut data as *mut WINTRUST_DATA).cast()) as u32;

        let mut signer = String::new();
        let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
        if !prov.is_null() {
            let sg = WTHelperGetProvSignerFromChain(prov, 0, 0, 0);
            if !sg.is_null() && (*sg).csCertChain > 0 && !(*sg).pasCertChain.is_null() {
                let cert = (*(*sg).pasCertChain).pCert;
                let mut buf = [0u16; 256];
                let n = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, std::ptr::null(), buf.as_mut_ptr(), buf.len() as u32);
                if n > 1 {
                    signer = String::from_utf16_lossy(&buf[..n as usize - 1]);
                }
            }
        }
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(std::ptr::null_mut(), &mut action, (&mut data as *mut WINTRUST_DATA).cast());

        let status = match hr {
            0 => "Valid".to_string(),
            0x800B0100 | 0x80092026 | 0x800B0003 | 0x800B0004 => "NotSigned".to_string(),
            0x80096010 => "HashMismatch".to_string(), // TRUST_E_BAD_DIGEST: the file was changed
            0x800B0109 => "UntrustedRoot".to_string(),
            0x800B0101 => "Expired".to_string(),
            0x800B010C => "Revoked".to_string(),
            other => format!("Error 0x{other:08X}"),
        };
        Some(Signature { status, signer })
    }
}

// ---------------------------------------------------------------- details

#[derive(Clone, Debug, Default)]
pub struct AppDetails {
    pub publisher: String,
    pub description: String,
    pub homepage: String,
    pub license: String,
    pub latest: String,
    pub release_date: String,
    pub release_notes: String,
    pub release_notes_url: String,
    pub installer_type: String,
    pub local_file: Option<String>,
    pub local_sig: Option<Signature>,
    pub previous: Option<(String, Option<String>)>,
}

/// "Key: value" pairs from `winget show`; indented lines continue
/// multi-line fields (Description, Release Notes).
fn parse_details(out: &str) -> Vec<(String, String)> {
    const MULTI: [&str; 4] = ["Description", "Release Notes", "Tags", "Documentation"];
    let mut fields: Vec<(String, String)> = vec![];
    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let indented = line.starts_with(' ');
        let in_multi = fields.last().is_some_and(|(k, _)| MULTI.contains(&k.as_str()));
        if !(indented && in_multi) {
            let t = line.trim();
            let kv = t.split_once(": ").or_else(|| t.strip_suffix(':').map(|k| (k, "")));
            if let Some((k, v)) = kv {
                if k.len() < 40 && k.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && !k.contains('.') {
                    fields.push((k.to_string(), v.trim().to_string()));
                    continue;
                }
            }
        }
        if let Some((_, v)) = fields.last_mut() {
            if !v.is_empty() {
                v.push('\n');
            }
            v.push_str(line.trim());
        }
    }
    fields
}

pub fn details(dir: &Path, app: &AppDef) -> AppDetails {
    let mut args = vec!["show", "--id", app.id.as_str(), "--exact"];
    if app.store {
        args.extend(["--source", "msstore"]);
    }
    args.extend(["--disable-interactivity", "--accept-source-agreements"]);
    let f = parse_details(&capture(winget(&args)));
    let get = |k: &str| f.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let local = if app.store { None } else { local_file(dir, &app.patterns) };
    let previous = previous_file(dir, app).map(|p| (file_name(&p), local_version(&p, app.version_regex.as_deref())));
    AppDetails {
        publisher: get("Publisher"),
        description: get("Description"),
        homepage: get("Homepage"),
        license: get("License"),
        latest: get("Version"),
        release_date: get("Release Date"),
        release_notes: get("Release Notes"),
        release_notes_url: get("Release Notes Url"),
        installer_type: get("Installer Type"),
        local_sig: local.as_deref().and_then(signature),
        local_file: local.as_deref().map(file_name),
        previous,
    }
}

/// Installed version and newer winget version, if this app has an update.
pub fn app_update(app: &AppDef) -> Option<(String, String)> {
    if app.store {
        return None;
    }
    let inst = installed_version(app).filter(|v| v != "installed")?;
    let latest = winget_latest(&app.id)?;
    (compare_versions(&inst, &latest) < 0).then_some((inst, latest))
}

// ---------------------------------------------------------------- OBS mic filter

/// Folder with Apply-Mic-Filter.ps1, the TDR plugins and the VB-Cable driver.
pub const MIC_TOOLKIT: &str = "OBS Mic Filter";

/// Looks for the toolkit: a chosen folder, the installers folder, then next
/// to (or above) the exe, so a portable copy and a dev build both find it.
pub fn find_mic_toolkit(dir: &Path, chosen: Option<&Path>) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = chosen.into_iter().map(Path::to_path_buf).collect();
    cands.push(dir.join(MIC_TOOLKIT));
    if let Ok(exe) = std::env::current_exe() {
        for a in exe.ancestors().skip(1).take(4) {
            cands.push(a.join(MIC_TOOLKIT));
        }
    }
    cands.into_iter().find(|p| p.join("Apply-Mic-Filter.ps1").is_file())
}

#[derive(Clone, Debug, Default)]
pub struct MicStatus {
    pub obs: bool,
    pub plugins: bool,
    pub cable: bool,
    pub applied: bool,
}

pub fn mic_status() -> MicStatus {
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let obs = Path::new(&pf).join(r"obs-studio\bin\64bit\obs64.exe").is_file() || arp_version(&["OBS Studio*".into()], None).is_some();
    let plugins = [r"Steinberg\VstPlugins", "VstPlugins", r"Common Files\VST2", r"Common Files\Steinberg\VST2"]
        .iter()
        .any(|d| Path::new(&pf).join(d).join("TDR Nova.dll").is_file());
    // VB-Cable registers a driver service; its uninstall entry has no display name.
    let cable = {
        use winreg::RegKey;
        use winreg::enums::HKEY_LOCAL_MACHINE;
        let lm = RegKey::predef(HKEY_LOCAL_MACHINE);
        lm.open_subkey(r"SYSTEM\CurrentControlSet\Services\VBAudioVACMME").is_ok()
            || lm.open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\VB:VBCABLE {87459874-1236-4469}").is_ok()
    };
    let applied = std::env::var("APPDATA")
        .ok()
        .map(|a| PathBuf::from(a).join(r"obs-studio\basic\scenes\Back Office.json"))
        .and_then(|p| fs::read_to_string(p).ok())
        .is_some_and(|t| t.contains("TDR Nova") && t.contains("expander_filter"));
    MicStatus { obs, plugins, cable, applied }
}

/// Runs the toolkit's own script (Apply-Mic-Filter.ps1 or Uninstall-All.ps1)
/// and streams its output to the Activity log.
pub fn run_mic_script(c: &Ctx, script: &Path, args: &[&str]) -> bool {
    let mut p = cmd("powershell.exe");
    p.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(script).args(args);
    if let Some(d) = script.parent() {
        p.current_dir(d);
    }
    let res = run_capture(p, |line| {
        let t = line.trim();
        if t.is_empty() || t.chars().all(|ch| ch == '=' || ch == '-') {
            return;
        }
        let lvl = if t.starts_with("[OK]") {
            Level::Ok
        } else if t.starts_with("[!]") {
            Level::Warn
        } else if t.starts_with("[X]") || t.starts_with("[FAIL]") || t.contains("ERROR") {
            Level::Err
        } else if t.starts_with("==>") || t.starts_with("[*]") {
            Level::Action
        } else {
            Level::Dim
        };
        c.log(lvl, format!("    {t}"));
    });
    match res {
        Ok(o) => o.code == 0,
        Err(e) => {
            c.log(Level::Err, format!("Could not start the script: {e}"));
            false
        }
    }
}

/// Copies a folder tree (used to put the mic toolkit in the offline pack).
pub fn copy_dir(src: &Path, dst: &Path) -> io::Result<u64> {
    fs::create_dir_all(dst)?;
    let mut n = 0;
    for e in fs::read_dir(src)?.flatten() {
        let (p, name) = (e.path(), e.file_name());
        if name == ".git" || name == "archive" {
            continue;
        }
        if p.is_dir() {
            n += copy_dir(&p, &dst.join(&name))?;
        } else {
            n += fs::copy(&p, dst.join(&name))?;
        }
    }
    Ok(n)
}

// ---------------------------------------------------------------- offline pack

/// Copies the app, the chosen apps' installers and a matching apps.json to
/// `dest` (e.g. a USB stick). Running Personal Installer.exe there installs offline.
pub fn export_pack(c: &Ctx, apps: &[AppDef], sel: &[usize], dest: &Path) {
    c.log(Level::Head, format!("Exporting an offline pack to {}", dest.display()));
    if let Err(e) = fs::create_dir_all(dest) {
        c.log(Level::Err, format!("Could not create the folder: {e}"));
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Err(e) = fs::copy(&exe, dest.join("Personal Installer.exe")) {
            c.log(Level::Warn, format!("Could not copy Personal Installer.exe: {e}"));
        }
    }
    let (mut list, mut bytes, mut skipped) = (vec![], 0u64, vec![]);
    for (k, &i) in sel.iter().enumerate() {
        if c.cancelled() {
            break;
        }
        let app = &apps[i];
        c.send(Event::Overall(k, sel.len(), format!("Copying {}", app.name)));
        let Some(src) = (!app.store).then(|| local_file(&c.dir, &app.patterns)).flatten() else {
            skipped.push(app.name.clone());
            continue;
        };
        c.phase(i, Phase::Copying);
        match copy_with_progress(c, i, &src, &dest.join(file_name(&src))) {
            Ok(n) => {
                bytes += n;
                list.push(app.clone());
                c.phase(i, Phase::Idle);
            }
            Err(e) => {
                c.log(Level::Err, format!("{}: copy failed: {e}", app.name));
                c.phase(i, Phase::Failed("Copy failed".into()));
            }
        }
    }
    c.send(Event::Overall(sel.len(), sel.len(), "Pack ready".into()));
    if let Err(e) = crate::config::save(dest, &list) {
        c.log(Level::Err, format!("Could not write apps.json: {e}"));
    }
    let _ = fs::write(
        dest.join("README.txt"),
        "Personal Installer offline pack\r\n\r\nRun Personal Installer.exe from this folder and press Install.\r\nNo internet is needed: the installers are in this folder.\r\n",
    );
    c.log(Level::Ok, format!("Pack ready: {} apps, {:.0} MB. Run Personal Installer.exe on the other PC.", list.len(), bytes as f64 / 1_048_576.0));
    if let Some(kit) = find_mic_toolkit(&c.dir, None) {
        match copy_dir(&kit, &dest.join(MIC_TOOLKIT)) {
            Ok(n) => c.log(Level::Ok, format!("Included the OBS Mic Filter toolkit ({:.0} MB).", n as f64 / 1_048_576.0)),
            Err(e) => c.log(Level::Warn, format!("Could not copy the OBS Mic Filter toolkit: {e}")),
        }
    }
    if !skipped.is_empty() {
        c.log(Level::Warn, format!("Not included (no installer in the folder, or a Store app): {}", skipped.join(", ")));
    }
}

fn copy_with_progress(c: &Ctx, i: usize, src: &Path, dst: &Path) -> io::Result<u64> {
    let total = fs::metadata(src)?.len().max(1);
    let (mut r, mut w) = (File::open(src)?, File::create(dst)?);
    let (mut done, mut buf) = (0u64, vec![0u8; 1024 * 1024]);
    loop {
        if c.cancelled() {
            drop(w);
            let _ = fs::remove_file(dst);
            return Err(io::Error::other("Stopped"));
        }
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n])?;
        done += n as u64;
        c.send(Event::Progress(i, Some(done as f32 / total as f32)));
    }
    Ok(done)
}

// ---------------------------------------------------------------- icons

/// Where the app's icon lives: the installed program (Add/Remove Programs
/// DisplayIcon) or else the cached installer .exe.
pub fn icon_source(dir: &Path, app: &AppDef) -> Option<(PathBuf, i32)> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const U: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const U32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    for pat in &icon_patterns(app) {
        for (root, path) in [(HKEY_LOCAL_MACHINE, U), (HKEY_LOCAL_MACHINE, U32), (HKEY_CURRENT_USER, U)] {
            let Ok(key) = RegKey::predef(root).open_subkey(path) else { continue };
            for name in key.enum_keys().flatten() {
                let Ok(sub) = key.open_subkey(&name) else { continue };
                let Ok(display) = sub.get_value::<String, _>("DisplayName") else { continue };
                if !wildcard(pat, &display) || app.installed_exclude.as_deref().is_some_and(|e| wildcard(e, &display)) {
                    continue;
                }
                if let Ok(icon) = sub.get_value::<String, _>("DisplayIcon") {
                    let icon = icon.trim().trim_matches('"').to_string();
                    let (file, idx) = match icon.rsplit_once(',') {
                        Some((f, n)) if n.trim().parse::<i32>().is_ok() => (f.trim_matches('"').to_string(), n.trim().parse().unwrap_or(0)),
                        _ => (icon, 0),
                    };
                    let p = PathBuf::from(std::env::var("SystemRoot").map_or(file.clone(), |r| file.replace("%SystemRoot%", &r)));
                    if p.is_file() && !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("msi")) {
                        return Some((p, idx));
                    }
                }
            }
        }
    }
    local_file(dir, &app.patterns).filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))).map(|f| (f, 0))
}

fn icon_patterns(app: &AppDef) -> Vec<String> {
    let mut pats = app.installed_name.clone();
    pats.push(format!("{}*", app.name));
    pats
}

/// The app's icon as 32x32 RGBA. Tries, in order: the installed program's
/// icon, a Store/MSIX package logo, the Start menu shortcut, the installer.
pub fn app_icon(dir: &Path, app: &AppDef) -> Option<Vec<u8>> {
    if let Some((p, n)) = icon_source(dir, app).filter(|(p, _)| !p.starts_with(dir)) {
        if let Some(px) = extract_icon(&p, n) {
            return Some(px);
        }
    }
    appx_icon(app)
        .or_else(|| shortcut_icon(app))
        .or_else(|| icon_source(dir, app).and_then(|(p, n)| extract_icon(&p, n)))
}

/// Any image (PNG/ICO bytes) scaled to 32x32 RGBA.
fn image_rgba32(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    Some(img.resize_exact(32, 32, image::imageops::FilterType::Lanczos3).to_rgba8().into_raw())
}

/// MSIX/Store apps: the logo from the installed package's manifest.
fn appx_icon(app: &AppDef) -> Option<Vec<u8>> {
    let want = app.appx_name.clone().or_else(|| app.store.then(|| app.name.clone()))?.to_ascii_lowercase();
    let root = appx_packages(&want)
        .into_iter()
        .filter_map(|(v, r)| Some((v, r?)))
        .max_by(|a, b| compare_versions(&a.0, &b.0).cmp(&0))?
        .1;
    let manifest = fs::read_to_string(root.join("AppxManifest.xml")).ok()?;
    let rel = Regex::new(r#"Square44x44Logo="([^"]+)""#)
        .ok()?
        .captures(&manifest)
        .or_else(|| Regex::new(r"<Logo>([^<]+)</Logo>").ok()?.captures(&manifest))?[1]
        .to_string();
    let logo = root.join(&rel);
    let (folder, stem) = (logo.parent()?, logo.file_stem()?.to_string_lossy().to_ascii_lowercase());
    // The manifest names "Logo.png"; the real files carry size suffixes.
    let score = |n: &str| -> i32 {
        let mut s = 0;
        for (tag, pts) in [("targetsize-48", 50), ("targetsize-32", 45), ("targetsize-64", 40), ("scale-200", 20), ("scale-100", 10)] {
            if n.contains(tag) {
                s += pts;
            }
        }
        if n.contains("altform-unplated") {
            s += 5;
        }
        if n.contains("lightunplated") || n.contains("contrast") {
            s -= 40;
        }
        s
    };
    let best = fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = file_name(p).to_ascii_lowercase();
            n.starts_with(&format!("{stem}.")) && n.ends_with(".png")
        })
        .max_by_key(|p| score(&file_name(p).to_ascii_lowercase()))?;
    image_rgba32(&fs::read(best).ok()?)
}

/// Apps whose uninstall entry has no icon: use their Start menu shortcut.
fn shortcut_icon(app: &AppDef) -> Option<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Controls::{ILD_NORMAL, ImageList_GetIcon};
    use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_LARGEICON, SHGFI_SYSICONINDEX, SHGetFileInfoW};
    let mut roots = vec![];
    for var in ["ProgramData", "AppData"] {
        if let Ok(v) = std::env::var(var) {
            roots.push(PathBuf::from(v).join(r"Microsoft\Windows\Start Menu\Programs"));
        }
    }
    let pats = icon_patterns(app);
    let mut found: Vec<PathBuf> = vec![];
    let mut stack: Vec<(PathBuf, u8)> = roots.into_iter().map(|r| (r, 0)).collect();
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 2 {
                stack.push((p, depth + 1));
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let lower = stem.to_ascii_lowercase();
                if !lower.contains("uninstall") && pats.iter().any(|pat| wildcard(pat, &stem)) {
                    found.push(p);
                }
            }
        }
    }
    // "File Converter" beats "File Converter Settings".
    found.sort_by_key(|p| file_name(p).len());
    let lnk = found.first()?;
    let wide: Vec<u16> = lnk.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let mut info: SHFILEINFOW = std::mem::zeroed();
        // Via the system image list: the icon without the shortcut arrow.
        let list = SHGetFileInfoW(wide.as_ptr(), 0, &mut info, std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_SYSICONINDEX | SHGFI_LARGEICON);
        if list == 0 {
            return None;
        }
        let icon = ImageList_GetIcon(list as _, info.iIcon, ILD_NORMAL);
        if icon.is_null() {
            return None;
        }
        hicon_rgba(icon)
    }
}

/// Converts an icon handle to 32x32 RGBA and frees it.
unsafe fn hicon_rgba(icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON) -> Option<Vec<u8>> {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx};
    unsafe {
        // Draw into a 32-bit DIB so any icon size or format comes out as 32x32.
        let (w, h) = (32i32, 32i32);
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            DeleteDC(dc);
            DestroyIcon(icon);
            return None;
        }
        let old = SelectObject(dc, bmp);
        DrawIconEx(dc, 0, 0, icon, w, h, 0, std::ptr::null_mut(), DI_NORMAL);
        let mut px = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        DestroyIcon(icon);
        let has_alpha = px.chunks(4).any(|p| p[3] != 0);
        for p in px.chunks_mut(4) {
            p.swap(0, 2); // BGRA -> RGBA
            if !has_alpha && p[..3] != [0, 0, 0] {
                p[3] = 255;
            }
        }
        Some(px)
    }
}

/// Pulls a 32x32 icon out of an exe/dll/ico as RGBA pixels.
pub fn extract_icon(path: &Path, index: i32) -> Option<Vec<u8>> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{HICON, PrivateExtractIconsW};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut buf = [0u16; 260];
    let n = wide.len().min(259);
    buf[..n].copy_from_slice(&wide[..n]);
    unsafe {
        let mut icon: HICON = std::ptr::null_mut();
        let mut id = 0u32;
        let got = PrivateExtractIconsW(buf.as_ptr(), index, 32, 32, &mut icon, &mut id, 1, 0);
        if got == 0 || got == u32::MAX || icon.is_null() {
            return None;
        }
        hicon_rgba(icon)
    }
}

/// Icons are cached next to the exe (Personal Installer data\icons) so they show
/// instantly on start; the refresh re-reads them and saves any that changed.
fn icon_cache_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(crate::DATA_DIR).join("icons"))
}

fn icon_cache_file(app: &AppDef) -> Option<PathBuf> {
    let dir = icon_cache_dir()?;
    let key: String = app.id.chars().chain(app.name.chars()).map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    Some(dir.join(format!("{key}.rgba")))
}

pub fn cached_icon(app: &AppDef) -> Option<Vec<u8>> {
    fs::read(icon_cache_file(app)?).ok().filter(|b| b.len() == 32 * 32 * 4)
}

/// Saves the icon; true if it differs from the cached one.
pub fn store_icon(app: &AppDef, px: &[u8]) -> bool {
    let Some(f) = icon_cache_file(app) else { return true };
    if fs::read(&f).ok().as_deref() == Some(px) {
        return false;
    }
    let _ = fs::create_dir_all(f.parent().unwrap());
    let _ = fs::write(&f, px);
    true
}

/// Browse page icons: the app website's icon, fetched once and cached.
/// Only the public domain name (e.g. "videolan.org") is sent.
pub fn web_icon(domain: &str) -> Option<Vec<u8>> {
    let key = format!("web_{}", domain.replace(['.', '/'], "_"));
    let cache = icon_cache_dir().map(|d| d.join(format!("{key}.rgba")));
    if let Some(px) = cache.as_ref().and_then(|f| fs::read(f).ok()).filter(|b| b.len() == 32 * 32 * 4) {
        return Some(px);
    }
    let fetch = |url: String| -> Option<image::DynamicImage> {
        let mut resp = ureq::get(&url).call().ok()?;
        let bytes = resp.body_mut().with_config().limit(2_000_000).read_to_vec().ok()?;
        image::load_from_memory(&bytes).ok()
    };
    // Prefer a sharp (32 px or larger) icon; a tiny one is still better than none.
    let a = fetch(format!("https://icons.duckduckgo.com/ip3/{domain}.ico"));
    let img = match a {
        Some(i) if i.width() >= 32 => i,
        a => {
            let b = fetch(format!("https://www.google.com/s2/favicons?domain={domain}&sz=64"));
            [a, b].into_iter().flatten().max_by_key(|i| i.width())?
        }
    };
    let filter = if img.width() < 32 { image::imageops::FilterType::Nearest } else { image::imageops::FilterType::Lanczos3 };
    let px = img.resize_exact(32, 32, filter).to_rgba8().into_raw();
    if let Some(f) = cache {
        let _ = fs::create_dir_all(f.parent().unwrap());
        let _ = fs::write(f, &px);
    }
    Some(px)
}

// ---------------------------------------------------------------- search

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub name: String,
    pub id: String,
    pub version: String,
    pub store: bool,
}

/// Parses winget's fixed-width table using the header's column positions.
fn parse_search(out: &str) -> Vec<SearchHit> {
    let lines: Vec<&str> = out.lines().collect();
    let Some(h) = lines.iter().position(|l| l.contains("Name") && l.contains(" Id ") && l.contains("Version")) else {
        return vec![];
    };
    let header: Vec<char> = lines[h].chars().collect();
    let find = |word: &str| -> Option<usize> {
        let w: Vec<char> = word.chars().collect();
        (0..header.len().saturating_sub(w.len() - 1)).find(|&i| header[i..i + w.len()] == w[..])
    };
    let (Some(id_at), Some(ver_at)) = (find(" Id ").map(|i| i + 1), find("Version")) else { return vec![] };
    let match_at = find("Match");
    let src_at = find("Source");
    let ver_end = match_at.or(src_at);
    let cut = |c: &[char], a: usize, b: Option<usize>| -> String {
        let end = b.unwrap_or(c.len()).min(c.len());
        if a >= end { String::new() } else { c[a..end].iter().collect::<String>().trim().to_string() }
    };
    lines[h + 1..]
        .iter()
        .filter(|l| !l.trim_start().starts_with('-') && !l.trim().is_empty())
        .filter_map(|l| {
            let c: Vec<char> = l.chars().collect();
            let id = cut(&c, id_at, Some(ver_at));
            if id.is_empty() || id.contains(' ') {
                return None;
            }
            let source = src_at.map(|s| cut(&c, s, None)).unwrap_or_default();
            Some(SearchHit {
                name: cut(&c, 0, Some(id_at)).trim_end_matches('…').trim().to_string(),
                id,
                version: cut(&c, ver_at, ver_end),
                store: source.eq_ignore_ascii_case("msstore"),
            })
        })
        .collect()
}

/// Searches winget and the Microsoft Store. Runs on a background thread.
pub fn search(query: &str) -> Vec<SearchHit> {
    let out = capture(winget(&["search", query, "--disable-interactivity", "--accept-source-agreements"]));
    let mut hits = parse_search(&out);
    hits.truncate(60);
    hits
}

/// Installs through winget itself (Store apps and apps added from search,
/// whose silent switches we don't know: winget's manifest does).
fn install_via_winget(c: &Ctx, i: usize, app: &AppDef) -> Outcome {
    let from = if app.store { "the Microsoft Store" } else { "winget" };
    c.log(Level::Action, format!("Installing {} from {from}...", app.name));
    c.phase(i, Phase::Installing);
    let mut args = vec!["install", "--id", app.id.as_str(), "--exact"];
    if app.store {
        args.extend(["--source", "msstore"]);
    } else {
        args.extend(["--architecture", c.arch.as_str()]);
    }
    args.extend(["--silent", "--disable-interactivity", "--accept-source-agreements", "--accept-package-agreements"]);
    let mut out = run_capture(winget(&args), |line| progress_or_log(c, i, line));
    // Some packages publish no installer for this architecture: retry with winget's default.
    if !app.store && out.as_ref().is_ok_and(|o| o.code != 0 && o.text.contains("No applicable installer")) {
        let plain = ["install", "--id", app.id.as_str(), "--exact", "--silent", "--disable-interactivity", "--accept-source-agreements", "--accept-package-agreements"];
        out = run_capture(winget(&plain), |line| progress_or_log(c, i, line));
    }
    c.send(Event::Progress(i, None));
    let code = out.map(|o| o.code).unwrap_or(-1);
    match installed_version(app) {
        Some(v) => {
            c.log(Level::Ok, format!("Installed {} ({v}).", app.name));
            c.send(Event::Installed(i, Some(v)));
            c.phase(i, Phase::Installed);
            Outcome::Installed
        }
        None => {
            c.log(Level::Err, format!("{}: install failed (winget exit code {code}).", app.name));
            c.phase(i, Phase::Failed(format!("Exit code {code}")));
            Outcome::Failed
        }
    }
}

fn progress_or_log(c: &Ctx, i: usize, line: &str) {
    if let Some(p) = parse_progress(line) {
        c.send(Event::Progress(i, Some(p)));
    } else if !is_noise(line) {
        c.log(Level::Dim, format!("    {}", line.trim()));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn search_parse() {
        let out = "Name                     Id                   Version   Match            Source\n\
                   -----------------------------------------------------------------------------\n\
                   Mozilla Firefox (en-US)  Mozilla.Firefox      161.0.1   Moniker: firefox winget\n\
                   WhatsApp                 9NKSQGP7F2NH         Unknown                    msstore\n";
        let hits = super::parse_search(out);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].name, "Mozilla Firefox (en-US)");
        assert_eq!(hits[0].id, "Mozilla.Firefox");
        assert_eq!(hits[0].version, "161.0.1");
        assert!(!hits[0].store);
        assert!(hits[1].store);
    }

    use super::*;

    #[test]
    fn wildcards() {
        assert!(wildcard("Everything-*.*", "Everything-1.4.1.1032.x64.msi"));
        assert!(wildcard("everything *", "Everything 1.4.1.1032 (x64)"));
        assert!(!wildcard("Everything *", "EverythingPowerToys"));
        assert!(wildcard("*PowerToys*", "Everything PowerToys 0.91"));
        assert!(wildcard("idman*.exe", "IDMan643build10.EXE"));
    }

    #[test]
    fn versions() {
        assert_eq!(compare_versions("2.2.0", "2.2"), 0);
        assert_eq!(compare_versions("154.0.8037.57", "154.0.8037.58"), -1);
        assert_eq!(compare_versions("5.2.3", "5.2.2"), 1);
        assert_eq!(normalize("5_2_3"), "5.2.3");
        assert_eq!(version_from_name("qbittorrent_5.2.3_x64_setup.exe", Some(r"qbittorrent_([\d._]+)")).as_deref(), Some("5.2.3"));
        assert_eq!(version_from_name("Google Chrome_154.0.1_Machine_X64.msi", None).as_deref(), Some("154.0.1"));
    }

    #[test]
    fn progress() {
        assert_eq!(parse_progress("  ██████▒▒▒▒  10.0 MB / 40.0 MB"), Some(0.25));
        assert_eq!(parse_progress("  ████  50%"), Some(0.5));
        assert_eq!(parse_progress("Downloading https://example.com/a.exe"), None);
    }

    #[test]
    fn list_parse() {
        let out = "Name    Id               Version   Available Source\n---\nGoogle Chrome Google.Chrome 154.0.8037.57 154.0.8037.58 winget";
        assert_eq!(parse_list_version(out, "Google.Chrome").as_deref(), Some("154.0.8037.57"));
        assert_eq!(parse_list_version("No installed package found", "Google.Chrome"), None);
    }

    #[test]
    fn details_parse() {
        let out = "Found PowerToys [Microsoft.PowerToys]
Version: 0.102.3101
Publisher: Microsoft Corporation
Description:
  Line one: still description.
  Line two
Homepage: https://x.y
Release Notes:
  - Fixed: a crash
  - New tool
Release Notes Url: https://notes
Installer:
  Installer Type: burn
  Installer Url: https://dl
";
        let f = parse_details(out);
        let get = |k: &str| f.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()).unwrap();
        assert_eq!(get("Version"), "0.102.3101");
        assert_eq!(get("Description"), "Line one: still description.
Line two");
        assert_eq!(get("Release Notes"), "- Fixed: a crash
- New tool");
        assert_eq!(get("Release Notes Url"), "https://notes");
        assert_eq!(get("Installer Type"), "burn");
    }

    /// Real network test: cargo test --release -- --ignored resume
    #[test]
    #[ignore]
    fn resume_download() {
        let dir = std::env::temp_dir().join("vibetool-resume-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let c = Ctx { dir: dir.clone(), arch: "x64".into(), tx, log_file: Arc::new(Mutex::new(None)), egui: egui::Context::default(), cancel: Arc::new(AtomicBool::new(false)) };
        let info = show_installer("7zip.7zip", Some("x64")).expect("winget show");
        let dest = dir.join("a.msi");
        http_download(&c, 0, &info.url, info.sha256.as_deref(), &dest).expect("first download");
        let full = fs::metadata(&dest).unwrap().len();
        // Pretend the connection dropped halfway: keep half as the .part file.
        let bytes = fs::read(&dest).unwrap();
        fs::write(dir.join("a.msi.part"), &bytes[..bytes.len() / 2]).unwrap();
        fs::remove_file(&dest).unwrap();
        http_download(&c, 0, &info.url, info.sha256.as_deref(), &dest).expect("resumed download");
        assert_eq!(fs::metadata(&dest).unwrap().len(), full);
        let sig = signature(&dest).expect("signature");
        println!("size {full}, signature {} by {}", sig.status, sig.signer);
        let _ = fs::remove_dir_all(&dir);
    }

    /// cargo test --release -- --ignored icons --nocapture
    #[test]
    #[ignore]
    fn icons_preview() {
        let out = std::env::temp_dir().join("vibetool-icons");
        let _ = fs::create_dir_all(&out);
        for app in crate::config::defaults() {
            let px = app_icon(Path::new(r"D:\My Software Collection"), &app);
            println!("{:28} {}", app.name, if px.is_some() { "icon" } else { "NONE" });
            if let Some(px) = px {
                image::RgbaImage::from_raw(32, 32, px).unwrap().save(out.join(format!("{}.png", app.name))).unwrap();
            }
        }
        for d in ["chrome.com", "videolan.org", "7-zip.org", "obsidian.md"] {
            let px = web_icon(d);
            println!("web {d:20} {}", if px.is_some() { "icon" } else { "NONE" });
            if let Some(px) = px {
                image::RgbaImage::from_raw(32, 32, px).unwrap().save(out.join(format!("web_{d}.png"))).unwrap();
            }
        }
    }

    /// cargo test --release -- --ignored native --nocapture
    #[test]
    #[ignore]
    fn native_checks() {
        use std::time::Instant;
        let t = Instant::now();
        let sig = signature(Path::new(r"C:\Program Files\PowerToys\PowerToys.exe")).unwrap();
        println!("signed exe: {} by '{}' in {:?}", sig.status, sig.signer, t.elapsed());
        // Tamper with a copy of a signed file: must be HashMismatch.
        let tmp = std::env::temp_dir().join("vibetool-tamper.exe");
        let mut b = fs::read(r"C:\Program Files\PowerToys\PowerToys.exe").unwrap();
        let mid = b.len() / 2;
        b[mid] ^= 0xFF;
        fs::write(&tmp, &b).unwrap();
        let sig = signature(&tmp).unwrap();
        println!("tampered:   {} by '{}'", sig.status, sig.signer);
        let _ = fs::remove_file(&tmp);
        if let Some(f) = local_file(Path::new(r"D:\My Software Collection"), &["7-Zip_*".to_string(), "*7z*".to_string()]) {
            println!("7-zip msi:  {}", signature(&f).unwrap().status);
        }
        let t = Instant::now();
        println!("NanaZip appx version: {:?} in {:?}", appx_version("NanaZip"), t.elapsed());
        if let Some(f) = local_file(Path::new(r"D:\My Software Collection"), &["NanaZip_*".to_string()]) {
            let t = Instant::now();
            println!("add older NanaZip ({}): {:?} in {:?}", file_name(&f), add_package(&f), t.elapsed());
        }
    }

    #[test]
    #[ignore]
    fn mic_status_here() {
        println!("{:?}", mic_status());
        println!("{:?}", find_mic_toolkit(Path::new(r"D:\My Software Collection"), None));
    }
}
