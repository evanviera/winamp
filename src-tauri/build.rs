const COMMANDS: &[&str] = &[
    "ytm_state",
    "ytm_vis",
    "ytm_result",
    "ytm_command",
    "vis_settings",
    "add_bookmark",
    "toggle_library",
    "set_hit_regions",
    "set_pointer_captured",
    "minimize_player",
    "quit_app",
    "user_skins",
    "read_user_skin",
    "open_skins_folder",
    "set_always_on_top",
    "set_overlay_zoom",
    "debug_log",
    "audio_params",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
