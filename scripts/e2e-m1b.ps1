#Requires -Version 5.1
<#
.SYNOPSIS
  End-to-end automation and screenshots for M1b (connection-loop UI).

.DESCRIPTION
  Launches target\release\RFM.exe with automation-only options
  (--data-dir, --memory-credentials, --automation-scenario) and drives the
  real UI with synthetic mouse/keyboard input (SendInput), capturing DPI-aware
  screenshots of the client area (scaled to the 1120x720 design size).

  Only RFC 5737 demo data is used (192.0.2.x, linux-lab, gpu-server, lab-nas,
  user, 127.0.0.1:1 for the refused connection). No real hosts, user names,
  passwords or keys appear anywhere; saved secrets go to the in-memory
  credential store, never to the Windows Credential Manager or to disk.

  Part A (screenshots, no network):
    * 01-home.png              three demo profiles (last-used local times)
    * 01-home-context-menu.png card context menu (right-click)
    * 05e-connect-existing.png  home "连接" without a saved secret -> prefilled dialog
    * 01-home-delete-confirm.png profile delete confirmation; cancel keeps it
    * 02-home-empty.png        empty state
    * 05a-connect-password.png      --automation-scenario dialog-password
    * 05b-connect-privatekey.png    --automation-scenario dialog-privatekey
    * 05c-connect-validation.png    --automation-scenario dialog-errors
    * 06-hostkey-confirm.png        --automation-scenario hostkey-unknown
    * 06b-hostkey-changed.png       --automation-scenario hostkey-changed
    * 11-toasts.png                 --automation-scenario toasts
    * 02-remote-view-shell.png      --automation-scenario connected

  Part B (real flow against the M1a engine, no SSH server):
    * empty state -> 新建连接 -> 保存并连接 with empty fields: in-place
      validation errors, profiles.json not written (05c-connect-validation-real.png)
    * Esc closes the dialog; reopen; fill 名称/主机 127.0.0.1/端口 1/用户名/密码
      with 记住密码 kept checked -> 保存并连接 -> real connection refused:
      error stays in the dialog, every input preserved (05d-connect-error.png);
      profiles.json contains the profile and NOT the password
    * Esc closes the dialog; home "连接" now uses the saved (in-memory)
      credential directly -> error toast on home (01-home-connect-error-toast.png)
    * context menu -> 删除连接 -> 删除: profile removed, empty state returns
      (01-home-after-delete.png)

  Part C (home "连接" on private-key profiles without a saved passphrase):
    * unencrypted demo key -> connects directly without a dialog; 127.0.0.1:1
      is refused -> error toast on the (undimmed) home view
      (01-home-pk-connect-error-toast.png; engine log kind=connection_refused)
    * encrypted demo key -> direct attempt logs private_key_passphrase_required
      and the prefilled dialog opens with the error banner
      (05f-privatekey-passphrase-fallback.png; dimmed overlay); typing the
      passphrase and pressing Enter retries through the dialog path
      (05g-privatekey-passphrase-error.png; connection refused in the dialog)
    Demo keys are generated on the fly into the temporary data dir with
    ssh-keygen (never real keys, never written to the repository).

.NOTES
  Run with Windows PowerShell 5.1 (powershell.exe) or PowerShell 7.
  Requires an interactive desktop session (SendInput / cursor / foreground).
  Temporary data directories live under %TEMP% and are removed afterwards.

.EXAMPLE
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/e2e-m1b.ps1
#>
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\target\release\RFM.exe'),
    [string]$OutDir = (Join-Path $PSScriptRoot '..\docs\screenshots\m1b'),
    [switch]$SkipScenarios,
    [switch]$SkipFlow,
    [switch]$KeepTemp,
    [int]$ExitAfterMs = 240000
)

$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Exe)) {
    throw "Executable not found: $Exe (build with: cargo build --release --locked)"
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if (-not (Test-Path -LiteralPath $OutDir)) {
    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
}
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$rfmCode = @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class RfmM1b {
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hWnd, ref POINT lpPoint);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, UIntPtr dwExtraInfo);
    [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
    [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);
    [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }

    const uint WM_CLOSE = 0x0010;
    const uint INPUT_KEYBOARD = 1;
    const uint KEYEVENTF_KEYUP = 0x0002;
    const uint KEYEVENTF_UNICODE = 0x0004;

    [StructLayout(LayoutKind.Sequential)]
    public struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    public struct MOUSEINPUT { public int dx; public int dy; public uint mouseData; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
    [StructLayout(LayoutKind.Explicit)]
    public struct INPUTUNION { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
    [StructLayout(LayoutKind.Sequential)]
    public struct INPUT { public uint type; public INPUTUNION U; }

    static RfmM1b() {
        try { SetProcessDPIAware(); } catch { }
    }

    public static void Sleep(int ms) { Thread.Sleep(ms); }

    public static bool Activate(IntPtr hWnd) {
        SetWindowPos(hWnd, new IntPtr(-1), 0, 0, 0, 0, 0x0003); // HWND_TOPMOST, NOSIZE|NOMOVE|SHOWWINDOW
        ShowWindow(hWnd, 9); // SW_RESTORE
        IntPtr fg = GetForegroundWindow();
        uint pidA, pidB;
        uint fgThread = GetWindowThreadProcessId(fg, out pidA);
        uint targetThread = GetWindowThreadProcessId(hWnd, out pidB);
        uint cur = GetCurrentThreadId();
        AttachThreadInput(cur, fgThread, true);
        AttachThreadInput(cur, targetThread, true);
        keybd_event(0x12, 0, 0, UIntPtr.Zero);
        keybd_event(0x12, 0, 2, UIntPtr.Zero);
        BringWindowToTop(hWnd);
        SetForegroundWindow(hWnd);
        AttachThreadInput(cur, targetThread, false);
        AttachThreadInput(cur, fgThread, false);
        Sleep(150);
        return GetForegroundWindow() == hWnd;
    }

    // Screen point (physical pixels) for a logical point inside the client area.
    static int[] ClientToScreenPoint(IntPtr hWnd, int logicalX, int logicalY) {
        POINT p = new POINT();
        p.X = 0; p.Y = 0;
        ClientToScreen(hWnd, ref p);
        double scale = GetDpiForWindow(hWnd) / 96.0;
        int x = p.X + (int)Math.Round(logicalX * scale);
        int y = p.Y + (int)Math.Round(logicalY * scale);
        return new int[] { x, y };
    }

    public static string WindowInfo(IntPtr hWnd) {
        if (hWnd == IntPtr.Zero) return "hwnd=0";
        RECT r; GetWindowRect(hWnd, out r);
        RECT c; GetClientRect(hWnd, out c);
        POINT p = new POINT(); ClientToScreen(hWnd, ref p);
        return String.Format("hwnd=0x{0:X} rect=({1},{2})-({3},{4}) client={5}x{6} clientOrigin=({7},{8}) dpi={9}",
            hWnd.ToInt64(), r.Left, r.Top, r.Right, r.Bottom, c.Right - c.Left, c.Bottom - c.Top, p.X, p.Y, GetDpiForWindow(hWnd));
    }

    static void MouseClickAt(int x, int y, bool right, int count) {
        SetCursorPos(x, y);
        Sleep(70);
        uint down = right ? 0x0008u : 0x0002u;
        uint up = right ? 0x0010u : 0x0004u;
        for (int i = 0; i < count; i++) {
            mouse_event(down, 0, 0, 0, UIntPtr.Zero);
            Sleep(35);
            mouse_event(up, 0, 0, 0, UIntPtr.Zero);
            if (i + 1 < count) Sleep(55);
        }
        Sleep(140);
    }

    // Left click at a logical client coordinate.
    public static int ClickClient(IntPtr hWnd, int logicalX, int logicalY) {
        int[] s = ClientToScreenPoint(hWnd, logicalX, logicalY);
        MouseClickAt(s[0], s[1], false, 1);
        return s[0] * 10000 + (s[1] % 10000);
    }

    // Right click at a logical client coordinate.
    public static void RightClickClient(IntPtr hWnd, int logicalX, int logicalY) {
        int[] s = ClientToScreenPoint(hWnd, logicalX, logicalY);
        MouseClickAt(s[0], s[1], true, 1);
    }

    // Double click at a logical client coordinate (click_count = 2).
    public static void DoubleClickClient(IntPtr hWnd, int logicalX, int logicalY) {
        int[] s = ClientToScreenPoint(hWnd, logicalX, logicalY);
        MouseClickAt(s[0], s[1], false, 2);
    }

    public static void SendUnicode(string text) {
        int size = Marshal.SizeOf(typeof(INPUT));
        foreach (char ch in text) {
            INPUT[] inputs = new INPUT[2];
            inputs[0].type = INPUT_KEYBOARD;
            inputs[0].U.ki.wVk = 0;
            inputs[0].U.ki.wScan = ch;
            inputs[0].U.ki.dwFlags = KEYEVENTF_UNICODE;
            inputs[1] = inputs[0];
            inputs[1].U.ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
            SendInput(2, inputs, size);
            Thread.Sleep(18);
        }
    }

    static void Tap(byte vk) {
        INPUT[] inputs = new INPUT[2];
        inputs[0].type = INPUT_KEYBOARD;
        inputs[0].U.ki.wVk = vk;
        inputs[1] = inputs[0];
        inputs[1].U.ki.dwFlags = KEYEVENTF_KEYUP;
        SendInput(2, inputs, Marshal.SizeOf(typeof(INPUT)));
        Thread.Sleep(35);
    }

    public static void SendEnter() { Tap(0x0D); }
    public static void SendEscape() { Tap(0x1B); }
    public static void SendEnd() { Tap(0x23); }
    public static void SendBackspace() { Tap(0x08); }

    public static void CloseWindow(IntPtr hWnd) {
        PostMessage(hWnd, WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
    }

    // Captures the client area and scales it to the logical 1120x720 frame.
    public static string ScreenshotClient(IntPtr hWnd, string path, int logicalW, int logicalH) {
        RECT rc; GetClientRect(hWnd, out rc);
        POINT tl = new POINT(); tl.X = 0; tl.Y = 0;
        ClientToScreen(hWnd, ref tl);
        int w = rc.Right - rc.Left, h = rc.Bottom - rc.Top;
        if (w <= 0 || h <= 0) return "invalid_client_rect";
        using (var bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb)) {
            using (var g = Graphics.FromImage(bmp)) {
                g.CopyFromScreen(tl.X, tl.Y, 0, 0, new Size(w, h), CopyPixelOperation.SourceCopy);
            }
            if (w != logicalW || h != logicalH) {
                using (var scaled = new Bitmap(logicalW, logicalH, PixelFormat.Format32bppArgb)) {
                    using (var g2 = Graphics.FromImage(scaled)) {
                        g2.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
                        g2.PixelOffsetMode = System.Drawing.Drawing2D.PixelOffsetMode.HighQuality;
                        g2.DrawImage(bmp, 0, 0, logicalW, logicalH);
                    }
                    scaled.Save(path, ImageFormat.Png);
                }
            } else {
                bmp.Save(path, ImageFormat.Png);
            }
        }
        return w + "x" + h;
    }
}
'@
# Windows PowerShell 5.1 needs an explicit System.Drawing reference for
# System.Drawing.Imaging; PowerShell 7 resolves it from the loaded assembly.
if ($PSVersionTable.PSVersion.Major -lt 6) {
    Add-Type -TypeDefinition $rfmCode -ReferencedAssemblies 'System.Drawing'
} else {
    Add-Type -TypeDefinition $rfmCode
}

$script:checks = New-Object System.Collections.Generic.List[object]
$script:runRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("rfm-m1b-e2e-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force -Path $script:runRoot | Out-Null

function Add-Check {
    param([string]$Name, [bool]$Ok, [string]$Detail = '')
    $script:checks.Add([pscustomobject]@{ Name = $Name; Ok = $Ok; Detail = $Detail }) | Out-Null
    $flag = if ($Ok) { 'PASS' } else { 'FAIL' }
    Write-Host ("CHECK {0} {1} {2}" -f $flag, $Name, $Detail)
}

function New-DataDir {
    param([string]$Name)
    $dir = Join-Path $script:runRoot $Name
    if (Test-Path -LiteralPath $dir) { Remove-Item -Recurse -Force -LiteralPath $dir }
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    return $dir
}

function Write-DemoProfiles {
    param([string]$Dir)
    # RFC 5737 documentation addresses only; no real hosts or secrets.
    $profiles = @{
        version = 1
        profiles = @(
            @{
                id = '00000000-0000-4000-8000-000000000001'
                name = 'linux-lab'
                host = '192.0.2.10'
                port = 22
                username = 'user'
                auth = @{ method = 'password' }
                remember_password = $false
                remember_passphrase = $false
                last_used_at = '2026-12-23T06:02:00Z'
            },
            @{
                id = '00000000-0000-4000-8000-000000000002'
                name = 'gpu-server'
                host = '192.0.2.11'
                port = 22
                username = 'user'
                auth = @{ method = 'password' }
                remember_password = $false
                remember_passphrase = $false
            },
            @{
                id = '00000000-0000-4000-8000-000000000003'
                name = 'lab-nas'
                host = '192.0.2.12'
                port = 22
                username = 'research'
                auth = @{ method = 'private_key'; key_path = 'C:\Users\user\.ssh\id_ed25519' }
                remember_password = $false
                remember_passphrase = $false
                last_used_at = '2026-12-20T01:15:00Z'
            }
        )
    }
    $json = $profiles | ConvertTo-Json -Depth 8
    [System.IO.File]::WriteAllText((Join-Path $Dir 'profiles.json'), $json, (New-Object System.Text.UTF8Encoding($false)))
}

function Read-Profiles {
    param([string]$Dir)
    $path = Join-Path $Dir 'profiles.json'
    if (-not (Test-Path -LiteralPath $path)) { return @() }
    $raw = [System.IO.File]::ReadAllText($path)
    if ([string]::IsNullOrWhiteSpace($raw)) { return @() }
    $doc = $raw | ConvertFrom-Json
    if ($null -eq $doc.profiles) { return @() }
    return @($doc.profiles)
}

function Write-DemoPrivateKeyProfile {
    param([string]$Dir, [string]$KeyPath)
    # One private-key profile pointed at loopback port 1 (never a real host).
    $profiles = @{
        version = 1
        profiles = @(
            @{
                id = '00000000-0000-4000-8000-0000000000c1'
                name = 'pk-demo'
                host = '127.0.0.1'
                port = 1
                username = 'demo'
                auth = @{ method = 'private_key'; key_path = $KeyPath }
                remember_password = $false
                remember_passphrase = $false
            }
        )
    }
    $json = $profiles | ConvertTo-Json -Depth 8
    [System.IO.File]::WriteAllText((Join-Path $Dir 'profiles.json'), $json, (New-Object System.Text.UTF8Encoding($false)))
}

# Generates a throwaway demo key with ssh-keygen (empty passphrase = unencrypted).
# Raw command line so an empty -N "" survives Windows PowerShell 5.1 quoting.
function New-DemoKey {
    param([string]$Keygen, [string]$Path, [string]$Passphrase)
    if (Test-Path -LiteralPath $Path) { Remove-Item -Force -LiteralPath $Path }
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Keygen
    $psi.Arguments = '-q -t ed25519 -N "' + $Passphrase + '" -f "' + $Path + '" -C rfm-e2e-demo'
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $proc = [System.Diagnostics.Process]::Start($psi)
    $proc.WaitForExit(15000) | Out-Null
    return ((Test-Path -LiteralPath $Path) -and ($proc.ExitCode -eq 0))
}

# Red channel of one pixel in a 1120x720 client screenshot (for the modal
# overlay check: 255 = plain home background, ~204 = dimmed by a modal).
function Get-PixelRed {
    param([string]$Path, [int]$X, [int]$Y)
    $bmp = [System.Drawing.Bitmap]::FromFile($Path)
    try {
        return [int]$bmp.GetPixel($X, $Y).R
    } finally {
        $bmp.Dispose()
    }
}

function Wait-MainWindow {
    param($Process, [int]$TimeoutMs)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        if ($Process.HasExited) { return [IntPtr]::Zero }
        $Process.Refresh()
        if ($Process.MainWindowHandle -ne [IntPtr]::Zero) { return $Process.MainWindowHandle }
        Start-Sleep -Milliseconds 15
    }
    return [IntPtr]::Zero
}

function Start-Rfm {
    param([string]$DataDir, [string[]]$ExtraArgs = @())
    $stdout = Join-Path $DataDir 'stdout.log'
    $stderr = Join-Path $DataDir 'stderr.log'
    $argList = @('--exit-after-ms', "$ExitAfterMs", '--data-dir', "`"$DataDir`"", '--memory-credentials') + $ExtraArgs
    $proc = Start-Process -FilePath $Exe -ArgumentList ($argList -join ' ') -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
    $hwnd = Wait-MainWindow $proc 15000
    if ($hwnd -eq [IntPtr]::Zero) {
        try { if (-not $proc.HasExited) { $proc.Kill() } } catch { }
        throw "Main window not found (data dir $DataDir)"
    }
    Write-Host ("WINDOW " + [RfmM1b]::WindowInfo($hwnd))
    [RfmM1b]::Activate($hwnd) | Out-Null
    Start-Sleep -Milliseconds 450
    return @{ Proc = $proc; Hwnd = $hwnd; DataDir = $DataDir }
}

function Stop-Rfm {
    param($App)
    if ($null -eq $App) { return }
    $proc = $App.Proc
    try { $proc.Refresh() } catch { }
    if (-not $proc.HasExited) {
        [RfmM1b]::CloseWindow($App.Hwnd)
        if (-not $proc.WaitForExit(6000)) {
            try { $proc.Kill() } catch { }
            Write-Host ("WARN process did not exit after WM_CLOSE; killed pid=" + $proc.Id)
        }
    }
}

function Save-Shot {
    param([IntPtr]$Hwnd, [string]$FileName)
    $path = Join-Path $OutDir $FileName
    if (Test-Path -LiteralPath $path) { Remove-Item -Force -LiteralPath $path }
    $dims = [RfmM1b]::ScreenshotClient($Hwnd, $path, 1120, 720)
    $ok = (Test-Path -LiteralPath $path) -and ((Get-Item -LiteralPath $path).Length -gt 8000)
    Add-Check ("shot_" + $FileName) $ok ("captured " + $dims + " -> " + $path)
    return $path
}

function Tap-Text {
    param([IntPtr]$Hwnd, [int]$X, [int]$Y, [string]$Text)
    [RfmM1b]::ClickClient($Hwnd, $X, $Y) | Out-Null
    Start-Sleep -Milliseconds 140
    [RfmM1b]::SendUnicode($Text)
    Start-Sleep -Milliseconds 160
}

$app = $null
try {
    Write-Output ("RUN_DIR " + $script:runRoot)
    Write-Output ("EXE " + $Exe)
    Write-Output ("OUT_DIR " + $OutDir)

    # ------------------------------------------------------------------
    # Part A: home, context menu, delete confirmation, empty state
    # ------------------------------------------------------------------
    if (-not $SkipScenarios) {
        $homeDir = New-DataDir 'home'
        Write-DemoProfiles $homeDir
        $app = Start-Rfm $homeDir
        [RfmM1b]::Activate($app.Hwnd) | Out-Null
        Start-Sleep -Milliseconds 500
        # Warm-up click on the empty page area (the first click after launch
        # may be consumed by the Windows foreground lock).
        [RfmM1b]::ClickClient($app.Hwnd, 80, 640) | Out-Null
        Start-Sleep -Milliseconds 250
        Save-Shot $app.Hwnd '01-home.png' | Out-Null

        # Right-click the first card -> context menu.
        [RfmM1b]::RightClickClient($app.Hwnd, 600, 243)
        Start-Sleep -Milliseconds 400
        Save-Shot $app.Hwnd '01-home-context-menu.png' | Out-Null
        # Menu geometry for a click at (600,243): card at x 600..800, y 243..392;
        # 删除连接 row at y 354..386.
        [RfmM1b]::SendEscape()
        Start-Sleep -Milliseconds 350

        # Home "连接" on a profile without a saved secret -> prefilled dialog
        # (title 连接到 linux-lab); Esc closes it again.
        [RfmM1b]::ClickClient($app.Hwnd, 796, 243) | Out-Null
        Start-Sleep -Milliseconds 550
        Save-Shot $app.Hwnd '05e-connect-existing.png' | Out-Null
        [RfmM1b]::SendEscape()
        Start-Sleep -Milliseconds 400

        # Menu -> 删除连接 -> confirmation modal (screenshot), then 取消.
        [RfmM1b]::RightClickClient($app.Hwnd, 600, 243)
        Start-Sleep -Milliseconds 400
        [RfmM1b]::ClickClient($app.Hwnd, 700, 370) | Out-Null
        Start-Sleep -Milliseconds 450
        Save-Shot $app.Hwnd '01-home-delete-confirm.png' | Out-Null
        # Modal 560 wide, ~248 high, centred: 取消 at (682, 442).
        [RfmM1b]::ClickClient($app.Hwnd, 682, 442) | Out-Null
        Start-Sleep -Milliseconds 450
        $afterCancel = @(Read-Profiles $homeDir)
        Add-Check 'delete_cancel_keeps_profile' ($afterCancel.Count -eq 3) ("profiles=" + $afterCancel.Count)
        Stop-Rfm $app
        $app = $null

        # Empty state.
        $emptyDir = New-DataDir 'empty'
        $app = Start-Rfm $emptyDir
        [RfmM1b]::Activate($app.Hwnd) | Out-Null
        Start-Sleep -Milliseconds 450
        [RfmM1b]::ClickClient($app.Hwnd, 80, 640) | Out-Null
        Start-Sleep -Milliseconds 250
        Save-Shot $app.Hwnd '02-home-empty.png' | Out-Null
        Stop-Rfm $app
        $app = $null

        # Built-in automation scenarios (same handlers, demo data only).
        $scenarios = @(
            @{ Name = 'dialog-password';   Shot = '05a-connect-password.png' },
            @{ Name = 'dialog-privatekey'; Shot = '05b-connect-privatekey.png' },
            @{ Name = 'dialog-errors';     Shot = '05c-connect-validation.png' },
            @{ Name = 'hostkey-unknown';   Shot = '06-hostkey-confirm.png' },
            @{ Name = 'hostkey-changed';   Shot = '06b-hostkey-changed.png' },
            @{ Name = 'toasts';            Shot = '11-toasts.png' },
            @{ Name = 'connected';         Shot = '02-remote-view-shell.png' }
        )
        foreach ($s in $scenarios) {
            $dir = New-DataDir ('scn-' + $s.Name)
            $app = Start-Rfm $dir @('--automation-scenario', $s.Name)
            [RfmM1b]::Activate($app.Hwnd) | Out-Null
            Start-Sleep -Milliseconds 650
            Save-Shot $app.Hwnd $s.Shot | Out-Null
            Stop-Rfm $app
            $app = $null
        }
    }

    # ------------------------------------------------------------------
    # Part B: real connection flow against the M1a engine
    # ------------------------------------------------------------------
    if (-not $SkipFlow) {
        $dir = New-DataDir 'flow'
        $app = Start-Rfm $dir
        [RfmM1b]::Activate($app.Hwnd) | Out-Null
        Start-Sleep -Milliseconds 500
        [RfmM1b]::ClickClient($app.Hwnd, 80, 640) | Out-Null
        Start-Sleep -Milliseconds 250

        # 1) Empty state -> 新建连接 (centred button at ~(560, 458)).
        [RfmM1b]::ClickClient($app.Hwnd, 560, 458) | Out-Null
        Start-Sleep -Milliseconds 550

        # 2) 保存并连接 with empty fields: in-place validation errors, no write.
        [RfmM1b]::ClickClient($app.Hwnd, 753, 568) | Out-Null
        Start-Sleep -Milliseconds 550
        Save-Shot $app.Hwnd '05c-connect-validation-real.png' | Out-Null
        $profiles = @(Read-Profiles $dir)
        Add-Check 'validation_does_not_save' ($profiles.Count -eq 0) ("profiles=" + $profiles.Count)

        # 3) Esc closes the dialog.
        [RfmM1b]::SendEscape()
        Start-Sleep -Milliseconds 450

        # 4) Reopen: dialog back at its 560x500 position (top-left 280,110).
        [RfmM1b]::ClickClient($app.Hwnd, 560, 458) | Out-Null
        Start-Sleep -Milliseconds 550
        # 名称 (y 204), 主机 (y 268), 端口 (x 750), 用户名 (y 332), 密码 (y 454).
        Tap-Text $app.Hwnd 400 204 'lab-flow'
        Tap-Text $app.Hwnd 400 268 '127.0.0.1'
        [RfmM1b]::ClickClient($app.Hwnd, 750, 268) | Out-Null
        Start-Sleep -Milliseconds 140
        [RfmM1b]::SendEnd()
        [RfmM1b]::SendBackspace()
        [RfmM1b]::SendBackspace()
        [RfmM1b]::SendUnicode('1')
        Start-Sleep -Milliseconds 160
        Tap-Text $app.Hwnd 400 332 'user'
        Tap-Text $app.Hwnd 400 454 'demo-secret'
        Start-Sleep -Milliseconds 200

        # 5) 保存并连接: real connect to 127.0.0.1:1 is refused; the error stays
        #    in the dialog and the inputs are preserved.
        [RfmM1b]::ClickClient($app.Hwnd, 753, 568) | Out-Null
        # Loopback connection refused takes ~2 s on Windows (SYN retries), so
        # wait long enough for the ConnectFailed event to reach the dialog.
        Start-Sleep -Milliseconds 4200
        Save-Shot $app.Hwnd '05d-connect-error.png' | Out-Null
        $raw = ''
        $profilePath = Join-Path $dir 'profiles.json'
        if (Test-Path -LiteralPath $profilePath) { $raw = [System.IO.File]::ReadAllText($profilePath) }
        $profiles = @(Read-Profiles $dir)
        $saved = ($profiles.Count -eq 1) -and ($profiles[0].name -eq 'lab-flow') -and ($profiles[0].host -eq '127.0.0.1') -and ([int]$profiles[0].port -eq 1) -and ($profiles[0].username -eq 'user')
        Add-Check 'profile_saved_from_dialog' $saved ("profiles=" + $profiles.Count + " raw_len=" + $raw.Length)
        Add-Check 'password_not_written_to_profiles_json' ($raw -notmatch 'demo-secret') 'profiles.json must never contain secrets'
        $logPath = Join-Path $dir 'logs\app.log'
        $logText = ''
        if (Test-Path -LiteralPath $logPath) { $logText = [System.IO.File]::ReadAllText($logPath) }
        Add-Check 'engine_logged_attempt' (($logText.Length -gt 0) -and ($logText -notmatch 'demo-secret')) ("log_len=" + $logText.Length)

        # 6) Esc closes the dialog; the home list now has the saved profile.
        [RfmM1b]::SendEscape()
        Start-Sleep -Milliseconds 500

        # 7) Home "连接" (first card, button at (796, 243)): the saved in-memory
        #    credential is used directly -> connection refused -> error toast.
        [RfmM1b]::ClickClient($app.Hwnd, 796, 243) | Out-Null
        Start-Sleep -Milliseconds 4200
        Save-Shot $app.Hwnd '01-home-connect-error-toast.png' | Out-Null
        $profiles = @(Read-Profiles $dir)
        Add-Check 'failed_connect_keeps_last_used_empty' (($profiles.Count -eq 1) -and ($null -eq $profiles[0].last_used_at)) 'last_used_at stays empty after a failed connect'

        # 8) Context menu -> 删除连接 -> 删除: profile removed, empty state back.
        [RfmM1b]::RightClickClient($app.Hwnd, 600, 243)
        Start-Sleep -Milliseconds 400
        [RfmM1b]::ClickClient($app.Hwnd, 700, 370) | Out-Null
        Start-Sleep -Milliseconds 450
        [RfmM1b]::ClickClient($app.Hwnd, 774, 442) | Out-Null
        Start-Sleep -Milliseconds 700
        Save-Shot $app.Hwnd '01-home-after-delete.png' | Out-Null
        $profiles = @(Read-Profiles $dir)
        Add-Check 'delete_removes_profile' ($profiles.Count -eq 0) ("profiles=" + $profiles.Count)
        Stop-Rfm $app
        $app = $null
    }

    # ------------------------------------------------------------------
    # Part C: home "连接" on private-key profiles without a saved passphrase
    # ------------------------------------------------------------------
    if (-not $SkipFlow) {
        $keygen = $null
        $cmd = Get-Command ssh-keygen.exe -ErrorAction SilentlyContinue
        if ($null -ne $cmd) { $keygen = $cmd.Source }
        if ($null -eq $keygen) {
            $candidate = Join-Path $env:SystemRoot 'System32\OpenSSH\ssh-keygen.exe'
            if (Test-Path -LiteralPath $candidate) { $keygen = $candidate }
        }
        $missingKey = 'C:\Users\demo\.ssh\rfm-e2e-missing-key'

        # C1) Unencrypted private key, no saved passphrase: home "连接" must
        #     NOT open a dialog; it starts the connection directly and the
        #     refusal (127.0.0.1:1) surfaces as an error toast on home.
        $pkDir = New-DataDir 'pk-home'
        $plainKey = $missingKey
        $expectKind = 'private_key_not_found'
        if ($null -ne $keygen) {
            $plainKey = Join-Path $pkDir 'demo_id_ed25519'
            if (New-DemoKey $keygen $plainKey '') {
                $expectKind = 'connection_refused'
            } else {
                Write-Host 'WARN ssh-keygen failed; falling back to a missing key path'
                $plainKey = $missingKey
            }
        } else {
            Write-Host 'WARN ssh-keygen not found; falling back to a missing key path'
        }
        Write-DemoPrivateKeyProfile $pkDir $plainKey
        $app = Start-Rfm $pkDir
        [RfmM1b]::Activate($app.Hwnd) | Out-Null
        Start-Sleep -Milliseconds 500
        [RfmM1b]::ClickClient($app.Hwnd, 80, 640) | Out-Null
        Start-Sleep -Milliseconds 250
        [RfmM1b]::ClickClient($app.Hwnd, 796, 243) | Out-Null
        Start-Sleep -Milliseconds 4200
        $pkShot = Save-Shot $app.Hwnd '01-home-pk-connect-error-toast.png'
        $pkLog = ''
        $pkLogPath = Join-Path $pkDir 'logs\app.log'
        if (Test-Path -LiteralPath $pkLogPath) { $pkLog = [System.IO.File]::ReadAllText($pkLogPath) }
        Add-Check 'pk_home_connect_attempt_started_directly' (($pkLog -match 'event=failed host=127\.0\.0\.1:1') -and ($pkLog -match ('kind=' + $expectKind))) ("expect kind=" + $expectKind)
        $pkRed = Get-PixelRed $pkShot 10 400
        Add-Check 'pk_home_connect_keeps_home_without_dialog' ($pkRed -ge 250) ("pixel(10,400).R=" + $pkRed + " (255 = undimmed home, ~204 = modal overlay)")
        $pkProfiles = @(Read-Profiles $pkDir)
        Add-Check 'pk_home_connect_failure_keeps_last_used_empty' (($pkProfiles.Count -eq 1) -and ($null -eq $pkProfiles[0].last_used_at)) 'last_used_at stays empty after a failed connect'
        Stop-Rfm $app
        $app = $null

        # C2) Encrypted private key, no saved passphrase: the direct attempt
        #     fails with private_key_passphrase_required and the prefilled
        #     dialog opens automatically with the error banner (dimmed home).
        if ($null -ne $keygen) {
            $encDir = New-DataDir 'pk-encrypted'
            $encKey = Join-Path $encDir 'demo_id_ed25519_enc'
            if (New-DemoKey $keygen $encKey 'demo-pass') {
                Write-DemoPrivateKeyProfile $encDir $encKey
                $app = Start-Rfm $encDir
                [RfmM1b]::Activate($app.Hwnd) | Out-Null
                Start-Sleep -Milliseconds 500
                [RfmM1b]::ClickClient($app.Hwnd, 80, 640) | Out-Null
                Start-Sleep -Milliseconds 250
                [RfmM1b]::ClickClient($app.Hwnd, 796, 243) | Out-Null
                Start-Sleep -Milliseconds 1800
                $encShot = Save-Shot $app.Hwnd '05f-privatekey-passphrase-fallback.png'
                $encLog = ''
                $encLogPath = Join-Path $encDir 'logs\app.log'
                if (Test-Path -LiteralPath $encLogPath) { $encLog = [System.IO.File]::ReadAllText($encLogPath) }
                Add-Check 'pk_encrypted_home_attempt_started_directly' ($encLog -match 'kind=private_key_passphrase_required') 'engine logged kind=private_key_passphrase_required'
                $encRed = Get-PixelRed $encShot 10 400
                Add-Check 'pk_encrypted_fallback_opens_dialog' ($encRed -lt 230) ("pixel(10,400).R=" + $encRed + " (~204 = dialog overlay shown)")

                # The passphrase field is focused: type the demo passphrase and
                # submit with Enter. The dialog path retries with the typed
                # passphrase and the loopback refusal stays in the dialog.
                [RfmM1b]::SendUnicode('demo-pass')
                Start-Sleep -Milliseconds 250
                [RfmM1b]::SendEnter()
                Start-Sleep -Milliseconds 4200
                Save-Shot $app.Hwnd '05g-privatekey-passphrase-error.png' | Out-Null
                $encLog2 = ''
                if (Test-Path -LiteralPath $encLogPath) { $encLog2 = [System.IO.File]::ReadAllText($encLogPath) }
                $encFails = [regex]::Matches($encLog2, 'event=failed host=127\.0\.0\.1:1').Count
                Add-Check 'pk_encrypted_passphrase_submit_reaches_engine' (($encFails -eq 2) -and ($encLog2 -match 'kind=connection_refused')) ("engine failed events=" + $encFails + " (passphrase_required + connection_refused)")
                [RfmM1b]::SendEscape()
                Start-Sleep -Milliseconds 400
                Stop-Rfm $app
                $app = $null
            } else {
                Write-Host 'WARN ssh-keygen failed to create the encrypted demo key; C2 skipped'
            }
        } else {
            Write-Host 'SKIP C2: ssh-keygen not available'
        }
    }
}
finally {
    if ($null -ne $app) { Stop-Rfm $app }
    if ((-not $KeepTemp) -and (Test-Path -LiteralPath $script:runRoot)) {
        try { Remove-Item -Recurse -Force -LiteralPath $script:runRoot } catch { Write-Host ("WARN could not remove temp dir: " + $_.Exception.Message) }
    } elseif ($KeepTemp) {
        Write-Host ("KEPT_TEMP " + $script:runRoot)
    }
}

$failed = @($script:checks | Where-Object { -not $_.Ok })
Write-Output ("SUMMARY total={0} passed={1} failed={2}" -f $script:checks.Count, ($script:checks.Count - $failed.Count), $failed.Count)
if ($failed.Count -gt 0) {
    Write-Output "FAILED CHECKS:"
    $failed | ForEach-Object { Write-Output ("  - {0}: {1}" -f $_.Name, $_.Detail) }
    exit 1
}
exit 0
