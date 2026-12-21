fn main() {
    // Rebuild the native resources when the app icon is regenerated.
    println!("cargo:rerun-if-changed=icons");
    // Refresh the ACL even when the cached build predates the permissions directory.
    println!("cargo:rerun-if-changed=permissions");

    // Only local debug builds may seed from this machine's workspace.
    if std::env::var("PROFILE").as_deref() == Ok("debug") {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let p = std::path::PathBuf::from(manifest_dir);
        if let Some(ws_root) = p.parent().and_then(|d| d.parent()) {
            let seed_dir = ws_root.join("data");
            println!("cargo:rustc-env=LUMEN_SEED_DATA_DIR={}", seed_dir.display());
        }
    }
    tauri_build::build();
}
