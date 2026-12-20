# Generates the README screenshots from the real panel (ui/...) with sample data
# (tools/readme/mock-tauri.js, no real accounts) using headless Edge.
#   docs/screenshots/*.png   panel in various looks and languages (2x resolution)
# Run from the project root:  pwsh tools/readme/make-readme-images.ps1

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$outDir = Join-Path $root 'docs/screenshots'
New-Item -ItemType Directory -Force $outDir | Out-Null
$edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
          "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw 'Microsoft Edge not found' }
$page = 'file:///' + ((Join-Path $PSScriptRoot 'demo.html') -replace '\\', '/')

# Name = query parameters for the demo page
$shots = [ordered]@{
    'panel-dark-de'      = 'lang=de&theme=dark'
    'panel-light-en'     = 'lang=en&theme=light'
    'panel-taskbar-de'   = 'lang=de&theme=taskbar&taskbar=%233b2a6b'
    'panel-taskbar-teal' = 'lang=en&theme=taskbar&taskbar=%23006a73'
    'settings-dark-en'   = 'lang=en&theme=dark&view=settings'
}

foreach ($name in $shots.Keys) {
    $raw = Join-Path $env:TEMP "manatray-$name-raw.png"
    # Separate profile per screenshot so localStorage (theme) does not persist.
    $profile = Join-Path $env:TEMP "manatray-edge-$name"
    & $edge --headless=new --disable-gpu --hide-scrollbars --no-first-run "--user-data-dir=$profile" `
        --force-device-scale-factor=2 --window-size=520,600 --virtual-time-budget=4000 `
        "--screenshot=$raw" "$page`?$($shots[$name])" 2>$null | Out-Null
    # Crop to panel size 380 x 600 (760 x 1200 at 2x).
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
Write-Host "Screenshots saved to $outDir"
