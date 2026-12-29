# ファイルを選ぶ画面を開いても落ちないこと、本物のブラウザから Device HUB へ画像をドラッグして
# 液晶の履歴に入ることを確かめる (Windows のみ)。
#   ./scripts/check-drop.ps1 -Exe target/release/device-hub.exe -Out shots [-Only dialog|drop]
# デモ表示で動かす。マウスを動かすので実行中は触らないこと。履歴 (%APPDATA%\DeviceHub\lcd) に見本が入るので、
# 普段使いのパソコンではなく CI で動かす。失敗したら終了コード 1。
param([Parameter(Mandatory)][string]$Exe, [string]$Out = 'drop-check', [string]$Only = 'all')
$gif = 'R0lGODlhEAAQAIEAAP8AAAAAAAAAAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQADAAAACwAAAAAEAAQAAAIHQABCBxIsKDBgwgTKlzIsKHDhxAjSpxIsaLFgQEBACH5BAEMAAEALAAAAAAQABAAgQD/AAAAAAAAAAAAAAgdAAEIHEiwoMGDCBMqXMiwocOHECNKnEixosWBAQEAIfkEAQwAAQAsAAAAABAAEACBAAD/AAAAAAAAAAAACB0AAQgcSLCgwYMIEypcyLChw4cQI0qcSLGixYEBAQA7'
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class D {
    delegate bool P(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, int d, IntPtr e);
    public static IntPtr Find(string part) {
        IntPtr hit = IntPtr.Zero;
        EnumWindows((h, l) => {
            var s = new System.Text.StringBuilder(256); GetWindowText(h, s, 256);
            if (IsWindowVisible(h) && s.ToString().Contains(part)) { hit = h; return false; }
            return true;
        }, IntPtr.Zero);
        return hit;
    }
    // SetCursorPos だけでは動きの通知が出ないことがあるので、1px の相対移動も送る。
    public static void Move(int x, int y) { SetCursorPos(x, y); mouse_event(1, 1, 0, 0, IntPtr.Zero); mouse_event(1, -1, 0, 0, IntPtr.Zero); }
    public static void Down() { mouse_event(2, 0, 0, 0, IntPtr.Zero); }
    public static void Up() { mouse_event(4, 0, 0, 0, IntPtr.Zero); }
}
'@
[void][D]::SetProcessDPIAware()
New-Item -ItemType Directory -Force $Out | Out-Null
$bad = 0
function Wait-For([scriptblock]$cond, [int]$ms = 20000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $ms) {
        $v = & $cond
        if ($v) { return $v }
        Start-Sleep -Milliseconds 100
    }
    return $null
}
function Click([int]$x, [int]$y) { [D]::Move($x, $y); Start-Sleep -Milliseconds 200; [D]::Down(); Start-Sleep -Milliseconds 60; [D]::Up(); Start-Sleep 1 }
function Shot([string]$file) {
    $b = New-Object Drawing.Bitmap 1024, 700
    $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen(0, 0, 0, 0, $b.Size); $g.Dispose()
    $b.Save((Join-Path (Resolve-Path $Out) "$file.png"))
    # 画像を取り出せない環境のため、縮小版をログにも出す (デモ表示だけ)。
    $t = New-Object Drawing.Bitmap $b, 640, 437
    $m = New-Object IO.MemoryStream
    $t.Save($m, [Drawing.Imaging.ImageFormat]::Jpeg)
    Write-Host "SHOT $file $([Convert]::ToBase64String($m.ToArray()))"
    $b.Dispose(); $t.Dispose()
}
function Check([bool]$ok, [string]$what) {
    Write-Host ("{0} {1}" -f $(if ($ok) { 'OK  ' } else { 'FAIL' }), $what)
    if (-not $ok) { $script:bad++ }
}

$www = Join-Path $env:TEMP 'devhub-www'
New-Item -ItemType Directory -Force $www | Out-Null
[IO.File]::WriteAllBytes("$www/a.gif", [Convert]::FromBase64String($gif))
Copy-Item crates/devhub-hid/testdata/anim.webp "$www/a.webp"
# ドラッグが始まったら題名に印を付ける (始まらなかったのか、受け取れなかったのかを分ける)。
$js = '<script>addEventListener("dragstart",()=>document.title+=" started")</script>'
foreach ($k in 'gif', 'webp') {
    "<title>DropTest-$k</title><style>body{margin:0}img{width:100vw;height:100vh}</style><img src=a.$k>$js" | Set-Content "$www/$k.html"
}
# 検索サイトに多い、画像全体がリンクになっている形。
"<title>DropTest-linked</title><style>body{margin:0}img{display:block;width:100vw;height:100vh}</style><a href=link.html><img src=a.gif></a>$js" | Set-Content "$www/linked.html"
"<title>DropTest-link</title><style>body{margin:0}a{display:block;font-size:90px;line-height:100vh}</style><a href=a.gif>LINKLINKLINK</a>" | Set-Content "$www/link.html"
$server = Start-Process python -ArgumentList '-m', 'http.server', '8123', '--bind', '127.0.0.1', '--directory', $www -PassThru -WindowStyle Hidden

# 履歴を 1 つ入れておくと、最初の注意書きは出ない。
$lcd = Join-Path $env:APPDATA 'DeviceHub/lcd'
New-Item -ItemType Directory -Force $lcd | Out-Null
$seed = New-Object Drawing.Bitmap 32, 32
$seed.Save("$lcd/1700000000000-0123456789abcdef.png"); $seed.Save("$lcd/0123456789abcdef.thumb.png")
$drops = Join-Path $env:TEMP 'gpui-dropped-files'
function Pics { @(Get-ChildItem $lcd -File | Where-Object { $_.Name -match '^\d+-' } | Sort-Object Name -Descending) }

$env:DEVHUB_DEMO = '1'
$app = Start-Process (Resolve-Path $Exe) -PassThru
try {
    $win = Wait-For { $h = [D]::Find('Device HUB'); if ($h -ne [IntPtr]::Zero) { $h } }
    Start-Sleep 6
    [void][D]::SetWindowPos($win, [IntPtr]::Zero, 0, 0, 1040, 700, 0x0040)
    Start-Sleep 2
    Click 90 365   # Kraken
    Click 385 127  # 液晶
    Shot '0-ready'

    # ファイルを選ぶ画面: 開いている間に描き直しを何度も起こしてから、選ぶ。
    function Use-Dialog([string]$name, [string]$path) {
        Start-Sleep 3
        foreach ($i in 1..20) {
            [void][D]::SetWindowPos($win, [IntPtr]::Zero, 0, 0, (1040 + $i % 2), 700, 0x4014)
            Start-Sleep -Milliseconds 100
        }
        Shot "dialog-$name"
        Check (-not $app.HasExited) "dialog ${name}: app alive while choosing"
        if ($app.HasExited) { throw 'app crashed' }
        # ~ や ( は SendKeys の特別な記号 (短い形のパス RUNNER~1 など) なので {} で包む。
        [Windows.Forms.SendKeys]::SendWait(($path -replace '[+^%~(){}\[\]]', '{$0}')); Start-Sleep 1
        [Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep 3
        Check (-not $app.HasExited) "dialog ${name}: app alive after choosing"
    }
    if ($Only -ne 'drop') {
        $top = (Pics)[0].Name
        Click 575 238 # 画像 / GIF を表示 → 実行
        Click 682 438 # 注意書き → 実行
        Use-Dialog 'open' (Resolve-Path "$www/a.gif").Path
        Check ((Pics)[0].Name -ne $top) 'dialog open: picture shown'
        $json = Join-Path $www 'export.json'
        Remove-Item $json -ErrorAction SilentlyContinue
        Click 462 127 # 一般
        Click 562 482 # 書き出し
        Use-Dialog 'save' $json
        Check (Test-Path $json) 'dialog save: file written'
        Shot 'dialog-done'
        Click 385 127
        Start-Sleep 6 # お知らせが消えるまで
    }

    $edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Google\Chrome\Application\chrome.exe")
    $runs = foreach ($exe in $edge) { foreach ($k in 'gif', 'webp', 'linked', 'link') { , @($exe, $k) } }
    $runs += foreach ($k in 'gif', 'webp', 'linked') { , @("$env:ProgramFiles\Mozilla Firefox\firefox.exe", $k) }
    if ($Only -eq 'dialog') { $runs = @() }
    foreach ($r in $runs) {
        $exe, $k = $r
        $name = [IO.Path]::GetFileNameWithoutExtension($exe)
        if (-not (Test-Path $exe)) { Write-Host "SKIP $name not installed"; continue }
        $prof = Join-Path $env:TEMP "drop-$name-$k"
        New-Item -ItemType Directory -Force $prof | Out-Null
        # Firefox の初回案内はページを覆うので出さない。
        'browser.aboutwelcome.enabled=false', 'browser.preonboarding.enabled=false', 'termsofuse.bypassNotification=true',
        'datareporting.policy.dataSubmissionPolicyBypassNotification=true', 'browser.shell.checkDefaultBrowser=false' |
            ForEach-Object { $n, $v = $_ -split '='; "user_pref(`"$n`", $v);" } | Set-Content "$prof/user.js"
        $url = "http://127.0.0.1:8123/$k.html"
        $opt = if ($name -eq 'firefox') { '-no-remote', '-profile', $prof, $url }
        else { "--app=$url", "--user-data-dir=$prof", '--no-first-run', '--no-default-browser-check', '--disable-sync' }
        $b = Start-Process $exe -ArgumentList $opt -PassThru
        try {
            $bw = Wait-For { $h = [D]::Find("DropTest-$k"); if ($h -ne [IntPtr]::Zero) { $h } } 40000
            if (-not $bw) { Shot "$name-$k-none"; Check $false "$name $k : browser window did not open"; continue }
            [void][D]::SetWindowPos($bw, [IntPtr]::Zero, 620, 330, 400, 360, 0x0040)
            Start-Sleep 3
            if ($name -eq 'firefox') { Click 760 345; Start-Sleep 3 } # 前面に出す
            $top = (Pics)[0].Name
            [D]::Move(820, 590); Start-Sleep -Milliseconds 300
            [D]::Down(); Start-Sleep -Milliseconds 200
            foreach ($i in 1..30) { [D]::Move(820 - $i * 14, 590 - $i * 6); Start-Sleep -Milliseconds 30 }
            Start-Sleep 1
            Shot "$name-$k-over"
            if ($k -ne 'link') { Write-Host "     $name ${k}: drag started: $([D]::Find("DropTest-$k started") -ne [IntPtr]::Zero)" }
            [D]::Up()
            if ($k -eq 'link') {
                Start-Sleep 2
                Check ((Pics)[0].Name -eq $top) "$name link: ignored"
            } else {
                $new = Wait-For { $p = Pics; if ($p[0].Name -ne $top) { $p[0] } } 8000
                $src = (Get-FileHash "$www/a.$($k -replace 'linked', 'gif')").Hash
                $same = $new -and (Get-FileHash $new.FullName).Hash -eq $src
                Check ([bool]$new) "$name ${k}: in history as $($new.Name), $($new.Length) bytes, identical to source: $same"
                Start-Sleep 1
                $left = @(Get-ChildItem $drops -File -ErrorAction SilentlyContinue).Count
                Check ($left -eq 0) "$name ${k}: temporary files left: $left"
            }
            Shot "$name-$k-after"
        } finally {
            [void](taskkill /PID $b.Id /T /F 2>&1)
            [void](Wait-For { [D]::Find('DropTest') -eq [IntPtr]::Zero } 8000)
        }
    }
    Check (-not $app.HasExited) 'app still running'
} finally {
    if (-not $app.HasExited) { $app.Kill() }
    if (-not $server.HasExited) { $server.Kill() }
}
if ($bad) { exit 1 }
