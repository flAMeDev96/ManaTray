# Type-checks ManaTray for macOS and Linux on a Windows PC (Clippy, nothing is linked).
#
# Finds compile errors in the platform code without owning such a system. It does
# not replace the real builds on GitHub (.github/workflows/ci.yml).
#
# Once:   rustup target add aarch64-apple-darwin x86_64-unknown-linux-gnu
# Run:    .\tools\cross-check\cross-check.ps1 [-Target mac|linux|all]
param([ValidateSet('mac', 'linux', 'all')] [string]$Target = 'all')

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$dir = Join-Path $root 'target\cross'
New-Item -ItemType Directory -Force $dir | Out-Null
$stub = Join-Path $dir 'stub.exe'
rustc --edition 2024 -o $stub (Join-Path $PSScriptRoot 'stub.rs')
if ($LASTEXITCODE -ne 0) { throw 'stub.rs does not compile' }

$triples = @{ mac = 'aarch64-apple-darwin'; linux = 'x86_64-unknown-linux-gnu' }
$names = if ($Target -eq 'all') { 'mac', 'linux' } else { , $Target }
# Both at the same time, each with half of the processor cores.
$jobs = [Math]::Max(1, [int]([Environment]::ProcessorCount / $names.Count))
$runs = foreach ($name in $names) {
    Start-ThreadJob -Name $name -ArgumentList $root, $dir, $stub, $triples[$name], $jobs -ScriptBlock {
        param($root, $dir, $stub, $triple, $jobs)
        $key = $triple -replace '-', '_'
        # `env`-style variables for this one process only.
        $info = [Diagnostics.ProcessStartInfo]::new('cargo')
        $info.WorkingDirectory = $root
        $info.RedirectStandardError = $true
        foreach ($a in 'clippy', '--all-targets', '--target', $triple, '--target-dir', "$dir\$triple", '-j', "$jobs", '--', '-D', 'warnings') { $info.ArgumentList.Add($a) }
        $info.Environment["CC_$key"] = $stub
        $info.Environment["CXX_$key"] = $stub
        $info.Environment["AR_$key"] = $stub
        $info.Environment['PKG_CONFIG'] = $stub
        $info.Environment['PKG_CONFIG_ALLOW_CROSS'] = '1'
        $p = [Diagnostics.Process]::Start($info)
        $text = $p.StandardError.ReadToEnd()
        $p.WaitForExit()
        [pscustomobject]@{ Triple = $triple; Code = $p.ExitCode; Text = $text }
    }
}
$failed = $false
foreach ($r in $runs | Receive-Job -Wait -AutoRemoveJob) {
    $lines = $r.Text -split "`n" | Where-Object { $_ -notmatch '^\s+(Compiling|Checking|Downloaded|Downloading)' }
    Write-Host "=== $($r.Triple): $(if ($r.Code -eq 0) { 'OK' } else { 'FAILED' })"
    if ($r.Code -ne 0) { $failed = $true; Write-Host ($lines -join "`n") }
}
if ($failed) { exit 1 }
