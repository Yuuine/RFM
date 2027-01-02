#Requires -Version 5.1
# Lightweight icon guard for business UI code. Exact file exceptions:
#   src/ui/icons/mod.rs           unified icon implementation (all rules)
#   src/ui/icons/file.rs          layered icons (constructor + raw SVG)
#   src/ui/components/spinner.rs  framework spinner (IconName + svg element)
param([switch]$SelfTest)

$ErrorActionPreference = 'Stop'
$IconRoot = Split-Path -Parent $PSScriptRoot

function Get-IconAllowedRules {
    param([string]$RelativePath)
    switch ($RelativePath) {
        'src/ui/icons/mod.rs'          { return @('*') }
        'src/ui/icons/file.rs'         { return @('icon-constructor', 'icon-raw-svg') }
        'src/ui/components/spinner.rs' { return @('gpui-icon-name', 'svg-element') }
        default                        { return @() }
    }
}

function Get-IconFileViolations {
    param([string]$RelativePath, [string]$Text, [string[]]$Allowed)
    if ($Allowed -contains '*') { return @() }

    $rules = @(
        @{ Id = 'icon-constructor'; Pattern = '(?<![A-Za-z0-9_])Icon\s*::\s*(?:new|default|empty|from|build)\b' },
        @{ Id = 'extra-icon'; Pattern = '(?<![A-Za-z0-9_])ExtraIcon\b' },
        @{ Id = 'gpui-icon-name'; Pattern = '(?<![A-Za-z0-9_])(?:IconName|IconNamed)\b' },
        @{ Id = 'legacy-entry'; Pattern = '(?<![A-Za-z0-9_])(?:ui_icon|paste_icon|menu_new_file|menu_new_folder|app_icon_layers|LayeredIcon)\b|(?<![A-Za-z0-9_])(?:file_icons|file)\s*::\s*entry_icon\b' },
        @{ Id = 'legacy-assets-path'; Pattern = '(?<![A-Za-z0-9_])crate\s*::\s*(?:assets|icons)\b' },
        @{ Id = 'svg-element'; Pattern = '(?<![A-Za-z0-9_.])svg\s*\(\s*\)' }
    )
    $lines = $Text -split "`r?`n"
    $found = @()

    for ($index = 0; $index -lt $lines.Count; $index++) {
        $line = $lines[$index]
        if ($line -match '^\s*//') { continue }
        $code = $line -replace '\s//.*$', ''
        $code = $code -replace '/\*.*?\*/', ' '

        $rawSvg = ($code -match '(?i)r#*"\s*<svg\b') -or ($code -match 'include_(?:str|bytes)!\s*\([^)]*\.svg')
        if ($rawSvg -and ($Allowed -notcontains 'icon-raw-svg')) {
            $found += [pscustomobject]@{ Path = $RelativePath; Line = $index + 1; Rule = 'icon-raw-svg'; Snippet = $line.Trim() }
        }

        $code = $code -replace 'r#*".*?"#*', '""'
        $code = $code -replace '"(?:\\.|[^"\\])*"', '""'
        foreach ($rule in $rules) {
            if (($Allowed -contains $rule.Id) -or ($code -notmatch $rule.Pattern)) { continue }
            $snippet = $line.Trim()
            if ($snippet.Length -gt 110) { $snippet = $snippet.Substring(0, 107) + '...' }
            $found += [pscustomobject]@{ Path = $RelativePath; Line = $index + 1; Rule = $rule.Id; Snippet = $snippet }
        }
    }
    return $found
}

function Test-IconConstraints {
    $files = @()
    $app = Join-Path $IconRoot 'src/app.rs'
    if (Test-Path -LiteralPath $app -PathType Leaf) { $files += Get-Item -LiteralPath $app }
    $appDir = Join-Path $IconRoot 'src/app'
    if (Test-Path -LiteralPath $appDir -PathType Container) { $files += Get-ChildItem -LiteralPath $appDir -Recurse -File -Filter '*.rs' }
    $ui = Join-Path $IconRoot 'src/ui'
    if (Test-Path -LiteralPath $ui -PathType Container) { $files += Get-ChildItem -LiteralPath $ui -Recurse -File -Filter '*.rs' }

    $violations = @()
    $exempt = @()
    $checked = 0
    foreach ($file in @($files | Sort-Object FullName)) {
        $relative = $file.FullName.Substring($IconRoot.Length).TrimStart('\', '/') -replace '\\', '/'
        $allowed = @(Get-IconAllowedRules $relative)
        if ($allowed -contains '*') {
            $exempt += $relative
            continue
        }
        $checked++
        if ($allowed.Count -gt 0) { $exempt += "$relative ($($allowed -join ', '))" }
        $text = [System.IO.File]::ReadAllText($file.FullName)
        $violations += @(Get-IconFileViolations -RelativePath $relative -Text $text -Allowed $allowed)
    }

    $lines = @($violations | Sort-Object Path, Line, Rule | ForEach-Object {
        "{0}:{1}: [{2}] {3}" -f $_.Path, $_.Line, $_.Rule, $_.Snippet
    })
    if ($violations.Count -eq 0) {
        $lines += "ICON CONSTRAINTS: PASS ($checked files checked; exceptions: $($exempt -join '; '))"
    } else {
        $lines += "ICON CONSTRAINTS: FAIL ($($violations.Count) violation(s) in $checked files)"
    }
    return @{ Ok = ($violations.Count -eq 0); Lines = $lines }
}

function Test-IconSelfTest {
    $cases = @(
        @{ Name = 'unified API and prose'; Path = 'src/ui/page.rs'; Text = @'
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
// Icon::new(IconName::X) <svg xmlns="x"></svg>
let prose = "Icon::new ExtraIcon ui_icon( <svg xmlns=\"x\"></svg>";
let _ = render_icon(UiIcon::Close, IconSlot::Menu);
'@; Rules = @() },
        @{ Name = 'direct construction and legacy tokens'; Path = 'src/ui/page.rs'; Text = 'Icon::new(x); Icon::default(); IconName::X; ExtraIcon::Y;'; Rules = @('extra-icon', 'gpui-icon-name', 'icon-constructor') },
        @{ Name = 'legacy entries, internal file module and resource path'; Path = 'src/ui/remote/page.rs'; Text = 'ui_icon(x); paste_icon(1); menu_new_folder(true); app_icon_layers(); LayeredIcon; file_icons::entry_icon(k,n,16.); crate::ui::icons::file::entry_icon(k,n,16.); use crate::assets::web_icons;'; Rules = @('legacy-assets-path', 'legacy-entry') },
        @{ Name = 'raw svg and manual svg element'; Path = 'src/ui/remote/page.rs'; Text = 'let a = r#"<svg xmlns="http://x"></svg>"#; let b = include_str!("x.svg"); let c = svg().path("x");'; Rules = @('icon-raw-svg', 'svg-element') },
        @{ Name = 'icons/file exception'; Path = 'src/ui/icons/file.rs'; Text = 'let a = Icon::default().data(r#"<svg viewBox="0 0 24 24"></svg>"#); let b = ExtraIcon::X;'; Rules = @('extra-icon') },
        @{ Name = 'spinner exception'; Path = 'src/ui/components/spinner.rs'; Text = 'use gpui_kit::component::{IconName, IconNamed}; svg().path(IconName::LoaderCircle.path());'; Rules = @() },
        @{ Name = 'spinner exception narrow'; Path = 'src/ui/components/spinner.rs'; Text = 'let a = Icon::default(); let b = ExtraIcon::X;'; Rules = @('extra-icon', 'icon-constructor') },
        @{ Name = 'icons module boundary'; Path = 'src/ui/icons/mod.rs'; Text = 'let a = Icon::default().data(r#"<svg viewBox="0 0 24 24"></svg>"#); let b = IconName::X;'; Rules = @() }
    )
    $failed = @()
    for ($index = 0; $index -lt $cases.Count; $index++) {
        $case = $cases[$index]
        $allowed = @(Get-IconAllowedRules $case.Path)
        $got = @(Get-IconFileViolations -RelativePath $case.Path -Text $case.Text -Allowed $allowed | ForEach-Object { $_.Rule } | Sort-Object -Unique)
        $want = @($case.Rules | Sort-Object -Unique)
        if (($got -join ',') -ne ($want -join ',')) {
            $failed += "#$($index + 1) $($case.Name): want [$($want -join ', ')] got [$($got -join ', ')]"
        }
    }
    if ($failed.Count -gt 0) {
        return @{ Ok = $false; Lines = @("ICON CONSTRAINT SELF-TEST: FAIL ($($failed -join '; '))") }
    }
    return @{ Ok = $true; Lines = @("ICON CONSTRAINT SELF-TEST: PASS ($($cases.Count) cases)") }
}

if ($MyInvocation.InvocationName -ne '.') {
    $result = if ($SelfTest) { Test-IconSelfTest } else { Test-IconConstraints }
    $result.Lines | Write-Output
    if ($result.Ok) { exit 0 } else { exit 1 }
}
