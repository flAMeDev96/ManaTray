# Erzeugt icons/icon.ico (App-/Fenster-Icon, mehrere Größen) und icons/icon.png
# aus der Vorlage icons/source/manatray-potion.png (mit Gemini generiert).
#
# Die Vorlage hat einen dunklen Außenrand um eine abgerundete Kachel. Wir schneiden
# die Kachel aus (-Crop: x y Breite Höhe in Pixeln der Vorlage) und machen die Ecken
# mit eigener Rundung transparent.
#
# Das Tray-Icon selbst wird zur Laufzeit in Rust gezeichnet (Torte je nach Kontingent).
# Aufruf:  pwsh tools/make-icon.ps1

param(
    [string] $Source = (Join-Path (Split-Path -Parent $PSScriptRoot) 'icons/source/manatray-potion.png'),
    [int[]] $Crop = @(102, 102, 819, 819),
    # Eckenradius als Anteil der Kantenlänge (etwas größer als in der Vorlage,
    # damit keine dunklen Reste der alten Ecken stehen bleiben).
    [double] $Radius = 0.22
)

Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$iconDir = Join-Path $root 'icons'
$src = [System.Drawing.Image]::FromFile((Resolve-Path $Source))

function New-RoundedPath([float]$size, [float]$r) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc(0, 0, $d, $d, 180, 90)
    $p.AddArc($size - $d, 0, $d, $d, 270, 90)
    $p.AddArc($size - $d, $size - $d, $d, $d, 0, 90)
    $p.AddArc(0, $size - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    return $p
}

function New-IconPng([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.SmoothingMode = 'AntiAlias'
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.PixelOffsetMode = 'HighQuality'
    $g.CompositingQuality = 'HighQuality'

    # Kachel mit runden Ecken füllen: Ausschnitt der Vorlage als Textur.
    $dest = New-Object System.Drawing.Rectangle 0, 0, $size, $size
    $srcRect = New-Object System.Drawing.Rectangle $Crop[0], $Crop[1], $Crop[2], $Crop[3]
    $tile = New-Object System.Drawing.Bitmap $size, $size
    $tg = [System.Drawing.Graphics]::FromImage($tile)
    $tg.InterpolationMode = 'HighQualityBicubic'
    $tg.PixelOffsetMode = 'HighQuality'
    $tg.DrawImage($src, $dest, $srcRect, [System.Drawing.GraphicsUnit]::Pixel)
    $tg.Dispose()

    $brush = New-Object System.Drawing.TextureBrush $tile
    $path = New-RoundedPath $size ($size * $Radius)
    $g.FillPath($brush, $path)
    $brush.Dispose(); $path.Dispose(); $tile.Dispose(); $g.Dispose()

    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    return , $ms.ToArray()
}

$sizes = @(16, 24, 32, 48, 64, 128, 256)
$pngs = @{}
foreach ($s in $sizes) { $pngs[$s] = New-IconPng $s }
$src.Dispose()

[System.IO.File]::WriteAllBytes((Join-Path $iconDir 'icon.png'), $pngs[256])

# ICO-Datei mit eingebetteten PNGs (seit Windows Vista gültig)
$ms = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter $ms
$w.Write([UInt16]0); $w.Write([UInt16]1); $w.Write([UInt16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
foreach ($s in $sizes) {
    $data = $pngs[$s]
    $dim = if ($s -ge 256) { 0 } else { $s }
    $w.Write([byte]$dim); $w.Write([byte]$dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([UInt16]1); $w.Write([UInt16]32)
    $w.Write([UInt32]$data.Length); $w.Write([UInt32]$offset)
    $offset += $data.Length
}
foreach ($s in $sizes) { $w.Write($pngs[$s]) }
$w.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $iconDir 'icon.ico'), $ms.ToArray())
Write-Host "Icons geschrieben nach $iconDir"
