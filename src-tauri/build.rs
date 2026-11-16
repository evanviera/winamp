fn main() {
    let manifest = tauri_build::AppManifest::new().commands(&[
        "snapshot",
        "skin_art",
        "skin_catalog",
        "player_action",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("could not build the Tauri application");
}
