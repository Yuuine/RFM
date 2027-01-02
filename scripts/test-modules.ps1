#Requires -Version 5.1
<#
.SYNOPSIS
  Run RFM unit tests grouped by module.

.DESCRIPTION
  The Rust unit tests already live next to the code they cover. This script
  groups them into a small set of modules instead of one test per feature, so
  local runs and CI report one PASS/FAIL line per module:

    config       config::       profiles, settings, paths and stores
    credentials  credentials::  keyring / in-memory credential store
    ssh          ssh::          auth, known_hosts, engine and service
    console      console::      console host protocol, CLI and encoding
    sftp         sftp::         entries, errors, paths and FsService
    transfer     transfer::     pipeline, speed and transfer state
    update       update::       manifest, download/verify and install helpers
    ui           ui::, theme::, assets::  UI state, shell, components, theme tokens, embedded assets and icon constraints
    runtime      logging::, launch::, crash_guard::
    cli          cli_tests::   CLI argument parsing and launch options

  Exit code: 0 when every selected module passes, 1 otherwise.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/test-modules.ps1
.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/test-modules.ps1 -Module config,ssh
#>
param(
    [string[]]$Module = @('all'),
    [switch]$List
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$iconCheckScript = Join-Path $PSScriptRoot 'check-icon-constraints.ps1'
if (-not (Test-Path -LiteralPath $iconCheckScript -PathType Leaf)) {
    throw "Missing icon constraint check: $iconCheckScript"
}
# Dot-source exposes Test-IconConstraints without running its main block.
. $iconCheckScript

$catalog = [ordered]@{
    config = [ordered]@{
        Description = 'profiles, settings, paths and stores'
        Runs = @(
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'config::' }
        )
    }
    credentials = [ordered]@{
        Description = 'keyring / in-memory credential store'
        Runs = @(
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'credentials::' }
        )
    }
    ssh = [ordered]@{
        Description = 'auth, known_hosts, engine and service'
        Runs = @(
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'ssh::' }
        )
    }
    console = [ordered]@{
        Description = 'console host protocol, CLI and encoding'
        Runs = @(
            # `console::` also matches `ssh::console::`; those tests belong to the ssh module.
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'console::'; Skip = @('ssh::console::') }
        )
    }
    sftp = [ordered]@{
        Description = 'entries, errors, paths and FsService'
        Runs = @(
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'sftp::' }
        )
    }
    transfer = [ordered]@{
        Description = 'pipeline, speed and transfer state'
        Runs = @(
            # `transfer::` also matches `ui::activity::transfer::`; skip the UI tests here.
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'transfer::'; Skip = 'ui::activity::transfer::' }
        )
    }
    update = [ordered]@{
        Description = 'in-app update manifest, download and install helpers'
        Runs = @(
            # `update::` also matches `ui::settings::update::`; skip the UI tests here.
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'update::'; Skip = 'ui::settings::update::' }
        )
    }
    ui = [ordered]@{
        Description = 'UI state, shell, components, theme tokens, embedded assets and icon constraints'
        Runs = @(
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'ui::' },
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'theme::' },
            # `assets::` covers the embedded icon/widget asset tests in assets.rs.
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'assets::' }
        )
    }
    runtime = [ordered]@{
        Description = 'logging, launch and crash guard'
        Runs = @(
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'logging::' },
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'launch::' },
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'crash_guard::' }
        )
    }
    cli = [ordered]@{
        Description = 'CLI argument parsing and launch options'
        Runs = @(
            @{ Target = '--bin'; TargetArgs = @('RFM'); Filter = 'cli_tests::' }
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

# libtest filters and --skip are case-sensitive substring matches. Check
# the real test list so a new module cannot silently fall out of CI.
function Assert-ModuleCoverage {
    $previous = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        $output = @(& cargo test --locked --color never --bin RFM -- --list 2>&1 |
            ForEach-Object { $_.ToString() })
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previous
    }
    if ($code -ne 0) {
        $output | Write-Output
        throw "Failed to list RFM tests (cargo exit $code)."
    }

    $testCount = 0
    $errors = @()
    foreach ($line in $output) {
        if ($line -notmatch '^(.+): test$') { continue }
        $testName = $Matches[1]
        $testCount++
        $owners = @()
        foreach ($name in $catalog.Keys) {
            foreach ($run in $catalog[$name].Runs) {
                if (-not $testName.Contains($run.Filter)) { continue }
                $excluded = $false
                foreach ($pattern in $run.Skip) {
                    if ($testName.Contains($pattern)) { $excluded = $true; break }
                }
                if (-not $excluded) { $owners += $name }
            }
        }
        if ($owners.Count -ne 1) {
            $errors += "Test $testName belongs to $($owners.Count) runs [$($owners -join ', ')]"
        }
    }
    if ($testCount -eq 0) { throw 'Could not parse the RFM test list.' }
    if ($errors.Count) { throw ($errors -join [Environment]::NewLine) }
    Write-Output "UNIT COVERAGE: $testCount tests assigned exactly once (including ignored tests)"
}

if ($List) {
    foreach ($name in $names) {
        Write-Output ("{0,-12} {1}" -f $name, $catalog[$name].Description)
    }
    exit 0
}

$selected = @(Resolve-ModuleNames $Module)
if ($selected.Count -eq $names.Count) {
    Assert-ModuleCoverage
}
$results = @()
$totalPassed = 0

foreach ($name in $selected) {
    $entry = $catalog[$name]
    Write-Output ''
    Write-Output ("== UNIT MODULE {0}: {1} ==" -f $name, $entry.Description)

    $moduleOk = $true
    $modulePassed = 0
    $moduleFailed = 0
    $moduleOutput = @()

    # Static anti-bypass guard for ui::icons; runs with the ui module and also
    # in the default/all run without adding a cargo filter or test owner.
    if ($name -eq 'ui') {
        $iconResult = Test-IconConstraints
        if (-not $iconResult.Ok) {
            $moduleOk = $false
            $moduleOutput += @($iconResult.Lines)
        }
    }

    foreach ($run in $entry.Runs) {
        $cargoArgs = @('test', '--locked', $run.Target)
        if ($run.ContainsKey('TargetArgs')) {
            $cargoArgs += $run.TargetArgs
        }
        $cargoArgs += $run.Filter
        if ($run.ContainsKey('Skip')) {
            $cargoArgs += '--'
            foreach ($pattern in $run.Skip) {
                $cargoArgs += @('--skip', $pattern)
            }
        }

        # Windows PowerShell 5.1 turns native stderr into terminating errors
        # when $ErrorActionPreference is Stop; capture cargo output instead.
        $previous = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        $output = @(& cargo @cargoArgs 2>&1 | ForEach-Object { $_.ToString() })
        $code = $LASTEXITCODE
        $ErrorActionPreference = $previous
        $moduleOutput += $output

        if ($code -ne 0) {
            $moduleOk = $false
        }
        foreach ($line in $output) {
            $match = [regex]::Match($line, 'test result:\s+\w+\.\s+(\d+) passed;\s+(\d+) failed')
            if ($match.Success) {
                $modulePassed += [int]$match.Groups[1].Value
                $moduleFailed += [int]$match.Groups[2].Value
            }
        }
    }

    if ($modulePassed -eq 0 -and $moduleOk) {
        $moduleOk = $false
    }
    if ($moduleFailed -gt 0) {
        $moduleOk = $false
    }

    if ($moduleOk) {
        # Keep CI logs readable on success: one summary line per module.
        Write-Output ("UNIT MODULE {0,-12} PASS  ({1} tests)" -f $name, $modulePassed)
    } else {
        foreach ($line in $moduleOutput) {
            Write-Output $line
        }
        Write-Output ("UNIT MODULE {0,-12} FAIL  ({1} passed, {2} failed)" -f $name, $modulePassed, $moduleFailed)
    }

    $totalPassed += $modulePassed
    $results += [pscustomobject]@{
        Module = $name
        Ok = $moduleOk
        Passed = $modulePassed
        Failed = $moduleFailed
    }
}

$passedModules = @($results | Where-Object { $_.Ok }).Count
$allOk = ($passedModules -eq $results.Count)
Write-Output ''
Write-Output ("UNIT RESULT: {0} ({1}/{2} modules, {3} tests)" -f $(if ($allOk) { 'PASS' } else { 'FAIL' }), $passedModules, $results.Count, $totalPassed)
if ($allOk) { exit 0 } else { exit 1 }
