#Requires -Version 5.1
<#
.SYNOPSIS
  Generate dist\latest.json for the in-app updater.

.DESCRIPTION
  Reads the packaged dist\RFM.exe and dist\RFM-Setup.exe, computes their size
  and SHA-256 digest, extracts the matching version section from CHANGELOG.md
  (when present), and writes dist\latest.json with schema version 1.

  The fixed URLs point at GitHub's /releases/latest/download/ redirect, so the
  manifest and the two assets always follow the latest published release.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/make-update-manifest.ps1 -Version 0.1.2 -Tag v0.1.2
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$Tag = '',
    [string]$DistDir = '',
    [string]$Changelog = '',
    [string]$PublishedAt = ''
)

$ErrorActionPreference = 'Stop'

if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Invalid version '$Version' (expected three numeric parts, e.g. 0.1.2)"
}
if (-not $Tag) { $Tag = "v$Version" }
if ($Tag -ne "v$Version") {
    throw "Tag '$Tag' does not match version '$Version' (expected v$Version)"
}

$root = Split-Path -Parent $PSScriptRoot
if (-not $DistDir) { $DistDir = Join-Path $root 'dist' }
if (-not $Changelog) { $Changelog = Join-Path $root 'CHANGELOG.md' }
if (-not $PublishedAt) {
    $PublishedAt = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
}

$portable = Join-Path $DistDir 'RFM.exe'
$installer = Join-Path $DistDir 'RFM-Setup.exe'
foreach ($file in @($portable, $installer)) {
    if (-not (Test-Path -LiteralPath $file)) {
        throw "Missing release artifact: $file"
    }
}

function Get-Sha256 {
    param([string]$Path)
    $sha256 = [System.Security.Cryptography.SHA256]::Create()
    try {
        $stream = [System.IO.File]::OpenRead($Path)
        try {
            $hashBytes = $sha256.ComputeHash($stream)
        } finally {
            $stream.Dispose()
        }
    } finally {
        $sha256.Dispose()
    }
    return ([System.BitConverter]::ToString($hashBytes) -replace '-', '').ToLowerInvariant()
}

function Get-ReleaseNotes {
    param([string]$Path, [string]$Version)
    if (-not (Test-Path -LiteralPath $Path)) { return '' }
    $lines = @(Get-Content -LiteralPath $Path -Encoding UTF8)
    $escaped = [regex]::Escape($Version)
    $pattern = '^##\s+\[?v?' + $escaped + '\]?(?:\s*\(|\s+-|\s*$)'
    $start = -1
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match $pattern) {
            $start = $i
            break
        }
    }
    if ($start -lt 0) { return '' }
    $buffer = New-Object System.Collections.Generic.List[string]
    for ($j = $start + 1; $j -lt $lines.Count; $j++) {
        if ($lines[$j] -match '^##\s+') { break }
        $buffer.Add($lines[$j])
    }
    return (($buffer -join "`n").Trim())
}

$portableItem = Get-Item -LiteralPath $portable
$installerItem = Get-Item -LiteralPath $installer

$manifest = [ordered]@{
    schema = 1
    version = $Version
    tag = $Tag
    published_at = $PublishedAt
    notes = (Get-ReleaseNotes -Path $Changelog -Version $Version)
    assets = [ordered]@{
        installer = [ordered]@{
            url = 'https://github.com/Yuuine/RFM/releases/latest/download/RFM-Setup.exe'
            size = [int64]$installerItem.Length
            sha256 = (Get-Sha256 -Path $installer)
        }
        portable = [ordered]@{
            url = 'https://github.com/Yuuine/RFM/releases/latest/download/RFM.exe'
            size = [int64]$portableItem.Length
            sha256 = (Get-Sha256 -Path $portable)
        }
    }
}

$outPath = Join-Path $DistDir 'latest.json'
$json = $manifest | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($outPath, $json + "`n", (New-Object System.Text.UTF8Encoding($false)))
Write-Host ("Update manifest: {0} (version {1}, installer {2} bytes, portable {3} bytes)" -f $outPath, $Version, $installerItem.Length, $portableItem.Length)
