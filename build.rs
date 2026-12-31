fn main() {
    println!("cargo:rerun-if-changed=streamfry.manifest");
    // Embed the application manifest on MSVC targets for Per-Monitor DPI v2
    // and modern Windows Common Controls v6 visual styles.
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        let manifest = std::fs::canonicalize("streamfry.manifest")
            .expect("streamfry.manifest must exist");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
