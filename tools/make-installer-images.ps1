# Generates the installer images (NSIS) from the illustration docs/art/sidebar-raw.png
# (generated with Gemini) and the app icon:
#   icons/installer/sidebar.bmp  164 x 314  (left side on welcome/finish pages)
#   icons/installer/header.bmp   150 x 57   (top right on the remaining pages)
# NSIS requires 24-bit BMP files.
# Usage:  pwsh tools/make-installer-images.ps1

Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$outDir = Join-Path $root 'icons/installer'
New-Item -ItemType Directory -Force $outDir | Out-Null

function New-Canvas([int]$w, [int]$h) {
    $bmp = New-Object System.Drawing.Bitmap $w, $h, ([System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.PixelOffsetMode = 'HighQuality'
    $g.TextRenderingHint = 'AntiAliasGridFit'
    return $bmp, $g
}

function Get-Font([float]$size, [string]$style = 'Bold') {
    foreach ($name in 'Segoe UI Variable Display', 'Segoe UI') {
        $family = [System.Drawing.FontFamily]::Families | Where-Object Name -eq $name
        if ($family) { return New-Object System.Drawing.Font $name, $size, ([System.Drawing.FontStyle]$style), ([System.Drawing.GraphicsUnit]::Pixel) }
    }
    return New-Object System.Drawing.Font 'Arial', $size, ([System.Drawing.FontStyle]$style), ([System.Drawing.GraphicsUnit]::Pixel)
}

# --- Sidebar image: center-crop illustration, name and subtitle at the bottom --------
$art = [System.Drawing.Image]::FromFile((Join-Path $root 'docs/art/sidebar-raw.png'))
$w = 164; $h = 314
$bmp, $g = New-Canvas $w $h
# Crop with 164:314 aspect ratio, shifted slightly upward (keeps the bottle visible).
$cropW = [int]($art.Height * $w / $h)
$cropX = [int](($art.Width - $cropW) / 2)
$cropH = $art.Height
$src = New-Object System.Drawing.Rectangle $cropX, 0, $cropW, $cropH
$g.DrawImage($art, (New-Object System.Drawing.Rectangle 0, -18, $w, ($h + 18)), $src, [System.Drawing.GraphicsUnit]::Pixel)
$art.Dispose()

$center = New-Object System.Drawing.StringFormat
$center.Alignment = 'Center'
$white = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(245, 248, 255))
$cyan = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(110, 225, 245))
$g.DrawString('ManaTray', (Get-Font 25), $white, (New-Object System.Drawing.RectangleF 0, 232, $w, 34), $center)
$g.DrawString("KI-Kontingente im Blick`nAI quota at a glance", (Get-Font 10.5 'Regular'), $cyan, (New-Object System.Drawing.RectangleF 0, 266, $w, 34), $center)
$g.Dispose()
$bmp.Save((Join-Path $outDir 'sidebar.bmp'), [System.Drawing.Imaging.ImageFormat]::Bmp)
$bmp.Dispose()

# --- Header image: white background (matching the installer header), icon on right ---
$w = 150; $h = 57
$bmp, $g = New-Canvas $w $h
$g.Clear([System.Drawing.Color]::White)
$icon = [System.Drawing.Image]::FromFile((Join-Path $root 'icons/icon.png'))
$size = 45
$g.DrawImage($icon, (New-Object System.Drawing.Rectangle ($w - $size - 6), 6, $size, $size))
$icon.Dispose()
$g.Dispose()
$bmp.Save((Join-Path $outDir 'header.bmp'), [System.Drawing.Imaging.ImageFormat]::Bmp)
$bmp.Dispose()

Write-Host "Installer images written to $outDir"
