// Embeds assets/icon.ico as the exe icon. windres can't handle paths with
// spaces, so the files are copied to a temp folder without spaces first.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let work = env::temp_dir().join("vibetool-res");
    let _ = fs::create_dir_all(&work);
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    if fs::copy(manifest.join("assets/icon.ico"), work.join("icon.ico")).is_err() {
        return;
    }
    fs::write(work.join("app.rc"), "1 ICON \"icon.ico\"\n").unwrap();
    let ok = Command::new("windres")
        .current_dir(&work)
        .args(["app.rc", "-O", "coff", "-o", "app_res.o"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        println!("cargo:rustc-link-arg-bins={}", work.join("app_res.o").display());
    } else {
        println!("cargo:warning=windres not found or failed: the exe has no icon");
    }
}
