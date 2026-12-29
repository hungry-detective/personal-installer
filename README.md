# Personal Installer

A small, portable Windows app that keeps your favourite apps' installers downloaded, installed and up to date, plus a one-click studio voice setup for OBS.

## Download

Get **PersonalInstaller-x.y.z.zip** from the [latest release](https://github.com/hungry-detective/personal-installer/releases/latest), unzip it anywhere (a USB stick works too) and run `PersonalInstaller.exe`. Nothing is installed; settings stay in the `Personal Installer data` folder next to the exe.

## What it does

- **My apps**: pick apps, then check, download and install them silently. Downloads run in parallel, resume after a dropped connection and are checked against winget's SHA256 and the publisher's signature.
- **Browse apps**: a store-style catalog with search and categories.
- **Portable apps**: install, update and open DownloadCraft, Shobdo Calok and Totthodhara straight from their GitHub releases (closes and reopens a running app, keeps its settings).
- **Roll back** to the previous installer, and see release notes per app.
- **Tray mode**: checks for updates in the background and notifies you.
- **Offline pack**: copy the app, your installers and the mic filter to a USB stick for PCs without internet.
- **Mic filter**: installs OBS Studio, the TDR plugins and VB-Cable, and sets up an 8-stage voice chain (Noise Suppression, Expander, Noise Gate, TDR Nova, TDR Kotelnikov, TDR VOS SlickEQ, Gain, Limiter). See [OBS Mic Filter](OBS%20Mic%20Filter/README.md).

## Updates

The app checks for a new version at start and every 12 hours, and updates itself: it downloads the new zip (continuing after a dropped connection), verifies its SHA256, replaces its own files and restarts. It waits for running installs to finish first. If a file can't be replaced, the old version is put back.

Your settings, and the OBS backups in `OBS Mic Filter\archive`, are kept. To update by hand instead, turn off **Update Personal Installer automatically** in Settings and click **Update** in the title bar when it appears.

Update info is read from `latest.json` attached to the newest release, a normal file download that GitHub doesn't rate-limit. If that fails it tries the copy of `latest.json` in this repo (raw and jsDelivr), and only then the GitHub API. The zip itself is always a direct download, never an API call.

## Building

Rust (GNU toolchain) on Windows:

```powershell
cargo build --release
```

Publishing a new version (needs `gh` logged in):

```powershell
.\Release.ps1 -Version 1.0.1 -Notes "What changed"
```

## Third-party software

The `OBS Mic Filter` folder includes the VB-Audio Virtual Cable driver pack and the TDR (Tokyo Dawn Records) VST plugins. They belong to their authors and keep their own licenses; see their readme and license files. VB-Cable licensing: https://vb-audio.com/Services/licensing.htm
