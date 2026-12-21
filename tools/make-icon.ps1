# Generates icons/icon.ico (app/window icon, multiple sizes) and icons/icon.png
# from the source artwork icons/source/manatray-potion.png (generated with Gemini).
#
# The source image has a dark outer border around a rounded tile. We crop out
# the tile (-Crop: x y width height in pixels of the source) and make the corners
# transparent with our own rounding.
#
# The tray icon itself is drawn at runtime in Rust (segmented ring, src/tray.rs).
# Usage:  pwsh tools/make-icon.ps1

param(
    [string] $Source = (Join-Path (Split-Path -Parent $PSScriptRoot) 'icons/source/manatray-potion.png'),
    [int[]] $Crop = @(102, 102, 819, 819),
    # Corner radius as a fraction of the edge length (slightly larger than in the
    # source image so no dark remnants of the original corners remain).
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

    # Fill rounded tile using the cropped region of the source image as a texture.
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
# Panel header (shown at 34 px, so 128 px stays sharp up to 300 % scaling)
[System.IO.File]::WriteAllBytes((Join-Path $root 'ui/icon.png'), $pngs[128])

# ICO file with embedded PNGs (supported since Windows Vista)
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
Write-Host "Icons written to $iconDir"
