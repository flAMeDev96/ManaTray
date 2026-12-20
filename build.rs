// Build-Skript: Cargo führt es vor dem Kompilieren aus.
// tauri-build liest tauri.conf.json, bettet das Icon in die .exe ein
// und erzeugt die Rechte-Schemata für die Fenster (capabilities/).
fn main() {
    tauri_build::build()
}
