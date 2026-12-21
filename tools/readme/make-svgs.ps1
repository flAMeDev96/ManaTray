# Generates the animated SVG graphics for the README:
#   docs/banner.svg     hero banner: illustration (docs/art/hero-raw.png), title, animated bars
#   docs/providers.svg  all provider icons in brand colors (symbols from ui/index.html)
# GitHub renders CSS animations inside SVG images. SVGs cannot load external files
# there, so the illustration is embedded as Base64.
# Run from the project root:  pwsh tools/readme/make-svgs.ps1

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$docs = Join-Path $root 'docs'
$font = "'Segoe UI Variable Display','Segoe UI',system-ui,-apple-system,'Helvetica Neue',Arial,sans-serif"

# --- Resize illustration and embed as JPEG -------------------------------------------
$hero = [System.Drawing.Image]::FromFile((Join-Path $docs 'art/hero-raw.png'))
$bmp = New-Object System.Drawing.Bitmap 1200, 400
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.InterpolationMode = 'HighQualityBicubic'
$g.DrawImage($hero, 0, 0, 1200, 400)
$g.Dispose(); $hero.Dispose()
$jpeg = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg'
$params = New-Object System.Drawing.Imaging.EncoderParameters 1
$params.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter ([System.Drawing.Imaging.Encoder]::Quality), 86L
$ms = New-Object System.IO.MemoryStream
$bmp.Save($ms, $jpeg, $params); $bmp.Dispose()
$heroData = [Convert]::ToBase64String($ms.ToArray())

# --- Banner ------------------------------------------------------------------------------
$bars = @(
    @{ name = 'Claude'; color = '#d97757'; value = 0.62; y = 236 },
    @{ name = 'ChatGPT'; color = '#10a37f'; value = 0.88; y = 270 },
    @{ name = 'Gemini'; color = 'url(#gemini)'; value = 0.95; y = 304 }
)
$barSvg = ($bars | ForEach-Object -Begin { $i = 0 } -Process {
    $w = [int](380 * $_.value)
    $delay = 0.6 + 0.25 * $i; $i++
    @"
  <g class="bar" style="animation-delay:${delay}s">
    <text x="470" y="$($_.y + 13)" class="label">$($_.name)</text>
    <rect x="570" y="$($_.y)" width="380" height="14" rx="7" fill="#ffffff14"/>
    <rect x="570" y="$($_.y)" width="$w" height="14" rx="7" fill="$($_.color)" class="fill" style="--w:${w}px;animation-delay:${delay}s"/>
    <text x="966" y="$($_.y + 13)" class="pct">$([int]($_.value * 100)) %</text>
  </g>
"@ }) -join "`n"

$banner = @"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 400" width="1200" height="400" role="img" aria-label="ManaTray – AI quota at a glance">
  <defs>
    <linearGradient id="gemini" x1="0" x2="1"><stop offset="0" stop-color="#4285f4"/><stop offset="0.6" stop-color="#9b72cb"/><stop offset="1" stop-color="#d96570"/></linearGradient>
    <clipPath id="round"><rect width="1200" height="400" rx="24"/></clipPath>
  </defs>
  <style>
    text { font-family: $font; }
    .title { font-size: 84px; font-weight: 700; fill: #f5f8ff; opacity: 0; animation: rise 0.9s ease-out 0.1s forwards; }
    .tag { font-size: 25px; fill: #8fdcef; opacity: 0; animation: rise 0.9s ease-out 0.35s forwards; }
    .label { font-size: 17px; fill: #c9d3e6; }
    .pct { font-size: 17px; font-weight: 600; fill: #f5f8ff; }
    .bar { opacity: 0; animation: fade 0.6s ease-out forwards; }
    .fill { width: 0; animation: fill 1.6s cubic-bezier(.2,.8,.2,1) forwards, breathe 6s ease-in-out 2.4s infinite; }
    .spark { animation: twinkle 2.4s ease-in-out infinite; transform-box: fill-box; transform-origin: center; }
    @keyframes rise { from { opacity: 0; transform: translateY(12px); } to { opacity: 1; transform: none; } }
    @keyframes fade { to { opacity: 1; } }
    @keyframes fill { from { width: 0; } to { width: var(--w); } }
    @keyframes breathe { 0%, 100% { opacity: 1; } 50% { opacity: 0.75; } }
    @keyframes twinkle { 0%, 100% { opacity: 0.15; transform: scale(0.6); } 50% { opacity: 1; transform: scale(1); } }
    @media (prefers-reduced-motion: reduce) { * { animation: none !important; opacity: 1 !important; } .fill { width: var(--w) !important; } }
  </style>
  <g clip-path="url(#round)">
    <image href="data:image/jpeg;base64,$heroData" width="1200" height="400"/>
    <circle class="spark" cx="160" cy="70" r="3" fill="#7ff0ff" style="animation-delay:0s"/>
    <circle class="spark" cx="250" cy="110" r="2.5" fill="#7ff0ff" style="animation-delay:0.8s"/>
    <circle class="spark" cx="95" cy="150" r="2" fill="#7ff0ff" style="animation-delay:1.6s"/>
    <circle class="spark" cx="300" cy="200" r="2" fill="#7ff0ff" style="animation-delay:0.4s"/>
  </g>
  <text x="466" y="140" class="title">ManaTray</text>
  <text x="470" y="186" class="tag">Your AI quota at a glance – right in the Windows tray</text>
$barSvg
</svg>
"@
Set-Content (Join-Path $docs 'banner.svg') $banner -Encoding utf8NoBOM

# --- Provider overview -------------------------------------------------------------------
$html = Get-Content (Join-Path $root 'ui/index.html') -Raw
function Get-Symbol([string]$id) {
    $m = [regex]::Match($html, "<symbol id=`"icon-$id`"[^>]*>(.*?)</symbol>", 'Singleline')
    if (-not $m.Success) { return $null }
    return $m.Groups[1].Value.Trim()
}
$providers = @(
    @('claude', 'Claude', '#d97757'), @('chatgpt', 'ChatGPT', '#10a37f'), @('antigravity', 'Antigravity', '#8f8cf0'),
    @('huggingface', 'Hugging Face', '#ffd21e'), @('copilot', 'Copilot', '#a371f7'), @('magnific', 'Magnific', '#c86bfa'),
    @('zai', 'z.ai', '#5b8def'), @('minimax', 'MiniMax', '#f2456c'), @('kimi', 'Kimi Code', '#4fc3f7'),
    @('mistral', 'Mistral', '#fa6a1f'), @('elevenlabs', 'ElevenLabs', '#c9c9c9'), @('deepl', 'DeepL', '#3aa0e6'),
    @('grok', 'Grok', '#a9a9b0'), @('muse', 'Muse Code', '#4a9bff'), @('opencode', 'OpenCode Go', '#b3a78f'),
    @('openrouter', 'OpenRouter', '#8f9bff'), @('deepseek', 'DeepSeek', '#5b7cff')
)
$tiles = for ($i = 0; $i -lt $providers.Count; $i++) {
    $id, $name, $color = $providers[$i]
    $col = $i % 6; $row = [math]::Floor($i / 6)
    $x = 24 + $col * 152; $y = 24 + $row * 150
    $inner = Get-Symbol $id
    $icon = if ($inner) {
        "<svg x='$($x + 40)' y='$($y + 22)' width='48' height='48' viewBox='0 0 24 24' style='color:$color'>$inner</svg>"
    } else {
        # Hugging Face uses an emoji in the panel instead of an SVG symbol.
        "<text x='$($x + 64)' y='$($y + 62)' text-anchor='middle' font-size='40'>🤗</text>"
    }
    $delay = [math]::Round(0.06 * $i, 2)
    @"
  <g class="tile" style="animation-delay:${delay}s">
    <rect x="$x" y="$y" width="128" height="128" rx="22" fill="$color" fill-opacity="0.13" stroke="$color" stroke-opacity="0.35"/>
    $icon
    <text x="$($x + 64)" y="$($y + 104)" text-anchor="middle" class="name">$name</text>
  </g>
"@
}
# Three rows of tiles, 150 apart, plus margins.
$height = 24 + 150 * [math]::Ceiling($providers.Count / 6)
$providersSvg = @"
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 936 $height" width="936" height="$height" role="img" aria-label="Supported providers">
  <defs>
    <linearGradient id="gemini-gradient" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#4285F4"/><stop offset="0.55" stop-color="#9B72CB"/><stop offset="1" stop-color="#D96570"/></linearGradient>
  </defs>
  <style>
    .name { font-family: $font; font-size: 15px; font-weight: 600; fill: #8b95a7; }
    .tile { opacity: 0; animation: pop 0.5s cubic-bezier(.2,.8,.2,1) forwards; transform-box: fill-box; transform-origin: center; }
    @keyframes pop { from { opacity: 0; transform: translateY(10px) scale(0.96); } to { opacity: 1; transform: none; } }
    @media (prefers-reduced-motion: reduce) { .tile { animation: none; opacity: 1; } }
  </style>
$($tiles -join "`n")
</svg>
"@
Set-Content (Join-Path $docs 'providers.svg') $providersSvg -Encoding utf8NoBOM
Get-ChildItem (Join-Path $docs '*.svg') | ForEach-Object { "  $($_.Name): $([math]::Round($_.Length / 1KB)) KB" }
