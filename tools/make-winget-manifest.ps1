# Erzeugt die Paketbeschreibung (Manifest) für den Windows-Paket-Manager winget
# aus einem *veröffentlichten* GitHub-Release und prüft sie mit `winget validate`.
#
#   packaging/winget/manifests/f/flAMeDev96/ManaTray/<version>/
#     flAMeDev96.ManaTray.yaml               (Version)
#     flAMeDev96.ManaTray.installer.yaml     (Download-Adresse, SHA-256)
#     flAMeDev96.ManaTray.locale.en-US.yaml  (Beschreibung, Lizenz, Links)
#     flAMeDev96.ManaTray.locale.de-DE.yaml  (deutsche Beschreibung)
#
# Die Ordnerstruktur entspricht dem Repository microsoft/winget-pkgs; eingereicht wird
# per Pull Request dorthin. Aufruf:  pwsh tools/make-winget-manifest.ps1 -Version 0.1.0

param(
    [Parameter(Mandatory)] [string] $Version,
    # Zum Testen vor der Veröffentlichung: lokale Installer-Datei statt Download.
    [string] $LocalInstaller
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$id = 'flAMeDev96.ManaTray'
$repo = 'flAMeDev96/ManaTray'
$schema = '1.12.0'
$file = "ManaTray_${Version}_x64-setup.exe"
$url = "https://github.com/$repo/releases/download/v$Version/$file"

if ($LocalInstaller) {
    $hash = (Get-FileHash $LocalInstaller -Algorithm SHA256).Hash
    Write-Warning 'SHA-256 aus der lokalen Datei – nur zum Testen, nicht einreichen.'
} else {
    # Genau die Datei, die winget später lädt: vom veröffentlichten Release.
    $tmp = Join-Path ([IO.Path]::GetTempPath()) $file
    Invoke-WebRequest -Uri $url -OutFile $tmp -UseBasicParsing
    $hash = (Get-FileHash $tmp -Algorithm SHA256).Hash
    Remove-Item $tmp
}
$date = (Get-Date).ToString('yyyy-MM-dd')
$out = Join-Path $root "packaging/winget/manifests/f/flAMeDev96/ManaTray/$Version"
New-Item -ItemType Directory -Force $out | Out-Null

$files = [ordered]@{
"$id.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.version.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: $schema
"@
"$id.installer.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.installer.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
Platform:
- Windows.Desktop
MinimumOSVersion: 10.0.17763.0
InstallerType: nullsoft
Scope: user
InstallModes:
- interactive
- silent
UpgradeBehavior: install
ReleaseDate: $date
AppsAndFeaturesEntries:
- DisplayName: ManaTray
  Publisher: flAMeDev96
  ProductCode: ManaTray
Installers:
- Architecture: x64
  InstallerUrl: $url
  InstallerSha256: $hash
ManifestType: installer
ManifestVersion: $schema
"@
"$id.locale.en-US.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.defaultLocale.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
PackageLocale: en-US
Publisher: flAMeDev96
PublisherUrl: https://github.com/flAMeDev96
PublisherSupportUrl: https://github.com/$repo/issues
Author: flAMeDev96
PackageName: ManaTray
PackageUrl: https://github.com/$repo
License: GPL-3.0-or-later
LicenseUrl: https://github.com/$repo/blob/main/LICENSE
ShortDescription: Tray app that shows the remaining quota of your AI subscriptions.
Description: |-
  ManaTray shows how much of your AI subscriptions' quota is left – remaining percent and a reset countdown
  per window (5 hours, week, month) – for Claude, ChatGPT, Google Antigravity, Hugging Face and more.
  It only reads usage information and never sends prompts. Unofficial, not affiliated with any provider.
Moniker: manatray
Tags:
- ai
- quota
- usage
- tray
- claude
- chatgpt
- gemini
ReleaseNotesUrl: https://github.com/$repo/releases/tag/v$Version
ManifestType: defaultLocale
ManifestVersion: $schema
"@
"$id.locale.de-DE.yaml" = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.locale.$schema.schema.json
PackageIdentifier: $id
PackageVersion: $Version
PackageLocale: de-DE
Publisher: flAMeDev96
PackageName: ManaTray
License: GPL-3.0-or-later
ShortDescription: Tray-App, die das Restkontingent deiner KI-Abos anzeigt.
Description: |-
  ManaTray zeigt, wie viel Kontingent deiner KI-Abos noch übrig ist – Restprozent und Countdown bis zum
  Reset je Fenster (5 Stunden, Woche, Monat) – für Claude, ChatGPT, Google Antigravity, Hugging Face und mehr.
  Liest nur Nutzungswerte und sendet keine Prompts. Inoffiziell, mit keinem Anbieter verbunden.
ManifestType: locale
ManifestVersion: $schema
"@
}
foreach ($name in $files.Keys) {
    # UTF-8 ohne BOM, LF-Zeilenenden (wie in winget-pkgs üblich).
    [IO.File]::WriteAllText((Join-Path $out $name), ($files[$name] -replace "`r`n", "`n") + "`n", (New-Object Text.UTF8Encoding $false))
}
Write-Host "Manifest geschrieben: $out (SHA-256 $hash)"
winget validate --manifest $out
