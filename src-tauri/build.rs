fn main() {
    // Declaring the app commands here generates their `allow-*` permissions.
    // None is granted by default: `shim_log` is granted to discord.com only
    // when the DiscordNative shim is on (src/shim.rs), the `mods_*` commands
    // only when client mods are on (src/mods.rs), and `titlebar` only when the
    // custom title bar is on (src/titlebar.rs).
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "shim_log",
            "mods_fetch",
            "mods_storage_set",
            "mods_storage_delete",
            "mods_relaunch",
            "titlebar",
        ]),
    ))
    .expect("failed to run tauri-build");
}
