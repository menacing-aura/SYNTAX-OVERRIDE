fn main() {
    // Declaring the app's commands makes Tauri generate an `allow-<command>`
    // permission for each one; a window can call a command only when its
    // capability grants that permission (see capabilities/default.json).
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "terminal_spawn",
            "terminal_write",
            "terminal_resize",
            "terminal_kill",
        ]),
    ))
    .expect("failed to run tauri-build");
}
