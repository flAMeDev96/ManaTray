// Build script: Cargo runs it before compiling.
// tauri-build reads tauri.conf.json, embeds the icon in the .exe,
// and generates the permission schemas for the windows (capabilities/).
fn main() {
    tauri_build::build()
}
