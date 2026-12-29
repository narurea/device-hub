# 閉じて (トレイへ) → 開く、を本物の exe で行い、メモリと画面を確かめる (Windows のみ)。
#   ./scripts/check-tray.ps1 -Exe target/release/device-hub.exe -Out shots
# GPU の欄はタスクマネージャーの「GPU メモリ」と同じ計測値 (性能カウンター GPU Process Memory)。
# 画面を撮って比べるので、実行中は触らないこと。失敗したら終了コード 1。
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Out = 'tray-check',
    [string]$Name = 'app'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class W {
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    public delegate bool P(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumWindows(P p, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    public static IntPtr Find(uint pid, string title) {
        IntPtr hit = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            var s = new System.Text.StringBuilder(128); GetWindowText(h, s, 128);
            if (p == pid && s.ToString() == title) { hit = h; return false; }
            return true;
        }, IntPtr.Zero);
        return hit;
    }
}
'@
[void][W]::SetProcessDPIAware()
New-Item -ItemType Directory -Force $Out | Out-Null
$zero = [IntPtr]::Zero
$bad = 0

function Wait-For([scriptblock]$cond, [int]$ms = 15000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $ms) {
        $v = & $cond
        if ($v) { return $v }
        Start-Sleep -Milliseconds 10
    }
    throw "timeout: $cond"
}
function Shot([string]$file) {
    $r = New-Object W+R
    [void][W]::GetWindowRect($script:win, [ref]$r)
    $x = [Math]::Max($r.L, 0) + 12; $y = [Math]::Max($r.T, 0) + 12
    $b = New-Object Drawing.Bitmap 760, 560
    $g = [Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($x, $y, 0, 0, $b.Size)
    $g.Dispose()
    if ($file) { $b.Save((Join-Path (Resolve-Path $Out) "$Name-$file.png")) }
    return $b
}
# 違う画素の割合 (4px ごと)。温度などの動く数字があるので 0 にはならない。
function Get-Changed($a, $b) { # `Diff` は Compare-Object の別名なので使えない
    $n = 0; $d = 0
    for ($y = 0; $y -lt $a.Height; $y += 8) {
        for ($x = 0; $x -lt $a.Width; $x += 8) {
            $p = $a.GetPixel($x, $y); $q = $b.GetPixel($x, $y); $n++
            if ([Math]::Abs($p.R - $q.R) + [Math]::Abs($p.G - $q.G) + [Math]::Abs($p.B - $q.B) -gt 24) { $d++ }
        }
    }
    return [double]($d / $n)
}
function Mb { $script:proc.Refresh(); return [Math]::Round($script:proc.PrivateMemorySize64 / 1MB, 1) }
function Gpu {
    try {
        $c = (Get-Counter '\GPU Process Memory(*)\*').CounterSamples | Where-Object { $_.Path -like "*pid_$($script:proc.Id)_*" -and $_.CookedValue -gt 0 }
        return (($c | ForEach-Object { '{0} {1:N1}' -f ($_.Path -replace '.*\\', ''), ($_.CookedValue / 1MB) }) -join ', ')
    } catch { return "n/a ($($_.Exception.Message))" }
}
# 画像を取り出せない環境のため、縮小版をログにも出す (デモ表示だけを撮るので中身は架空の値)。
function Log-Shot([string]$file) {
    $src = [Drawing.Image]::FromFile((Join-Path (Resolve-Path $Out) "$Name-$file.png"))
    $t = New-Object Drawing.Bitmap $src, 380, 280
    $m = New-Object IO.MemoryStream
    $t.Save($m, [Drawing.Imaging.ImageFormat]::Jpeg)
    Write-Host "SHOT $Name-$file $([Convert]::ToBase64String($m.ToArray()))"
    $src.Dispose(); $t.Dispose()
}
function Hide-App {
    [void][W]::PostMessage($script:win, 0x0010, $zero, $zero) # WM_CLOSE = × と同じ
    [void](Wait-For { -not [W]::IsWindowVisible($script:win) })
    Start-Sleep 3
}
function Show-App {
    [void][W]::PostMessage($script:tray, 0x8001, $zero, [IntPtr]0x0202) # トレイの左クリック
    [void](Wait-For { [W]::IsWindowVisible($script:win) })
}
function Check([bool]$ok, [string]$what) {
    Write-Host ("{0} {1}: {2}" -f $(if ($ok) { 'OK  ' } else { 'FAIL' }), $Name, $what)
    if (-not $ok) { $script:bad++ }
}

$env:DEVHUB_DEMO = '1'
foreach ($start in 'normal', 'background') {
    $err = Join-Path (Resolve-Path $Out) "$Name-$start.err"
    $opt = @{ FilePath = (Resolve-Path $Exe); PassThru = $true; RedirectStandardError = $err }
    if ($start -eq 'background') { $opt.ArgumentList = '--background' }
    $proc = Start-Process @opt
    $win = Wait-For { $h = [W]::Find($proc.Id, 'Device HUB'); if ($h -ne $zero) { $h } }
    $tray = Wait-For { $h = [W]::Find($proc.Id, 'Device HUB Tray'); if ($h -ne $zero) { $h } }
    try {
        if ($start -eq 'background') {
            Start-Sleep 6
            Check (-not [W]::IsWindowVisible($win)) "starts hidden, $(Mb) MB"
            Write-Host "     GPU hidden start: $(Gpu)"
            Show-App
        } else {
            [void](Wait-For { [W]::IsWindowVisible($win) })
        }
        Start-Sleep 6
        # 画面からはみ出すと比べられないので左上へ。
        [void][W]::SetWindowPos($win, $zero, 0, 0, 1040, 700, 0x0040)
        Start-Sleep 3
        $ref = Shot "$start-1-open"
        $colors = @{}
        for ($y = 0; $y -lt 560; $y += 7) { for ($x = 0; $x -lt 760; $x += 7) { $colors[$ref.GetPixel($x, $y).ToArgb()] = 1 } }
        Check ($colors.Count -gt 20) "$start window has content ($($colors.Count) colors)"
        $open = Mb
        Write-Host "     GPU open: $(Gpu)"
        foreach ($round in 1..3) {
            Hide-App
            $hidden = Mb
            Write-Host "     GPU hidden: $(Gpu)"
            if ($round -eq 1) { (Shot "$start-2-hidden").Dispose() }
            Show-App
            $sw = [Diagnostics.Stopwatch]::StartNew()
            $first = $null; $d = 1
            while ($sw.ElapsedMilliseconds -lt 5000) {
                $s = Shot
                $at = $sw.ElapsedMilliseconds
                $d = Get-Changed $ref $s
                if ($null -eq $first) { $first = $d }
                $s.Dispose()
                if ($d -lt 0.02) { break }
            }
            Check ($d -lt 0.02) ("{0} round {1}: open {2} MB, hidden {3} MB, redrawn after {4} ms (first look differs {5:P1})" -f $start, $round, $open, $hidden, $at, $first)
        }
        Start-Sleep 2
        (Shot "$start-3-reopened").Dispose()
        Write-Host "     ${Name}: $start reopened $(Mb) MB, GPU $(Gpu)"
        # 隠れている間に大きさが変わっても、戻したとき今の大きさで描けること。
        Hide-App
        [void][W]::SetWindowPos($win, $zero, 0, 0, 1010, 660, 0x0014)
        Show-App
        Start-Sleep 2
        $s = Shot "$start-4-resized"
        Check ((Get-Changed $ref $s) -lt 0.25) "$start redraws after a hidden resize"
        Check (-not $proc.HasExited) "$start still running"
        foreach ($f in '1-open', '2-hidden', '3-reopened', '4-resized') { Log-Shot "$start-$f" }
    } finally {
        Get-Content $err -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "     $_" }
        if (-not $proc.HasExited) { $proc.Kill(); $proc.WaitForExit() }
    }
}
if ($bad) { exit 1 }
