# Builds the installer (NSIS) for a release.
#
# Rust embeds file paths of used libraries into the binary (for error messages).
# On a developer machine these include the Windows username (C:\Users\<name>\.cargo\...).
# `--remap-path-prefix` replaces them with neutral names at build time. The paths
# are resolved here at runtime so no username is stored in this file.
#
# Run from the project root:  .\tools\build-release.ps1
# Output: target\release\bundle\nsis\ManaTray_<version>_x64-setup.exe

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $HOME '.rustup' }

$flags = @(
    "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$rustupHome=rustup",
    "--remap-path-prefix=$root=manatray"
)
# CARGO_ENCODED_RUSTFLAGS uses the 0x1F control character as a separator so paths
# with spaces work too. Any previously set value is preserved.
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS = (@($previousFlags) + $flags | Where-Object { $_ }) -join [char]0x1f

Push-Location $root
try {
    cargo tauri build
    if ($LASTEXITCODE -ne 0) { throw "cargo tauri build failed ($LASTEXITCODE)" }

    # Verification: the user folder must not appear anywhere in the binary,
    # neither as UTF-8 nor as UTF-16 (both byte alignments). Otherwise abort.
    # Whole paths are searched instead of the bare username, so short names
    # like "max" do not raise false alarms; non-ASCII names are found too.
    $exe = Join-Path $root 'target\release\manatray.exe'
    $bytes = [IO.File]::ReadAllBytes($exe)
    $latin1 = [Text.Encoding]::GetEncoding(28591)  # Latin-1: every byte maps 1:1 to one character (also in PowerShell 5.1)
    $raw = $latin1.GetString($bytes)
    $utf16 = @(
        [Text.Encoding]::Unicode.GetString($bytes),
        [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1)
    )
    $user = [Environment]::UserName
    $needles = @(
        $HOME, ($HOME -replace '\\', '/'), ($HOME -replace '\\', '\\'),
        "\Users\$user\", "/Users/$user/", "\\Users\\$user\\"
    ) | Select-Object -Unique
    $hits = 0
    foreach ($needle in $needles) {
        # UTF-8 bytes of the path, seen through Latin-1, match the raw bytes.
        $utf8 = $latin1.GetString([Text.Encoding]::UTF8.GetBytes($needle))
        $hits += [regex]::Matches($raw, [regex]::Escape($utf8), 'IgnoreCase').Count
        foreach ($text in $utf16) { $hits += [regex]::Matches($text, [regex]::Escape($needle), 'IgnoreCase').Count }
    }
    if ($hits -gt 0) { throw "User directory still appears $hits time(s) in the binary - do not release." }
    Write-Host 'Check passed: no user directory found in the binary.'
} finally {
    if ($null -eq $previousFlags) { Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue }
    else { $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags }
    Pop-Location
}
