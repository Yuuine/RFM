#Requires -Version 5.1
<#
.SYNOPSIS
  Audit the RFM Release exe for standalone distribution (release gate).

.DESCRIPTION
  The formal project builds with `+crt-static` (.cargo/config.toml), so
  target\release\RFM.exe must have zero non-system imports and
  zero sibling DLLs.

  For each given exe (default: target\release\RFM.exe) the script reports:
    * file size (bytes / MiB) and SHA256
    * number (and names) of DLL files sitting next to the exe
    * the direct and delay-load imported DLLs, classified as
        - system   : shipped with Windows 10/11 (incl. api-ms-win-* / ext-ms-win-* API sets,
                     UCRT api-ms-win-crt-*, D3D11/DXGI/DirectWrite/...)
        - redist   : non-system DLLs that would have to be redistributed (VC++ runtime etc.)
        - unknown  : not in the system allowlist and not a known redistributable
  Import tables are read with dumpbin.exe (auto-located via vswhere) and fall
  back to a built-in PE import parser when dumpbin is not available
  (-ForcePeParser forces the fallback).

  Exit code: 0 when every exe is standalone (0 redist/unknown imports, 0 sibling DLLs), 1 otherwise.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-exe.ps1 `
      -Exe target\release\RFM.exe
#>
param(
    [Parameter(Position = 0)]
    [string[]]$Exe = @('target\release\RFM.exe'),
    [string]$Dumpbin = '',
    [switch]$ForcePeParser,
    [switch]$Json
)

$ErrorActionPreference = 'Stop'

# Accept both PowerShell arrays (-Exe a,b) and a comma-separated string (-Exe a,b via -File).
$Exe = @($Exe | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ -ne '' })

# ---------------------------------------------------------------------------
# Classification
# ---------------------------------------------------------------------------

# DLLs shipped with Windows 10/11 (System32 / WinSxS). Lowercase.
# icu*.dll: Windows inbox ICU (System32, Windows 10 1903+ / Windows 11); imported by windows-rs ICU bindings.
$script:SystemDlls = @(
    'advapi32.dll', 'authz.dll', 'avrt.dll', 'bcrypt.dll', 'bcryptprimitives.dll', 'cabinet.dll',
    'cfgmgr32.dll', 'clbcatq.dll', 'combase.dll', 'comctl32.dll', 'comdlg32.dll', 'coremessaging.dll',
    'credui.dll', 'crypt32.dll', 'cryptbase.dll', 'cryptnet.dll', 'cryptsp.dll', 'd2d1.dll',
    'd3d11.dll', 'd3d12.dll', 'd3dcompiler_47.dll', 'dbgcore.dll', 'dbghelp.dll', 'dcomp.dll',
    'dhcpcsvc.dll', 'dnsapi.dll', 'dsparse.dll', 'dwmapi.dll', 'dwrite.dll', 'dxcore.dll', 'dxgi.dll',
    'dxva2.dll', 'esent.dll', 'faultrep.dll', 'gdi32.dll', 'gdiplus.dll', 'hid.dll', 'icu.dll',
    'icuin.dll', 'icuuc.dll', 'imagehlp.dll',
    'imm32.dll', 'inputhost.dll', 'iphlpapi.dll', 'kernel32.dll', 'kernelbase.dll', 'mpr.dll',
    'msasn1.dll', 'msctf.dll', 'msctfime.ime', 'msimg32.dll', 'mswsock.dll', 'msvcrt.dll',
    'msvfw32.dll', 'ncrypt.dll', 'netapi32.dll', 'netutils.dll', 'normaliz.dll', 'ntasn1.dll',
    'ntdll.dll', 'ntmarta.dll', 'ole32.dll', 'oleacc.dll', 'oleaut32.dll', 'olepro32.dll',
    'opengl32.dll', 'powrprof.dll', 'profapi.dll', 'propsys.dll', 'psapi.dll', 'rasapi32.dll',
    'rpcrt4.dll', 'rstrtmgr.dll', 'samcli.dll', 'sas.dll', 'secur32.dll', 'sechost.dll',
    'setupapi.dll', 'shcore.dll', 'shell32.dll', 'shlwapi.dll', 'sspicli.dll', 'textinputframework.dll',
    'twinapi.appcore.dll', 'ucrtbase.dll', 'uiautomationcore.dll', 'urlmon.dll', 'user32.dll',
    'userenv.dll', 'usp10.dll', 'uxtheme.dll', 'version.dll', 'wer.dll', 'windows.storage.dll',
    'windows.ui.dll', 'winhttp.dll', 'wininet.dll', 'winmm.dll', 'winnsi.dll', 'winspool.drv',
    'wintrust.dll', 'wldap32.dll', 'ws2_32.dll', 'wtsapi32.dll'
)

# Known non-system DLLs that would have to be shipped next to the exe.
# Windows inbox msvcrt.dll / msvcp_win.dll / ucrtbase.dll are system DLLs, not redistributables.
$script:RedistPattern = '^(vcruntime\d|msvcp\d|msvcr\d|msvci\d|concrt\d|vccorlib\d|vcamp\d|vcomp\d|mfc\d|ucrtbased)|^(vulkan-1|dxcompiler)\.dll$'

function Get-DllClass {
    param([string]$Name)
    $n = $Name.ToLowerInvariant()
    if ($n -match '^(api|ext)-ms-win-') { return 'system' }
    if ($script:SystemDlls -contains $n) { return 'system' }
    if ($n -match $script:RedistPattern) { return 'redist' }
    return 'unknown'
}

# ---------------------------------------------------------------------------
# dumpbin import reader
# ---------------------------------------------------------------------------

function Find-Dumpbin {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $found = & $vswhere -latest -products * -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' 2>$null
        foreach ($f in @($found)) {
            if ($f -and (Test-Path -LiteralPath $f)) { return $f }
        }
    }
    $cmd = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    return $null
}

function Get-DumpbinImports {
    param([string]$Path, [string]$DumpbinPath)
    $direct = New-Object System.Collections.Generic.List[string]
    $delay = New-Object System.Collections.Generic.List[string]
    $lines = @(& $DumpbinPath /nologo /dependents $Path 2>&1 | ForEach-Object { $_.ToString() })
    $mode = ''
    foreach ($line in $lines) {
        if ($line -match 'Image has the following dependencies:') { $mode = 'direct'; continue }
        if ($line -match 'Image has the following delay load dependencies:') { $mode = 'delay'; continue }
        if ($line -match '^\s*Summary\s*$') { $mode = ''; continue }
        if ($mode -eq '') { continue }
        if ($line -match '^\s+(\S+\.\w+)\s*$') {
            if ($mode -eq 'direct') { $direct.Add($Matches[1]) } else { $delay.Add($Matches[1]) }
        }
    }
    return [pscustomobject]@{ Direct = $direct; DelayLoad = $delay }
}

# ---------------------------------------------------------------------------
# Built-in PE import parser (fallback when dumpbin is unavailable)
# ---------------------------------------------------------------------------

function Read-AsciiZ {
    param([byte[]]$Bytes, [int]$Offset)
    if ($Offset -lt 0 -or $Offset -ge $Bytes.Length) { return $null }
    $end = $Offset
    while ($end -lt $Bytes.Length -and $Bytes[$end] -ne 0) { $end++ }
    if ($end -le $Offset) { return $null }
    return [System.Text.Encoding]::ASCII.GetString($Bytes, $Offset, $end - $Offset)
}

function Get-PeImports {
    param([string]$Path)
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $direct = New-Object System.Collections.Generic.List[string]
    $delay = New-Object System.Collections.Generic.List[string]
    if ($bytes.Length -lt 0x40 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) { throw "not a PE file: $Path" }
    $peOff = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOff -lt 0 -or $peOff + 24 -gt $bytes.Length -or [BitConverter]::ToUInt32($bytes, $peOff) -ne 0x00004550) { throw "missing PE signature: $Path" }
    $numSections = [BitConverter]::ToUInt16($bytes, $peOff + 6)
    $optSize = [BitConverter]::ToUInt16($bytes, $peOff + 20)
    $optOff = $peOff + 24
    $magic = [BitConverter]::ToUInt16($bytes, $optOff)
    if ($magic -eq 0x20B) { $dataDirOff = $optOff + 112 }
    elseif ($magic -eq 0x10B) { $dataDirOff = $optOff + 96 }
    else { throw ("unknown optional header magic 0x{0:X} in {1}" -f $magic, $Path) }
    $numDirs = [BitConverter]::ToUInt32($bytes, $dataDirOff - 4)
    $secOff = $optOff + $optSize
    $sections = @()
    for ($i = 0; $i -lt $numSections; $i++) {
        $o = $secOff + $i * 40
        if ($o + 40 -gt $bytes.Length) { break }
        $sections += [pscustomobject]@{
            VA      = [BitConverter]::ToUInt32($bytes, $o + 12)
            VSize   = [BitConverter]::ToUInt32($bytes, $o + 8)
            RawPtr  = [BitConverter]::ToUInt32($bytes, $o + 20)
            RawSize = [BitConverter]::ToUInt32($bytes, $o + 16)
        }
    }
    $convertRva = {
        param([uint32]$Rva)
        foreach ($s in $sections) {
            $size = [Math]::Max($s.VSize, $s.RawSize)
            if ($Rva -ge $s.VA -and $Rva -lt ($s.VA + $size)) {
                $off = [int64]$Rva - [int64]$s.VA + [int64]$s.RawPtr
                if ($off -ge 0 -and $off -lt $bytes.Length) { return [int]$off }
            }
        }
        return -1
    }
    # Import directory (index 1): IMAGE_IMPORT_DESCRIPTOR, 20 bytes each.
    if ($numDirs -gt 1 -and ($dataDirOff + 16) -le $bytes.Length) {
        $impRva = [BitConverter]::ToUInt32($bytes, $dataDirOff + 8)
        $off = & $convertRva $impRva
        while ($off -ge 0 -and ($off + 20) -le $bytes.Length) {
            $oft = [BitConverter]::ToUInt32($bytes, $off)
            $nameRva = [BitConverter]::ToUInt32($bytes, $off + 12)
            $ft = [BitConverter]::ToUInt32($bytes, $off + 16)
            if ($oft -eq 0 -and $nameRva -eq 0 -and $ft -eq 0) { break }
            $nameOff = & $convertRva $nameRva
            if ($nameOff -ge 0) {
                $name = Read-AsciiZ $bytes $nameOff
                if ($name -and -not $direct.Contains($name)) { $direct.Add($name) }
            }
            $off += 20
        }
    }
    # Delay-load import directory (index 13): 32 bytes each; name is at +4 (RVA when grAttrs bit 0 set).
    if ($numDirs -gt 13 -and ($dataDirOff + 14 * 8) -le $bytes.Length) {
        $dlRva = [BitConverter]::ToUInt32($bytes, $dataDirOff + 13 * 8)
        $off = & $convertRva $dlRva
        while ($off -ge 0 -and ($off + 32) -le $bytes.Length) {
            $attrs = [BitConverter]::ToUInt32($bytes, $off)
            $nameRva = [BitConverter]::ToUInt32($bytes, $off + 4)
            if ($attrs -eq 0 -and $nameRva -eq 0) { break }
            if (($attrs -band 1) -ne 0 -and $nameRva -ne 0) {
                $nameOff = & $convertRva $nameRva
                if ($nameOff -ge 0) {
                    $name = Read-AsciiZ $bytes $nameOff
                    if ($name -and -not $delay.Contains($name)) { $delay.Add($name) }
                }
            }
            $off += 32
        }
    }
    return [pscustomobject]@{ Direct = $direct; DelayLoad = $delay }
}

function Get-PeSubsystem {
    param([string]$Path)
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 0x40 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) { throw "not a PE file: $Path" }
    $peOff = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOff -lt 0 -or $peOff + 24 -gt $bytes.Length -or [BitConverter]::ToUInt32($bytes, $peOff) -ne 0x00004550) { throw "missing PE signature: $Path" }
    $optOff = $peOff + 24
    return [BitConverter]::ToUInt16($bytes, $optOff + 68)
}

# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

$dumpbinPath = $null
if (-not $ForcePeParser) {
    if ($Dumpbin) {
        if (-not (Test-Path -LiteralPath $Dumpbin)) { throw "dumpbin not found: $Dumpbin" }
        $dumpbinPath = (Resolve-Path -LiteralPath $Dumpbin).Path
    } else {
        $dumpbinPath = Find-Dumpbin
    }
}

$reports = @()
$allOk = $true

foreach ($item in $Exe) {
    if (-not (Test-Path -LiteralPath $item)) { throw "exe not found: $item" }
    $path = (Resolve-Path -LiteralPath $item).Path
    $fi = Get-Item -LiteralPath $path
    # Compute SHA256 via .NET so Windows PowerShell 5.1 does not depend on
    # the Microsoft.PowerShell.Utility module being importable.
    $sha256 = [System.Security.Cryptography.SHA256]::Create()
    try {
        $stream = [System.IO.File]::OpenRead($path)
        try {
            $hashBytes = $sha256.ComputeHash($stream)
        } finally {
            $stream.Dispose()
        }
    } finally {
        $sha256.Dispose()
    }
    $sha = ([System.BitConverter]::ToString($hashBytes) -replace '-', '').ToLowerInvariant()
    $dir = Split-Path -Parent $path

    $siblingDlls = @(Get-ChildItem -LiteralPath $dir -Filter '*.dll' -File -ErrorAction SilentlyContinue | ForEach-Object { $_.Name } | Sort-Object)
    $pdbs = @(Get-ChildItem -LiteralPath $dir -Filter '*.pdb' -File -ErrorAction SilentlyContinue | ForEach-Object { $_.Name } | Sort-Object)

    $source = ''
    $raw = $null
    if ($dumpbinPath) {
        $raw = Get-DumpbinImports -Path $path -DumpbinPath $dumpbinPath
        $source = "dumpbin ($dumpbinPath)"
    } else {
        $raw = Get-PeImports -Path $path
        $source = 'pe-parser-fallback'
    }

    $directClasses = @()
    $delayClasses = @()
    $seenDirect = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    foreach ($d in $raw.Direct) {
        if ($seenDirect.Add($d)) { $directClasses += [pscustomobject]@{ Name = $d; Class = (Get-DllClass $d) } }
    }
    $seenDelay = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
    foreach ($d in $raw.DelayLoad) {
        if ($seenDelay.Add($d)) { $delayClasses += [pscustomobject]@{ Name = $d; Class = (Get-DllClass $d) } }
    }
    $nonSystem = @($directClasses + $delayClasses | Where-Object { $_.Class -ne 'system' })

    $subsystem = Get-PeSubsystem $path
    $guiSubsystem = ($subsystem -eq 2)
    $ok = ($nonSystem.Count -eq 0) -and ($siblingDlls.Count -eq 0) -and $guiSubsystem
    if (-not $ok) { $allOk = $false }

    $sizeMiB = [math]::Round($fi.Length / 1MB, 2)
    Write-Output ("EXE: {0}" -f $path)
    Write-Output ("  size: {0:N0} B ({1} MiB)" -f $fi.Length, $sizeMiB)
    Write-Output ("  sha256: {0}" -f $sha)
    $siblingPreview = ''
    if ($siblingDlls.Count -gt 0) {
        $shown = @($siblingDlls | Select-Object -First 8)
        $siblingPreview = ' [' + ($shown -join ', ')
        if ($siblingDlls.Count -gt $shown.Count) { $siblingPreview += (', ... +{0} more' -f ($siblingDlls.Count - $shown.Count)) }
        $siblingPreview += ']'
    }
    Write-Output ("  sibling_dll_count: {0}{1}" -f $siblingDlls.Count, $siblingPreview)
    Write-Output ("  sibling_pdb: {0}" -f $(if ($pdbs.Count -gt 0) { ($pdbs -join ', ') + ' (not distributed)' } else { 'none' }))
    Write-Output ("  import_source: {0}" -f $source)
    Write-Output ("  imports_direct ({0}): {1}" -f $directClasses.Count, (($directClasses | ForEach-Object { $_.Name }) -join ', '))
    if ($delayClasses.Count -gt 0) {
        Write-Output ("  imports_delayload ({0}): {1}" -f $delayClasses.Count, (($delayClasses | ForEach-Object { $_.Name }) -join ', '))
    } else {
        Write-Output ("  imports_delayload (0): (none)")
    }
    Write-Output ("  system_imports ({0}): {1}" -f @($directClasses + $delayClasses | Where-Object { $_.Class -eq 'system' }).Count, ((@($directClasses + $delayClasses | Where-Object { $_.Class -eq 'system' }) | ForEach-Object { $_.Name }) -join ', '))
    if ($nonSystem.Count -gt 0) {
        Write-Output ("  NON-SYSTEM imports ({0}): {1}" -f $nonSystem.Count, (($nonSystem | ForEach-Object { "{0}[{1}]" -f $_.Name, $_.Class }) -join ', '))
    } else {
        Write-Output ("  NON-SYSTEM imports (0): (none)")
    }
    Write-Output ("  subsystem: {0}" -f $(if ($guiSubsystem) { 'GUI (Windows)' } else { "CONSOLE/UNKNOWN ($subsystem) - expected GUI" }))
    Write-Output ("  verdict: {0}" -f $(if ($ok) { 'STANDALONE OK (GUI subsystem, no redistributable DLL, no sibling DLL)' } else { 'NOT STANDALONE' }))

    $reports += [pscustomobject]@{
        Path          = $path
        Bytes         = $fi.Length
        MiB           = $sizeMiB
        Sha256        = $sha
        SiblingDlls   = $siblingDlls
        SiblingPdbs   = $pdbs
        ImportSource  = $source
        Direct        = @($directClasses | ForEach-Object { "{0} [{1}]" -f $_.Name, $_.Class })
        DelayLoad     = @($delayClasses | ForEach-Object { "{0} [{1}]" -f $_.Name, $_.Class })
        NonSystem     = @($nonSystem | ForEach-Object { "{0} [{1}]" -f $_.Name, $_.Class })
        Subsystem     = $subsystem
        Standalone    = $ok
    }
}

Write-Output ("RESULT: {0} ({1}/{2} exes standalone)" -f $(if ($allOk) { 'PASS' } else { 'FAIL' }), $(@($reports | Where-Object { $_.Standalone }).Count), $reports.Count)
if ($Json) {
    Write-Output ($reports | ConvertTo-Json -Depth 4)
}
if ($allOk) { exit 0 } else { exit 1 }
