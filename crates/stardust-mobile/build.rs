fn main() {
    if std::env::var_os("CARGO_FEATURE_MOBILE_SHELL").is_none() {
        return;
    }

    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(&["mobile_bridge"]));
    if let Err(error) = tauri_build::try_build(attributes) {
        panic!("failed to run tauri-build: {error}");
    }
}
