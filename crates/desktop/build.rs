fn main() {
    // Rebuild the native resources when the app icon is regenerated.
    println!("cargo:rerun-if-changed=icons");

    // Record workspace data directory at build time so the installed desktop app can
    // seamlessly seed its first-launch AppData store from existing imported hosts & history.
    if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
        let p = std::path::PathBuf::from(manifest_dir);
        if let Some(ws_root) = p.parent().and_then(|d| d.parent()) {
            let seed_dir = ws_root.join("data");
            println!("cargo:rustc-env=LUMEN_SEED_DATA_DIR={}", seed_dir.display());
        }
    }
    tauri_build::build();
}
