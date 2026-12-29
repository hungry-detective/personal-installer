//! Your own portable apps, published as GitHub releases: install, update and
//! open them from one place (a small launcher).
//!
//! The newest version comes from `github.com/<repo>/releases/latest`, which
//! redirects to the newest tag. That's a normal page, not the REST API, so
//! there is no 60-calls-an-hour limit. The API is only a fallback when an
//! asset's file name changed.

use crate::engine;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;

pub struct PortableDef {
    pub name: &'static str,
    pub desc: &'static str,
    /// GitHub "owner/name".
    pub repo: &'static str,
    /// Zip file name in the release; {tag} = "v1.2.3", {ver} = "1.2.3".
    pub asset: &'static str,
    /// Checksum file in the release, if it publishes one.
    pub sha: Option<&'static str>,
    /// Regex for the zip, used with the API when `asset` isn't found.
    pub pattern: &'static str,
    pub exe: &'static str,
    /// Folder inside the portable apps folder.
    pub folder: &'static str,
}

pub const APPS: &[PortableDef] = &[
    PortableDef {
        name: "DownloadCraft",
        desc: "Fast download manager with browser integration",
        repo: "hungry-detective/downloadcraft",
        asset: "DownloadCraft-{ver}-windows-x64-portable.zip",
        sha: None,
        pattern: r"(?i)windows-x64-portable\.zip$",
        exe: "download_craft.exe",
        folder: "DownloadCraft",
    },
    PortableDef {
        name: "Shobdo Calok",
        desc: "Text expander: abbreviations, dates, snippets",
        repo: "hungry-detective/TextExpand-ShobdoCalok",
        asset: "ShobdoCalok-{tag}-portable.zip",
        sha: Some("ShobdoCalok-{tag}-portable.sha256"),
        pattern: r"(?i)portable\.zip$",
        exe: "ShobdoCalok.exe",
        folder: "ShobdoCalok",
    },
    PortableDef {
        name: "Totthodhara",
        desc: "Clipboard manager with history and snippets",
        repo: "hungry-detective/Totthodhara",
        asset: "Totthodhara-windows-portable.zip",
        sha: Some("Totthodhara-windows-portable.zip.sha256"),
        pattern: r"(?i)windows-portable\.zip$",
        exe: "Totthodhara.exe",
        folder: "Totthodhara",
    },
];

/// Written next to the exe after we install it (for apps whose exe has no
/// version number).
const MARKER: &str = ".personal-installer-version";

#[derive(Clone, Debug)]
pub struct Latest {
    pub tag: String,
    pub ver: String,
}

#[derive(Clone, Default)]
pub struct PState {
    /// None = not looked yet; Some(None) = not installed; Some(Some(v)), v
    /// may be "" when the version can't be read.
    pub installed: Option<Option<String>>,
    pub latest: Option<Latest>,
    pub checking: bool,
    /// What's happening now and its progress.
    pub work: Option<(String, Option<f32>)>,
    pub error: Option<String>,
    /// 32x32 RGBA from the exe; `icon_rev` changes when it does.
    pub icon: Option<Vec<u8>>,
    pub icon_rev: u32,
}

impl PState {
    pub fn has_update(&self) -> bool {
        match (&self.installed, &self.latest) {
            (Some(Some(v)), Some(l)) => v.is_empty() || engine::compare_versions(&l.ver, v) > 0,
            _ => false,
        }
    }
}

static STATE: LazyLock<Mutex<Vec<PState>>> = LazyLock::new(|| Mutex::new(vec![PState::default(); APPS.len()]));
static UI: OnceLock<egui::Context> = OnceLock::new();

pub fn state() -> Vec<PState> {
    STATE.lock().unwrap().clone()
}

fn edit(i: usize, f: impl FnOnce(&mut PState)) {
    if let Some(s) = STATE.lock().unwrap().get_mut(i) {
        f(s);
    }
    if let Some(c) = UI.get() {
        c.request_repaint();
    }
}

pub fn set_ui(ctx: &egui::Context) {
    let _ = UI.set(ctx.clone());
}

/// `D:\Portable Tools` when it exists, else "Portable Apps" next to this exe.
pub fn default_dir() -> PathBuf {
    let d = PathBuf::from(r"D:\Portable Tools");
    if d.is_dir() {
        return d;
    }
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.join("Portable Apps")))
        .unwrap_or_else(|| PathBuf::from("Portable Apps"))
}

pub fn exe_path(dir: &Path, i: usize) -> PathBuf {
    dir.join(APPS[i].folder).join(APPS[i].exe)
}

// ---------------------------------------------------------------- checking

/// Reads what's installed (instant) and the newest versions (network), all
/// apps at once.
pub fn refresh(dir: PathBuf) {
    for i in 0..APPS.len() {
        let dir = dir.clone();
        std::thread::spawn(move || {
            let (installed, icon) = local(&dir, i);
            let found = installed.clone();
            edit(i, |s| {
                s.installed = Some(found);
                if icon.is_some() {
                    s.icon = icon;
                    s.icon_rev += 1;
                }
                s.checking = true;
            });
            let latest = latest(&APPS[i]);
            // Exe without a version number: see if it's the latest release's.
            let known = match (&installed, &latest) {
                (Some(v), Ok(l)) if v.is_empty() && same_as_release(&dir, i, l) => Some(l.ver.clone()),
                _ => None,
            };
            edit(i, |s| {
                s.checking = false;
                if let Some(v) = known {
                    s.installed = Some(Some(v));
                }
                match latest {
                    Ok(l) => s.latest = Some(l),
                    Err(e) => s.error = Some(format!("Couldn't check for updates: {e}")),
                }
            });
        });
    }
}

/// True when the installed exe is byte-for-byte the one in the release zip.
/// Then the version is written next to it, so this download happens once.
fn same_as_release(dir: &Path, i: usize, l: &Latest) -> bool {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let def = &APPS[i];
    let exe = exe_path(dir, i);
    let Ok(mine) = engine::sha256_file(&exe) else { return false };
    let Ok((url, sha)) = asset_urls(def, l) else { return false };
    let work = std::env::temp_dir().join("personal-installer-portable").join(format!("{}-check", def.folder));
    let _ = fs::create_dir_all(&work);
    let zip_path = work.join("app.zip");
    let ok = (|| {
        crate::updater::fetch(&url, &zip_path, &|_| {}).ok()?;
        if let Some(want) = sha {
            if engine::sha256_file(&zip_path).ok()? != want {
                return None;
            }
        }
        let mut a = zip::ZipArchive::new(fs::File::open(&zip_path).ok()?).ok()?;
        let k = (0..a.len()).find(|&k| {
            a.by_index(k).is_ok_and(|f| f.name().is_ok_and(|n| n.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case(def.exe))))
        })?;
        let mut f = a.by_index(k).ok()?;
        let (mut h, mut buf) = (Sha256::new(), vec![0u8; 256 * 1024]);
        loop {
            let n = f.read(&mut buf).ok()?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        let theirs: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Some(theirs == mine)
    })()
    .unwrap_or(false);
    let _ = fs::remove_dir_all(&work);
    if ok {
        write_marker(&exe, &l.ver);
    }
    ok
}

/// "version sha256" next to the exe. The hash makes a marker from an older
/// exe (the app updated itself since) count as unknown.
fn write_marker(exe: &Path, ver: &str) {
    if let Ok(h) = engine::sha256_file(exe) {
        let _ = fs::write(exe.with_file_name(MARKER), format!("{ver} {h}"));
    }
}

fn read_marker(exe: &Path) -> Option<String> {
    let t = fs::read_to_string(exe.with_file_name(MARKER)).ok()?;
    let mut it = t.split_whitespace();
    let ver = it.next()?.to_string();
    match it.next() {
        Some(h) if engine::sha256_file(exe).ok()? == h => Some(ver),
        _ => None,
    }
}

fn local(dir: &Path, i: usize) -> (Option<String>, Option<Vec<u8>>) {
    let exe = exe_path(dir, i);
    if !exe.is_file() {
        return (None, None);
    }
    let ver = file_version(&exe)
        .or_else(|| read_marker(&exe))
        .unwrap_or_default();
    (Some(ver), engine::extract_icon(&exe, 0))
}

/// The exe's file version ("0.11.29"), from its version resource.
pub fn file_version(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, buf.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let root: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
        let mut info: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if VerQueryValueW(buf.as_ptr().cast(), root.as_ptr(), &mut info, &mut len) == 0 || info.is_null() {
            return None;
        }
        let f = &*(info as *const VS_FIXEDFILEINFO);
        let (a, b, c, d) = (f.dwFileVersionMS >> 16, f.dwFileVersionMS & 0xffff, f.dwFileVersionLS >> 16, f.dwFileVersionLS & 0xffff);
        if a == 0 && b == 0 && c == 0 && d == 0 {
            return None;
        }
        Some(if d == 0 { format!("{a}.{b}.{c}") } else { format!("{a}.{b}.{c}.{d}") })
    }
}

fn agent(redirects: u32, timeout: Option<u64>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(redirects)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(timeout.map(Duration::from_secs))
        .user_agent(concat!("PersonalInstaller/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn get_text(url: &str) -> Result<String, String> {
    agent(10, Some(20)).get(url).call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())
}

/// Newest release tag, from the redirect of /releases/latest (not the API).
pub fn latest(def: &PortableDef) -> Result<Latest, String> {
    let url = format!("https://github.com/{}/releases/latest", def.repo);
    let resp = agent(0, Some(20)).get(&url).call().map_err(|e| e.to_string())?;
    let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let tag = loc.rsplit_once("/tag/").map(|(_, t)| t.to_string()).filter(|t| !t.is_empty()).ok_or("no release found")?;
    let ver = tag.trim_start_matches(['v', 'V']).to_string();
    Ok(Latest { tag, ver })
}

fn fill(t: &str, l: &Latest) -> String {
    t.replace("{tag}", &l.tag).replace("{ver}", &l.ver)
}

/// (zip URL, sha256) for a release. Uses the known file names; asks the API
/// only if those aren't there.
fn asset_urls(def: &PortableDef, l: &Latest) -> Result<(String, Option<String>), String> {
    let base = format!("https://github.com/{}/releases/download/{}/", def.repo, l.tag);
    let zip = format!("{base}{}", fill(def.asset, l));
    let head_ok = agent(10, Some(20)).head(&zip).call().is_ok();
    let (zip, sha_url) = if head_ok {
        (zip, def.sha.map(|s| format!("{base}{}", fill(s, l))))
    } else {
        let v: serde_json::Value = serde_json::from_str(&get_text(&format!("https://api.github.com/repos/{}/releases/tags/{}", def.repo, l.tag))?)
            .map_err(|e| e.to_string())?;
        let re = regex::Regex::new(def.pattern).map_err(|e| e.to_string())?;
        let assets = v["assets"].as_array().cloned().unwrap_or_default();
        let find = |pred: &dyn Fn(&str) -> bool| {
            assets.iter().find(|a| a["name"].as_str().is_some_and(pred)).and_then(|a| a["browser_download_url"].as_str()).map(str::to_string)
        };
        let zip = find(&|n| re.is_match(n)).ok_or("this release has no portable zip")?;
        let zip_name = zip.rsplit('/').next().unwrap_or_default().to_string();
        let sha = find(&|n| n.ends_with(".sha256") && n.starts_with(zip_name.trim_end_matches(".zip")));
        (zip, sha)
    };
    let sha = match sha_url {
        Some(u) => Some(
            get_text(&u)?
                .split_whitespace()
                .next()
                .filter(|h| h.len() == 64)
                .ok_or("bad checksum file")?
                .to_ascii_lowercase(),
        ),
        None => None,
    };
    Ok((zip, sha))
}

// ---------------------------------------------------------------- installing

/// Downloads the newest release and puts it in `<dir>\<folder>`, replacing
/// the old version's files (its settings and data folders stay). A running
/// copy is closed first and started again afterwards.
pub fn install(i: usize, dir: PathBuf) {
    if STATE.lock().unwrap()[i].work.is_some() {
        return;
    }
    edit(i, |s| {
        s.work = Some(("Starting".into(), None));
        s.error = None;
    });
    let guard = crate::updater::job();
    std::thread::spawn(move || {
        let _job = guard;
        let res = install_now(i, &dir);
        let (installed, icon) = local(&dir, i);
        edit(i, |s| {
            s.work = None;
            s.installed = Some(installed);
            if icon.is_some() {
                s.icon = icon;
                s.icon_rev += 1;
            }
            if let Err(e) = res {
                s.error = Some(e);
            }
        });
    });
}

fn install_now(i: usize, dir: &Path) -> Result<(), String> {
    let def = &APPS[i];
    let status = |t: &str, p: Option<f32>| {
        let t = t.to_string();
        edit(i, move |s| s.work = Some((t, p)))
    };
    status("Checking", None);
    let l = match STATE.lock().unwrap()[i].latest.clone() {
        Some(l) => l,
        None => latest(def)?,
    };
    let (url, sha) = asset_urls(def, &l)?;

    let work = std::env::temp_dir().join("personal-installer-portable").join(def.folder);
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let zip = work.join("app.zip");
    let mut err = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        status("Downloading", Some(0.0));
        match crate::updater::fetch(&url, &zip, &|p| status("Downloading", p)) {
            Ok(()) => {
                err.clear();
                break;
            }
            Err(e) => err = e,
        }
    }
    if !err.is_empty() {
        return Err(format!("Download failed: {err}"));
    }
    if let Some(want) = sha {
        let got = engine::sha256_file(&zip).map_err(|e| e.to_string())?;
        if got != want {
            return Err("The download's checksum didn't match, so it was not installed.".into());
        }
    }

    status("Installing", None);
    let new = work.join("new");
    let f = fs::File::open(&zip).map_err(|e| e.to_string())?;
    zip::ZipArchive::new(f).and_then(|mut a| a.extract(&new)).map_err(|e| format!("Couldn't unpack: {e}"))?;
    // Zips with one top folder: use what's inside it.
    let mut root = new.clone();
    let entries: Vec<_> = fs::read_dir(&root).map_err(|e| e.to_string())?.flatten().collect();
    if entries.len() == 1 && entries[0].path().is_dir() {
        root = entries[0].path();
    }
    if !root.join(def.exe).is_file() {
        return Err(format!("{} is missing from the download", def.exe));
    }

    let was_running = close_app(def.exe);
    let target = dir.join(def.folder);
    copy_over(&root, &target).map_err(|e| format!("Couldn't replace the files: {e}"))?;
    write_marker(&target.join(def.exe), &l.ver);
    let _ = fs::remove_dir_all(&work);
    if was_running {
        launch(dir, i);
    }
    Ok(())
}

/// Copies every file from `src` into `dst`, overwriting, creating folders.
fn copy_over(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for e in fs::read_dir(src)?.flatten() {
        let to = dst.join(e.file_name());
        if e.path().is_dir() {
            copy_over(&e.path(), &to)?;
        } else {
            // A file that is still closing: retry for a moment.
            let mut last = None;
            for _ in 0..10 {
                match fs::copy(e.path(), &to) {
                    Ok(_) => {
                        last = None;
                        break;
                    }
                    Err(err) => {
                        last = Some(err);
                        std::thread::sleep(Duration::from_millis(400));
                    }
                }
            }
            if let Some(err) = last {
                return Err(err);
            }
        }
    }
    Ok(())
}

const NO_WINDOW: u32 = 0x0800_0000;

/// Closes a running app by its exe name. True if it was running.
fn close_app(exe: &str) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("IMAGENAME eq {exe}"), "/NH", "/FO", "CSV"])
        .creation_flags(NO_WINDOW)
        .output();
    let running = out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains(&exe.to_ascii_lowercase()));
    if running {
        let _ = Command::new("taskkill").args(["/F", "/IM", exe]).creation_flags(NO_WINDOW).status();
        std::thread::sleep(Duration::from_millis(800));
    }
    running
}

/// Starts the app as the normal user (through Explorer), not as admin.
pub fn launch(dir: &Path, i: usize) {
    let exe = exe_path(dir, i);
    let _ = Command::new("explorer.exe").arg(&exe).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn portable_latest() {
        for d in APPS {
            let l = latest(d).expect("latest");
            let (zip, sha) = asset_urls(d, &l).expect("assets");
            println!("{} {} {zip} {sha:?}", d.name, l.ver);
        }
        for i in 0..APPS.len() {
            let v = local(&default_dir(), i).0;
            let l = latest(&APPS[i]).unwrap();
            let same = v.as_deref() == Some("") && same_as_release(&default_dir(), i, &l);
            println!("{} local={v:?} same_as_release={same}", APPS[i].name);
        }
    }
}
