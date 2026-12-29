//! Jobs run on a background thread and report through `Event`s, so the window
//! stays responsive while winget and installers run.

use crate::config::AppDef;
use crate::engine::{self, Ctx, Event, Level, Outcome, Phase};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

#[derive(Clone, Debug)]
pub enum Job {
    /// Read installed / local / latest versions. Downloads and installs nothing.
    /// None = all apps.
    Refresh(Option<Vec<usize>>),
    /// Phase 1: download newer installers into the folder.
    Update(Vec<usize>),
    /// Phase 2: install the selected apps that are missing (or all, with force).
    Install(Vec<usize>, bool),
    /// Phase 1 then Phase 2.
    UpdateInstall(Vec<usize>, bool),
    /// Install the previous installer kept in "Previous\".
    Rollback(usize),
    /// Copy the app, installers and apps.json to a folder (offline pack).
    Export(std::path::PathBuf, Vec<usize>),
    /// Run the OBS mic filter script: (script, is it the uninstaller).
    MicFilter(std::path::PathBuf, bool),
}

impl Job {
    pub fn title(&self) -> &'static str {
        match self {
            Job::Refresh(_) => "Checking status",
            Job::Update(_) => "Updating installers",
            Job::Install(..) => "Installing",
            Job::UpdateInstall(..) => "Updating and installing",
            Job::Rollback(_) => "Rolling back",
            Job::Export(..) => "Exporting offline pack",
            Job::MicFilter(_, false) => "Installing mic filter",
            Job::MicFilter(_, true) => "Removing mic filter",
        }
    }
}

pub fn spawn(job: Job, apps: Vec<AppDef>, c: Ctx) {
    // Taken before the thread starts, so an app update can't slip in between.
    let job_guard = crate::updater::job();
    thread::spawn(move || {
        let _job = job_guard;
        // A panic must never leave the window stuck in "busy".
        let c2 = c.clone();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(job, &apps, &c2)));
        if res.is_err() {
            c.log(Level::Err, "Internal error: the job stopped unexpectedly.");
        }
        c.send(Event::Finished);
    });
}

/// Loads the detail panel's info on its own thread.
/// Checks the OBS mic filter setup on its own thread.
pub fn mic_status(c: Ctx) {
    thread::spawn(move || c.send(Event::MicStatus(engine::mic_status())));
}

pub fn details(i: usize, app: AppDef, c: Ctx) {
    thread::spawn(move || {
        let d = engine::details(&c.dir, &app);
        c.send(Event::Details(i, Box::new(d)));
    });
}

/// Fetches Browse page icons (cached after the first time), 6 at a time.
pub fn web_icons(list: Vec<(String, String)>, c: Ctx) {
    thread::spawn(move || {
        let next = AtomicUsize::new(0);
        thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| loop {
                    let k = next.fetch_add(1, Ordering::SeqCst);
                    let Some((id, domain)) = list.get(k) else { break };
                    if let Some(px) = engine::web_icon(domain) {
                        c.send(Event::WebIcon(id.clone(), px));
                    }
                });
            }
        });
    });
}

/// Searches winget on its own thread; runs even while a job is busy.
pub fn search(query: String, c: Ctx) {
    thread::spawn(move || {
        let hits = engine::search(&query);
        c.send(Event::Search(query, hits));
    });
}

fn run(job: Job, apps: &[AppDef], c: &Ctx) {
    match job {
        Job::Refresh(sel) => refresh(apps, sel, c),
        Job::Update(sel) => update(apps, &sel, c),
        Job::Install(sel, force) => install(apps, &sel, force, c),
        Job::Rollback(i) => {
            engine::rollback(c, i, &apps[i]);
        }
        Job::Export(dest, sel) => engine::export_pack(c, apps, &sel, &dest),
        Job::MicFilter(script, remove) => {
            c.log(Level::Head, if remove { "Removing the OBS mic filter" } else { "Installing the OBS mic filter" });
            c.send(Event::Overall(0, 1, if remove { "Removing mic filter".into() } else { "Setting up OBS".into() }));
            let ok = engine::run_mic_script(c, &script, if remove { &["-KeepObs"] } else { &[] });
            let msg = match (ok, remove) {
                (true, false) => "Mic filter installed. OBS is open with the Back Office profile.",
                (true, true) => "Mic filter removed.",
                (false, _) => "The mic filter script stopped with an error. See the lines above.",
            };
            c.log(if ok { Level::Ok } else { Level::Err }, msg);
            c.send(Event::Overall(1, 1, "Done".into()));
            c.send(Event::MicStatus(engine::mic_status()));
        }
        Job::UpdateInstall(sel, force) => {
            update(apps, &sel, c);
            if !c.cancelled() {
                install(apps, &sel, force, c);
            }
        }
    }
    if c.cancelled() {
        c.log(Level::Warn, "Stopped.");
    }
}

fn refresh(apps: &[AppDef], sel: Option<Vec<usize>>, c: &Ctx) {
    let all = sel.is_none();
    let idx: Vec<usize> = sel.unwrap_or_else(|| (0..apps.len()).collect());
    let wv = engine::winget_version();
    if wv.is_none() {
        c.log(Level::Err, "winget was not found. Install \"App Installer\" from the Microsoft Store first.");
    }
    c.send(Event::Winget(wv.clone()));
    if wv.is_none() {
        return;
    }

    let n = idx.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let installed_count = AtomicUsize::new(0);
    let updates = AtomicUsize::new(0);
    c.send(Event::Overall(0, n, "Checking apps".into()));
    // Four lookups at a time: much faster than one by one, gentle on winget.
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::SeqCst);
                if k >= n || c.cancelled() {
                    break;
                }
                let i = idx[k];
                let app = &apps[i];
                c.phase(i, Phase::Checking);
                let inst = engine::installed_version(app);
                if inst.is_some() {
                    installed_count.fetch_add(1, Ordering::SeqCst);
                }
                c.send(Event::Installed(i, inst.clone()));
                if !app.store {
                    let local = engine::local_file(&c.dir, &app.patterns);
                    let lv = local.as_deref().and_then(|f| engine::local_version(f, app.version_regex.as_deref()));
                    c.send(Event::Local(i, local.as_deref().and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()), lv.clone()));
                    let latest = engine::winget_latest(&app.id);
                    if let Some(l) = &latest {
                        let stale_installer = lv.as_deref().is_none_or(|v| engine::compare_versions(v, l) < 0);
                        let stale_app = inst.as_deref().is_some_and(|v| v != "installed" && engine::compare_versions(v, l) < 0);
                        if stale_installer || stale_app {
                            updates.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    c.send(Event::Latest(i, latest));
                }
                c.phase(i, Phase::Idle);
                // Icons come from the cache at start; only send ones that changed.
                if let Some(px) = engine::app_icon(&c.dir, app) {
                    if engine::store_icon(app, &px) {
                        c.send(Event::Icon(i, px));
                    }
                }
                let d = done.fetch_add(1, Ordering::SeqCst) + 1;
                c.send(Event::Overall(d, n, format!("Checked {}", app.name)));
            });
        }
    });
    let inst = installed_count.load(Ordering::SeqCst);
    if !all {
        return;
    }
    c.log(
        Level::Info,
        format!(
            "Status: {} apps · {inst} installed · {} not installed · {} with a newer version.",
            n,
            n - inst,
            updates.load(Ordering::SeqCst)
        ),
    );
}

fn update(apps: &[AppDef], sel: &[usize], c: &Ctx) {
    let targets: Vec<usize> = sel.iter().copied().filter(|&i| !apps[i].store).collect();
    c.log(Level::Head, format!("Phase 1: checking for newer installers ({} apps)", targets.len()));
    for &i in &targets {
        c.phase(i, Phase::Queued);
    }
    engine::cleanup(c);
    // Three downloads at once: much faster for long lists, still gentle.
    let n = targets.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    c.send(Event::Overall(0, n, "Downloading".into()));
    thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::SeqCst);
                if k >= n || c.cancelled() {
                    break;
                }
                let i = targets[k];
                engine::update_one(c, i, &apps[i]);
                let d = done.fetch_add(1, Ordering::SeqCst) + 1;
                c.send(Event::Overall(d, n, format!("Checked {}", apps[i].name)));
            });
        }
    });
    c.send(Event::Overall(targets.len(), targets.len(), "Installers checked".into()));
}

fn install(apps: &[AppDef], sel: &[usize], force: bool, c: &Ctx) {
    c.log(Level::Head, format!("Phase 2: installing ({} apps{})", sel.len(), if force { ", force reinstall" } else { "" }));
    for &i in sel {
        c.phase(i, Phase::Queued);
    }
    let (mut ok, mut skipped, mut failed) = (0, 0, Vec::new());
    for (k, &i) in sel.iter().enumerate() {
        if c.cancelled() {
            break;
        }
        c.send(Event::Overall(k, sel.len(), format!("Installing {}", apps[i].name)));
        match engine::install_one(c, i, &apps[i], force) {
            Outcome::Installed => ok += 1,
            Outcome::Skipped => skipped += 1,
            Outcome::Failed => failed.push(apps[i].name.clone()),
        }
    }
    c.send(Event::Overall(sel.len(), sel.len(), "Done".into()));
    let lvl = if failed.is_empty() { Level::Ok } else { Level::Warn };
    c.log(lvl, format!("Result: {ok} installed, {skipped} already installed, {} failed.", failed.len()));
    for f in &failed {
        c.log(Level::Err, format!("  Failed: {f}"));
    }
    if ok > 0 {
        c.log(Level::Info, "Some apps need a manual step after installing. Click \"Tips\" to see them.");
    }
}
