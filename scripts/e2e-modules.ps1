#Requires -Version 5.1
<#
.SYNOPSIS
  Module-level end-to-end smoke checks for the RFM executable.

.DESCRIPTION
  Exercises the real RFM.exe without network peers, interactive input or
  screenshots. Each module runs a small set of representative checks:

    cli         --version / --help / invalid argument, clean startup and exit
    config      clean data dir writes settings.json; corrupt config opens the
                recovery path without rewriting the broken file
    connection  new-connection dialogs, validation, host-key dialogs, toasts
    remote      connected remote view states (empty/error/filter/menus/rename)
    transfer    log drawer, transfer drawer and transfer conflict dialog
    shell       multi-tab layout and settings tab
    update      in-app update available state in Settings
    stability   reconnect banners, startup recovery window and crash error page

  UI checks launch `--automation-scenario <name> --exit-after-ms <ms>` in an
  isolated temporary data directory with `--memory-credentials`, then verify a
  clean exit code (0), `event=app_started` in logs\app.log (where applicable)
  and no logs\crash.json.

  Only RFC 5737 demo data and temporary directories are used.

  Exit code: 0 when every selected module passes, 1 otherwise.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/e2e-modules.ps1 -Exe target\release\RFM.exe
.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/e2e-modules.ps1 -Module cli,config
#>
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\target\release\RFM.exe'),
    [string[]]$Module = @('all'),
    [int]$ExitAfterMs = 700,
    [int]$TimeoutMs = 20000,
    [switch]$KeepTemp,
    [switch]$List
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $Exe)) {
    throw "Executable not found: $Exe (build with: cargo build --release --locked)"
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path

$catalog = [ordered]@{
    cli = [ordered]@{
        Description = 'CLI options, clean startup and exit'
        Scenarios = @()
    }
    config = [ordered]@{
        Description = 'settings persistence and corrupt-config recovery'
        Scenarios = @()
    }
    connection = [ordered]@{
        Description = 'connect dialogs, host keys and toasts'
        Scenarios = @(
            'dialog-password',
            'dialog-privatekey',
            'dialog-errors',
            'hostkey-unknown',
            'hostkey-changed',
            'toasts'
        )
    }
    remote = [ordered]@{
        Description = 'remote browser states and menus'
        Scenarios = @(
            'connected',
            'remote-empty',
            'remote-error',
            'remote-filter',
            'remote-filter-empty',
            'remote-delete-confirm',
            'remote-file-menu',
            'remote-blank-menu',
            'remote-search',
            'paste-confirm',
            'new-menu',
            'remote-rename',
            'console-suggest',
            'remote-fixtures'
        )
    }
    transfer = [ordered]@{
        Description = 'log drawer, transfer drawer and conflict dialog'
        Scenarios = @(
            'log-console',
            'transfer-panel',
            'transfer-conflict'
        )
    }
    shell = [ordered]@{
        Description = 'multi-tab layout and settings tab'
        Scenarios = @(
            'tabs',
            'console-close-confirm',
            'settings',
            'font-picker'
        )
    }
    update = [ordered]@{
        Description = 'in-app update states'
        Scenarios = @(
            'update-available',
            'whats-new',
            'whats-new-empty'
        )
    }
    stability = [ordered]@{
        Description = 'reconnect banners, startup recovery and crash error page'
        Scenarios = @(
            'startup-recovery',
            'crash-error',
            'reconnecting',
            'reconnect-failed'
        )
    }
}

$names = @($catalog.Keys)

function Resolve-ModuleNames {
    param([string[]]$Requested)
    $expanded = @()
    foreach ($item in $Requested) {
        foreach ($part in ($item -split ',')) {
            $name = $part.Trim().ToLowerInvariant()
            if ($name) { $expanded += $name }
        }
    }
    if ($expanded.Count -eq 0 -or ($expanded -contains 'all')) {
        return $names
    }
    foreach ($name in $expanded) {
        if (-not $catalog.Contains($name)) {
            throw "Unknown module '$name'. Available: $($names -join ', '), all"
        }
    }
    return @($names | Where-Object { $expanded -contains $_ })
}

if ($List) {
    foreach ($name in $names) {
        $scenarios = @($catalog[$name].Scenarios)
        $suffix = if ($scenarios.Count -gt 0) { ' [' + ($scenarios -join ', ') + ']' } else { '' }
        Write-Output ("{0,-12} {1}{2}" -f $name, $catalog[$name].Description, $suffix)
    }
    exit 0
}

$runRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("rfm-e2e-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force -Path $runRoot | Out-Null

$script:checks = @()
$script:checkCounter = 0

function Add-Check {
    param([string]$Name, [bool]$Ok, [string]$Detail = '')
    $script:checks += [pscustomobject]@{ Name = $Name; Ok = $Ok; Detail = $Detail }
    $flag = if ($Ok) { 'PASS' } else { 'FAIL' }
    Write-Output ("CHECK {0} {1} {2}" -f $flag, $Name, $Detail)
}

function New-DataDir {
    param([string]$Name)
    $script:checkCounter += 1
    $safe = ($Name -replace '[^A-Za-z0-9_-]', '_')
    $dir = Join-Path $runRoot ("{0:D2}-{1}" -f $script:checkCounter, $safe)
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    return $dir
}

function Quote-Arg {
    param([string]$Value)
    return '"' + ($Value -replace '"', '\"') + '"'
}

function Invoke-Rfm {
    param(
        [string[]]$Arguments,
        [int]$Timeout = $TimeoutMs,
        [switch]$Redirect
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = ($Arguments -join ' ')
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    if ($Redirect) {
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
    }
    $proc = [System.Diagnostics.Process]::Start($psi)
    $outTask = $null
    $errTask = $null
    if ($Redirect) {
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
    }
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $exited = $proc.WaitForExit($Timeout)
    if (-not $exited) {
        try { $proc.Kill() } catch { }
        try { $proc.WaitForExit(3000) | Out-Null } catch { }
    }
    $sw.Stop()
    $exitCode = $null
    try { $exitCode = $proc.ExitCode } catch { }
    $stdout = ''
    $stderr = ''
    if ($Redirect) {
        try { $stdout = $outTask.GetAwaiter().GetResult() } catch { }
        try { $stderr = $errTask.GetAwaiter().GetResult() } catch { }
    }
    return [pscustomobject]@{
        Exited = $exited
        ExitCode = $exitCode
        ElapsedMs = $sw.ElapsedMilliseconds
        StdOut = $stdout
        StdErr = $stderr
    }
}

function Invoke-Scenario {
    param(
        [string]$Scenario,
        [string]$Module,
        [bool]$ExpectLog = $true
    )
    $dir = New-DataDir ($Module + '-' + $Scenario)
    $arguments = @(
        '--exit-after-ms', "$ExitAfterMs",
        '--data-dir', (Quote-Arg $dir),
        '--memory-credentials',
        '--automation-scenario', $Scenario
    )
    $result = Invoke-Rfm -Arguments $arguments
    $logPath = Join-Path $dir 'logs\app.log'
    $crashPath = Join-Path $dir 'logs\crash.json'
    $logOk = $true
    $logShown = 'n/a'
    if ($ExpectLog) {
        $logOk = (Test-Path -LiteralPath $logPath) -and
            ([System.IO.File]::ReadAllText($logPath) -match 'event=app_started')
        $logShown = $logOk
    }
    $crashOk = -not (Test-Path -LiteralPath $crashPath)
    $ok = $result.Exited -and ($result.ExitCode -eq 0) -and $logOk -and $crashOk
    $detail = "scenario={0} exit={1} ms={2} log={3} crashJson={4}" -f `
        $Scenario, $result.ExitCode, $result.ElapsedMs, $logShown, (-not $crashOk)
    if ($result.StdErr.Trim()) {
        $detail += ' stderr=' + ($result.StdErr.Trim() -replace '\s+', ' ')
    }
    Add-Check ("{0}.{1}" -f $Module, $Scenario) $ok $detail
}

function Test-CliModule {
    $version = Invoke-Rfm -Arguments @('--version') -Redirect
    $versionOk = $version.Exited -and ($version.ExitCode -eq 0) -and
        ($version.StdOut -match '^RFM \d+\.\d+')
    Add-Check 'cli.version' $versionOk ("exit={0} out={1}" -f $version.ExitCode, $version.StdOut.Trim())

    $help = Invoke-Rfm -Arguments @('--help') -Redirect
    $helpOk = $help.Exited -and ($help.ExitCode -eq 0) -and
        ($help.StdOut -match '--automation-scenario') -and ($help.StdOut -match '--data-dir')
    Add-Check 'cli.help' $helpOk ("exit={0} out={1}B" -f $help.ExitCode, $help.StdOut.Length)

    $bad = Invoke-Rfm -Arguments @('--definitely-not-an-option') -Redirect
    $badOk = $bad.Exited -and ($bad.ExitCode -ne 0) -and ($bad.StdErr -match 'error:')
    $badDetail = ($bad.StdErr.Trim() -replace '\s+', ' ')
    Add-Check 'cli.invalid_argument' $badOk ("exit={0} stderr={1}" -f $bad.ExitCode, $badDetail)

    $dir = New-DataDir 'cli-boot'
    $boot = Invoke-Rfm -Arguments @(
        '--exit-after-ms', "$ExitAfterMs",
        '--data-dir', (Quote-Arg $dir),
        '--memory-credentials'
    )
    $logPath = Join-Path $dir 'logs\app.log'
    $bootLogOk = (Test-Path -LiteralPath $logPath) -and
        ([System.IO.File]::ReadAllText($logPath) -match 'event=app_started')
    $bootOk = $boot.Exited -and ($boot.ExitCode -eq 0) -and $bootLogOk
    Add-Check 'cli.clean_boot' $bootOk ("exit={0} ms={1} log={2}" -f $boot.ExitCode, $boot.ElapsedMs, $bootLogOk)
}

function Test-ConfigModule {
    # Clean data dir: settings.json is created on exit and parses as JSON.
    $clean = New-DataDir 'config-clean'
    $result = Invoke-Rfm -Arguments @(
        '--exit-after-ms', "$ExitAfterMs",
        '--data-dir', (Quote-Arg $clean),
        '--memory-credentials'
    )
    $settingsPath = Join-Path $clean 'settings.json'
    $settingsOk = $false
    if (Test-Path -LiteralPath $settingsPath) {
        try {
            $doc = [System.IO.File]::ReadAllText($settingsPath) | ConvertFrom-Json
            $settingsOk = ($null -ne $doc.version)
        } catch {
            $settingsOk = $false
        }
    }
    Add-Check 'config.settings_written' ($result.Exited -and ($result.ExitCode -eq 0) -and $settingsOk) `
        ("exit={0} settings={1}" -f $result.ExitCode, $settingsOk)

    # Corrupt profiles.json: recovery window opens, exits cleanly, and the
    # broken file stays untouched until the user confirms a backup.
    $corruptProfiles = New-DataDir 'config-corrupt-profiles'
    [System.IO.File]::WriteAllText((Join-Path $corruptProfiles 'profiles.json'), '{broken', (New-Object System.Text.UTF8Encoding($false)))
    $badProfiles = Invoke-Rfm -Arguments @(
        '--exit-after-ms', "$ExitAfterMs",
        '--data-dir', (Quote-Arg $corruptProfiles),
        '--memory-credentials'
    )
    $profilesRaw = [System.IO.File]::ReadAllText((Join-Path $corruptProfiles 'profiles.json'))
    $profilesCrash = Test-Path -LiteralPath (Join-Path $corruptProfiles 'logs\crash.json')
    Add-Check 'config.corrupt_profiles_recovery' `
        ($badProfiles.Exited -and ($badProfiles.ExitCode -eq 0) -and ($profilesRaw -eq '{broken') -and (-not $profilesCrash)) `
        ("exit={0} untouched={1} crashJson={2}" -f $badProfiles.ExitCode, ($profilesRaw -eq '{broken'), $profilesCrash)

    # Corrupt settings.json follows the same read-only recovery path.
    $corruptSettings = New-DataDir 'config-corrupt-settings'
    [System.IO.File]::WriteAllText((Join-Path $corruptSettings 'settings.json'), '{broken', (New-Object System.Text.UTF8Encoding($false)))
    $badSettings = Invoke-Rfm -Arguments @(
        '--exit-after-ms', "$ExitAfterMs",
        '--data-dir', (Quote-Arg $corruptSettings),
        '--memory-credentials'
    )
    $settingsRaw = [System.IO.File]::ReadAllText((Join-Path $corruptSettings 'settings.json'))
    $settingsCrash = Test-Path -LiteralPath (Join-Path $corruptSettings 'logs\crash.json')
    Add-Check 'config.corrupt_settings_recovery' `
        ($badSettings.Exited -and ($badSettings.ExitCode -eq 0) -and ($settingsRaw -eq '{broken') -and (-not $settingsCrash)) `
        ("exit={0} untouched={1} crashJson={2}" -f $badSettings.ExitCode, ($settingsRaw -eq '{broken'), $settingsCrash)
}

$selected = @(Resolve-ModuleNames $Module)
$moduleResults = @()
try {
    Write-Output ("E2E EXE: " + $Exe)
    Write-Output ("E2E RUN_DIR: " + $runRoot)

    foreach ($name in $selected) {
        $entry = $catalog[$name]
        $before = $script:checks.Count
        Write-Output ''
        Write-Output ("== E2E MODULE {0}: {1} ==" -f $name, $entry.Description)

        switch ($name) {
            'cli' { Test-CliModule }
            'config' { Test-ConfigModule }
            default {
                foreach ($scenario in @($entry.Scenarios)) {
                    $expectLog = ($scenario -ne 'startup-recovery')
                    Invoke-Scenario -Scenario $scenario -Module $name -ExpectLog $expectLog
                }
            }
        }

        $moduleChecks = @($script:checks[$before..($script:checks.Count - 1)])
        $failed = @($moduleChecks | Where-Object { -not $_.Ok }).Count
        $ok = ($moduleChecks.Count -gt 0) -and ($failed -eq 0)
        $moduleResults += [pscustomobject]@{ Module = $name; Ok = $ok; Count = $moduleChecks.Count }
        $flag = if ($ok) { 'PASS' } else { 'FAIL' }
        Write-Output ("E2E MODULE {0,-12} {1}  ({2} checks)" -f $name, $flag, $moduleChecks.Count)
    }
} finally {
    if (-not $KeepTemp) {
        try { Remove-Item -Recurse -Force -LiteralPath $runRoot -ErrorAction SilentlyContinue } catch { }
    } else {
        Write-Output ("E2E KEPT: " + $runRoot)
    }
}

$passedChecks = @($script:checks | Where-Object { $_.Ok }).Count
$failedChecks = @($script:checks | Where-Object { -not $_.Ok }).Count
$passedModules = @($moduleResults | Where-Object { $_.Ok }).Count
$allOk = ($failedChecks -eq 0) -and ($passedModules -eq $moduleResults.Count)
Write-Output ''
Write-Output ("E2E RESULT: {0} ({1}/{2} modules, {3} checks passed, {4} failed)" -f `
    $(if ($allOk) { 'PASS' } else { 'FAIL' }), $passedModules, $moduleResults.Count, $passedChecks, $failedChecks)
if ($allOk) { exit 0 } else { exit 1 }
