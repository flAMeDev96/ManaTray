# Baut den Installer (NSIS) für eine Veröffentlichung.
#
# Rust schreibt Dateipfade der verwendeten Bibliotheken in das Programm (für
# Fehlermeldungen). Auf einem Entwicklerrechner enthalten sie den Windows-
# Benutzernamen (C:\Users\<name>\.cargo\...). `--remap-path-prefix` ersetzt sie
# beim Bauen durch neutrale Namen. Die Pfade werden hier zur Laufzeit ermittelt,
# damit kein Benutzername in dieser Datei steht.
#
# Aufruf aus dem Projektordner:  .\tools\build-release.ps1
# Ergebnis: target\release\bundle\nsis\ManaTray_<version>_x64-setup.exe

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $HOME '.rustup' }

$flags = @(
    "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$rustupHome=rustup",
    "--remap-path-prefix=$root=manatray"
)
# CARGO_ENCODED_RUSTFLAGS trennt mit dem Steuerzeichen 0x1F, damit auch Pfade
# mit Leerzeichen funktionieren. Ein vorher gesetzter Wert bleibt erhalten.
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS = (@($previousFlags) + $flags | Where-Object { $_ }) -join [char]0x1f

Push-Location $root
try {
    cargo tauri build
    if ($LASTEXITCODE -ne 0) { throw "cargo tauri build fehlgeschlagen ($LASTEXITCODE)" }

    # Kontrolle: Benutzername oder Benutzerordner dürfen nirgends im Programm
    # stehen, weder als ASCII/UTF-8 noch als UTF-16. Sonst Abbruch.
    $exe = Join-Path $root 'target\release\manatray.exe'
    $bytes = [IO.File]::ReadAllBytes($exe)
    $texts = @([Text.Encoding]::ASCII.GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes))
    $patterns = @([regex]::Escape([Environment]::UserName), [regex]::Escape($HOME))
    $hits = 0
    foreach ($text in $texts) { foreach ($p in $patterns) { $hits += [regex]::Matches($text, $p, 'IgnoreCase').Count } }
    if ($hits -gt 0) { throw "Benutzername/Benutzerordner kommt noch $hits-mal im Programm vor – nicht veröffentlichen." }
    Write-Host 'Kontrolle: kein Benutzername im Programm.'
} finally {
    if ($null -eq $previousFlags) { Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue }
    else { $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags }
    Pop-Location
}
