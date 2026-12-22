fn main() {
    println!("cargo:rerun-if-changed=assets/whodingit.ico");
    println!("cargo:rerun-if-changed=assets/whodingit.manifest");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        winresource::WindowsResource::new()
            .set_icon_with_id("assets/whodingit.ico", "1")
            .set_manifest_file("assets/whodingit.manifest")
            .set("FileDescription", "whodingit")
            .set("ProductName", "whodingit")
            .set("LegalCopyright", "MIT License")
            .compile()
            .expect("embed icon and manifest");
    }
}
