# Erzeugt die Screenshots für die README aus dem echten Panel (ui/…) mit Beispieldaten
# (tools/readme/mock-tauri.js, keine echten Konten) – per Edge im Headless-Modus.
#   docs/screenshots/*.png   Panel in verschiedenen Looks und Sprachen (2x Auflösung)
# Aufruf aus dem Projektordner:  pwsh tools/readme/make-readme-images.ps1

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$outDir = Join-Path $root 'docs/screenshots'
New-Item -ItemType Directory -Force $outDir | Out-Null
$edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
          "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw 'Microsoft Edge nicht gefunden' }
$page = 'file:///' + ((Join-Path $PSScriptRoot 'demo.html') -replace '\\', '/')

# Name = Parameter für die Demo-Seite
$shots = [ordered]@{
    'panel-dark-de'      = 'lang=de&theme=dark'
    'panel-light-en'     = 'lang=en&theme=light'
    'panel-taskbar-de'   = 'lang=de&theme=taskbar&taskbar=%233b2a6b'
    'panel-taskbar-teal' = 'lang=en&theme=taskbar&taskbar=%23006a73'
    'settings-dark-en'   = 'lang=en&theme=dark&view=settings'
}

foreach ($name in $shots.Keys) {
    $raw = Join-Path $env:TEMP "manatray-$name-raw.png"
    # Eigenes Profil pro Bild: localStorage (Farbschema) soll nicht hängen bleiben.
    $profile = Join-Path $env:TEMP "manatray-edge-$name"
    & $edge --headless=new --disable-gpu --hide-scrollbars --no-first-run "--user-data-dir=$profile" `
        --force-device-scale-factor=2 --window-size=520,600 --virtual-time-budget=4000 `
        "--screenshot=$raw" "$page`?$($shots[$name])" 2>$null | Out-Null
    # Auf die Panelgröße 380 × 600 (bei 2x: 760 × 1200) zuschneiden.
    $img = [System.Drawing.Image]::FromFile($raw)
    $crop = New-Object System.Drawing.Bitmap 760, 1200
    $g = [System.Drawing.Graphics]::FromImage($crop)
    $g.DrawImage($img, (New-Object System.Drawing.Rectangle 0, 0, 760, 1200), (New-Object System.Drawing.Rectangle 0, 0, 760, 1200), [System.Drawing.GraphicsUnit]::Pixel)
    $g.Dispose(); $img.Dispose()
    $crop.Save((Join-Path $outDir "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $crop.Dispose()
    Remove-Item $raw, $profile -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "  $name.png"
}
Write-Host "Screenshots in $outDir"
