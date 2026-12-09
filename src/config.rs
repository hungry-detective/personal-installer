//! The app list. Lives as `apps.json` inside the installers folder so it can be
//! edited without rebuilding. Order matters: apps install top to bottom
//! (EverythingPowerToys must come after Everything and PowerToys).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CONFIG_FILE: &str = "apps.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppDef {
    /// Display name.
    pub name: String,
    /// winget package Id (for Store apps, the Store product Id).
    pub id: String,
    /// Microsoft Store app: no installer file is kept, winget installs it directly.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub store: bool,
    /// File name patterns (`*` and `?` wildcards) of the cached installer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<String>,
    /// Add/Remove Programs DisplayName patterns, fallback when winget doesn't see the app.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub installed_name: Vec<String>,
    /// DisplayName pattern to ignore (e.g. "*PowerToys*" for Everything).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_exclude: Option<String>,
    /// MSIX package name, checked with Get-AppxPackage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appx_name: Option<String>,
    /// Regex with one capture group that pulls the version out of the file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_regex: Option<String>,
    /// Silent install style: MSI, NSIS, INNO, BURN, IDM, AHK, MSIX.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub silent: String,
}

fn app(
    name: &str,
    id: &str,
    patterns: &[&str],
    installed: &[&str],
    exclude: Option<&str>,
    regex: Option<&str>,
    silent: &str,
) -> AppDef {
    AppDef {
        name: name.into(),
        id: id.into(),
        store: false,
        patterns: patterns.iter().map(|s| s.to_string()).collect(),
        installed_name: installed.iter().map(|s| s.to_string()).collect(),
        installed_exclude: exclude.map(Into::into),
        appx_name: None,
        version_regex: regex.map(Into::into),
        silent: silent.into(),
    }
}

pub fn defaults() -> Vec<AppDef> {
    let mut nanazip = app(
        "NanaZip",
        "M2Team.NanaZip",
        &["NanaZip_*.msix", "NanaZip_*.msixbundle", "NanaZip_*.appx"],
        &["NanaZip*"],
        None,
        Some(r"NanaZip_([\d.]+)"),
        "MSIX",
    );
    nanazip.appx_name = Some("NanaZip".into());

    vec![
        app("AutoHotkey", "AutoHotkey.AutoHotkey", &["AutoHotkey_*setup.exe", "AutoHotkey_*.exe"], &["AutoHotkey*"], None, Some(r"AutoHotkey_([\d.]+)"), "AHK"),
        app("Everything", "voidtools.Everything", &["Everything-*.*", "Everything_*.*"], &["Everything *"], Some("*PowerToys*"), Some(r"Everything-([\d.]+)"), "MSI"),
        app("FileConverter", "AdrienAllard.FileConverter", &["FileConverter-*.msi", "File Converter_*.msi"], &["File Converter*"], None, Some(r"FileConverter-([\d.]+)"), "MSI"),
        app("OpenCode Desktop", "Anomaly.OpenCode.Desktop", &["opencode-desktop-*.exe", "OpenCode_*.exe"], &["OpenCode*"], None, None, "NSIS"),
        app("PowerToys", "Microsoft.PowerToys", &["PowerToys*Setup-*.exe", "PowerToys_*.exe"], &["PowerToys*"], Some("*Everything*"), Some(r"-([\d.]+)-x64\.exe$"), "BURN"),
        app("EverythingPowerToys", "lin-ycv.EverythingPowerToys", &["EverythingPT-*.exe", "EverythingPowerToys_*.exe"], &["EverythingPowerToys*", "Everything PowerToys*", "EverythingPT*"], None, Some(r"EverythingPT-([\d.]+)"), "NSIS"),
        app("qBittorrent", "qBittorrent.qBittorrent", &["qbittorrent_*_setup.exe", "qBittorrent_*.exe"], &["qBittorrent*"], None, Some(r"qbittorrent_([\d._]+)"), "NSIS"),
        app("VLC media player", "VideoLAN.VLC", &["vlc-*-win64.*", "VLC*_*.msi"], &["VLC media player*"], None, Some(r"vlc-([\d.]+)"), "MSI"),
        app("Google Chrome", "Google.Chrome", &["googlechrome*.msi", "Google Chrome_*.msi"], &["Google Chrome*"], None, None, "MSI"),
        app("Telegram Desktop", "Telegram.TelegramDesktop", &["td-setup-*.exe", "Telegram Desktop_*.exe"], &["Telegram Desktop*"], None, Some(r"td-setup-win-x64-([\d.]+)"), "INNO"),
        app("Internet Download Manager", "Tonec.InternetDownloadManager", &["idman*.exe", "Internet Download Manager_*.exe"], &["Internet Download Manager*"], None, None, "IDM"),
        app("Avro Keyboard", "OmicronLab.Avro", &["setup_avrokeyboard_*.exe", "Avro Keyboard_*.exe"], &["Avro Keyboard*"], None, Some(r"setup_avrokeyboard_([\d.]+)"), "INNO"),
        nanazip,
        AppDef {
            name: "WhatsApp".into(),
            id: "9NKSQGP7F2NH".into(),
            store: true,
            patterns: vec![],
            installed_name: vec![],
            installed_exclude: None,
            appx_name: None,
            version_regex: None,
            silent: String::new(),
        },
    ]
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(CONFIG_FILE)
}

/// winget IDs that changed upstream: (old, new).
const RENAMED: &[(&str, &str)] = &[("SST.OpenCodeDesktop", "Anomaly.OpenCode.Desktop")];

/// Loads `apps.json` from the folder. With no file yet (zero config), the list
/// starts with the built-in apps whose installers are already in the folder,
/// or empty, and the user picks apps on the Browse page.
pub fn load(dir: &Path) -> (Vec<AppDef>, Option<Result<String, String>>) {
    let p = path(dir);
    match std::fs::read_to_string(&p) {
        Ok(text) => match serde_json::from_str::<Vec<AppDef>>(&text) {
            Ok(mut list) => {
                let mut fixed = vec![];
                for a in &mut list {
                    if let Some((_, new)) = RENAMED.iter().find(|(old, _)| a.id.eq_ignore_ascii_case(old)) {
                        fixed.push(format!("{} ({} → {new})", a.name, a.id));
                        a.id = new.to_string();
                    }
                }
                if fixed.is_empty() {
                    (list, None)
                } else {
                    let _ = save(dir, &list);
                    (list, Some(Ok(format!("Updated winget IDs that changed: {}", fixed.join(", ")))))
                }
            }
            Err(e) => (
                defaults(),
                Some(Err(format!("{} has an error ({e}). Using the built-in list until it is fixed.", p.display()))),
            ),
        },
        Err(_) => {
            let list: Vec<AppDef> = defaults()
                .into_iter()
                .filter(|a| !a.store && crate::engine::local_file(dir, &a.patterns).is_some())
                .collect();
            let _ = save(dir, &list);
            let msg = if list.is_empty() {
                "New folder: pick apps on the Browse page to get started.".to_string()
            } else {
                format!("Found installers for {} apps in this folder and added them.", list.len())
            };
            (list, Some(Ok(msg)))
        }
    }
}

pub fn save(dir: &Path, apps: &[AppDef]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(apps).map_err(|e| e.to_string())?;
    std::fs::write(path(dir), json).map_err(|e| e.to_string())
}

/// An app added from the search panel. winget renames downloads to
/// "Name_Version_Scope_Arch_Type_Locale.ext", so "Name_*" finds the cached
/// installer, and "WINGET" means winget itself does the silent install.
pub fn from_search(name: &str, id: &str, store: bool) -> AppDef {
    let clean: String = name.chars().filter(|c| !matches!(c, '*' | '?' | '\\' | '/' | ':' | '"' | '<' | '>' | '|')).collect();
    let base = clean.split(" (").next().unwrap_or(&clean).trim().to_string();
    AppDef {
        name: base.clone(),
        id: id.to_string(),
        store,
        patterns: if store {
            vec![]
        } else if clean == base {
            vec![format!("{base}_*")]
        } else {
            vec![format!("{clean}_*"), format!("{base}_*")]
        },
        installed_name: if store { vec![] } else { vec![format!("{base}*")] },
        installed_exclude: None,
        appx_name: None,
        version_regex: None,
        silent: if store { String::new() } else { "WINGET".into() },
    }
}

/// The Browse page catalog: (name, winget Id, category, description, website
/// for the icon; empty = letter tile).
pub const CATALOG: &[(&str, &str, &str, &str, &str)] = &[
    ("Google Chrome", "Google.Chrome", "Browsers", "Fast browser from Google", "chrome.com"),
    ("Mozilla Firefox", "Mozilla.Firefox", "Browsers", "Private, open-source browser", "firefox.com"),
    ("Brave", "Brave.Brave", "Browsers", "Browser that blocks ads", "brave.com"),
    ("Opera", "Opera.Opera", "Browsers", "Browser with a built-in VPN", "opera.com"),
    ("Telegram Desktop", "Telegram.TelegramDesktop", "Chat", "Fast, cloud-based messaging", "telegram.org"),
    ("Discord", "Discord.Discord", "Chat", "Voice, video and text chat", "discord.com"),
    ("Zoom", "Zoom.Zoom", "Chat", "Video meetings", "zoom.us"),
    ("Signal", "OpenWhisperSystems.Signal", "Chat", "Private messaging", "signal.org"),
    ("VLC media player", "VideoLAN.VLC", "Media", "Plays almost any video or audio", "videolan.org"),
    ("Spotify", "Spotify.Spotify", "Media", "Music and podcasts", "spotify.com"),
    ("OBS Studio", "OBSProject.OBSStudio", "Media", "Screen recording and streaming", "obsproject.com"),
    ("Audacity", "Audacity.Audacity", "Media", "Audio editing", "audacityteam.org"),
    ("HandBrake", "HandBrake.HandBrake", "Media", "Convert video files", "handbrake.fr"),
    ("GIMP", "GIMP.GIMP.3", "Media", "Photo editing", "gimp.org"),
    ("7-Zip", "7zip.7zip", "Utilities", "Open and create zip, 7z, rar files", "7-zip.org"),
    ("NanaZip", "M2Team.NanaZip", "Utilities", "Modern 7-Zip for Windows 11", ""),
    ("Everything", "voidtools.Everything", "Utilities", "Find any file instantly", "voidtools.com"),
    ("PowerToys", "Microsoft.PowerToys", "Utilities", "Power-user tools from Microsoft", ""),
    ("ShareX", "ShareX.ShareX", "Utilities", "Screenshots and screen capture", "getsharex.com"),
    ("AutoHotkey", "AutoHotkey.AutoHotkey", "Utilities", "Automate keys and clicks", "autohotkey.com"),
    ("qBittorrent", "qBittorrent.qBittorrent", "Utilities", "Open-source torrent client", "qbittorrent.org"),
    ("File Converter", "AdrienAllard.FileConverter", "Utilities", "Convert files from the right-click menu", "file-converter.io"),
    ("Internet Download Manager", "Tonec.InternetDownloadManager", "Utilities", "Faster downloads", "internetdownloadmanager.com"),
    ("Notepad++", "Notepad++.Notepad++", "Office", "Lightweight text editor", "notepad-plus-plus.org"),
    ("LibreOffice", "TheDocumentFoundation.LibreOffice", "Office", "Free office suite", "libreoffice.org"),
    ("Adobe Acrobat Reader", "Adobe.Acrobat.Reader.64-bit", "Office", "Read and sign PDFs", "adobe.com"),
    ("Obsidian", "Obsidian.Obsidian", "Office", "Notes in plain files", "obsidian.md"),
    ("Visual Studio Code", "Microsoft.VisualStudioCode", "Developer", "Code editor", "code.visualstudio.com"),
    ("Git", "Git.Git", "Developer", "Version control", "git-scm.com"),
    ("Python 3.13", "Python.Python.3.13", "Developer", "Python programming language", "python.org"),
    ("Node.js LTS", "OpenJS.NodeJS.LTS", "Developer", "JavaScript runtime", "nodejs.org"),
    ("OpenCode Desktop", "Anomaly.OpenCode.Desktop", "Developer", "AI coding agent", "opencode.ai"),
    ("Windows Terminal", "Microsoft.WindowsTerminal", "Developer", "Modern terminal", ""),
    ("Steam", "Valve.Steam", "Games", "PC games store", "steampowered.com"),
    ("Epic Games Launcher", "EpicGames.EpicGamesLauncher", "Games", "Games and free weekly titles", "epicgames.com"),
    ("Avro Keyboard", "OmicronLab.Avro", "Utilities", "Type in Bangla", "omicronlab.com"),
];

pub const CATEGORIES: &[&str] = &["All", "Browsers", "Chat", "Media", "Utilities", "Office", "Developer", "Games"];

pub const TIPS: &str = "\
1. PowerToys Run + Everything: open PowerToys Settings → PowerToys Run and enable the Everything plugin (Everything must be running).
2. IDM + Chrome: open Chrome → Extensions and enable \"IDM Integration Module\".
3. Avro Keyboard: right-click the taskbar language icon → switch to Avro, and set it as default if you want.
4. Telegram / qBittorrent / OpenCode: sign in on first launch.
5. NanaZip: its Windows 11 context menu is registered by the package itself. If it is missing after install, restart File Explorer (Task Manager → Windows Explorer → Restart). First launch must be online so Windows can get its license.";
