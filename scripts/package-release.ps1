<#
.SYNOPSIS
  Build the two release packages for RFM.

.DESCRIPTION
  Produces:
    dist\RFM.exe        portable executable (copy of target\release\RFM.exe)
    dist\RFM-Setup.exe  Inno Setup installer compiled from installer\RFM.iss

  Fixed asset names let README links use GitHub's /releases/latest/download/<name>
  URLs so they always point at the newest release.

  The version is read from Cargo.toml unless -Version is provided. Inno Setup 6
  (ISCC.exe) must be installed locally or present on PATH.
#>
param(
    [string]$Version = ''
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $Version) {
    $cargo = Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw -Encoding UTF8
    $match = [regex]::Match($cargo, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $match.Success) { throw 'Unable to read package version from Cargo.toml' }
    $Version = $match.Groups[1].Value
}
if ($Version -notmatch '^\d+(\.\d+){1,3}$') {
    throw "Invalid version '$Version' (expected up to four numeric components, e.g. 0.1.0)"
}

Write-Host "Packaging RFM $Version ..."
& cargo build --release --locked
if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }

$exe = Join-Path $root 'target\release\RFM.exe'
if (-not (Test-Path -LiteralPath $exe)) { throw "Missing build output: $exe" }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null

$portable = Join-Path $dist 'RFM.exe'
Copy-Item -LiteralPath $exe -Destination $portable -Force
Write-Host "Portable exe : $portable"

$isccCandidates = @(
    $env:INNO_SETUP_ISCC,
    'C:\Program Files (x86)\Inno Setup 6\ISCC.exe',
    'C:\Program Files\Inno Setup 6\ISCC.exe'
) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }
$iscc = $isccCandidates | Select-Object -First 1
if (-not $iscc) {
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($cmd) { $iscc = $cmd.Source }
}
if (-not $iscc) { throw 'ISCC.exe not found. Install Inno Setup 6 (https://jrsoftware.org/isdl.php) first.' }

$iss = Join-Path $root 'installer\RFM.iss'
& $iscc "/DAppVersion=$Version" $iss
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with exit code $LASTEXITCODE" }

$installer = Join-Path $dist 'RFM-Setup.exe'
if (-not (Test-Path -LiteralPath $installer)) { throw "Missing installer output: $installer" }
Write-Host "Installer    : $installer"

Get-ChildItem -LiteralPath $dist -File | Select-Object Name, Length, LastWriteTime
