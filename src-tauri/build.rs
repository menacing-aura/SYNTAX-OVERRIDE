fn main() {
    // Declaring the app's commands makes Tauri generate an `allow-<command>`
    // permission for each one; a webview can call a command only when its
    // capability grants that permission (see capabilities/default.json).
    // Every command registered in main.rs must be listed here and allowed there.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "ide_open_folder",
            "ide_list_files",
            "ide_read_file",
            "ide_save_file",
            "run_start",
            "run_snapshot",
            "run_stop",
            "run_clear",
            "preview_sync",
            "preview_refresh",
            "preview_open_browser",
            "prepare_fix",
            "suggest_fix",
            "radar_scan",
            "radar_prepare",
            "radar_generate",
            "radar_cancel",
            "radar_tests",
            "radar_finish",
            "timeshift_entries",
            "timeshift_inspect",
            "timeshift_file",
            "timeshift_prepare",
            "timeshift_apply",
            "timeshift_branch",
            "terminal_spawn",
            "terminal_write",
            "terminal_resize",
            "terminal_kill",
        ]),
    ))
    .expect("failed to run tauri-build");
}
