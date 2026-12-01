fn main() {
    // `shim_log` is the only app command. Declaring it here generates the
    // `allow-shim-log` permission, which is granted at runtime to
    // discord.com only when the DiscordNative shim is enabled (src/shim.rs).
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["shim_log"])),
    )
    .expect("failed to run tauri-build");
}
