# Tries dist/*.msi out on a throwaway Windows machine: the workflow runs it. It installs and removes the program!
# Silent: the last release, the update over it, removal. Then the wizard itself, with a picture of every page.
$ErrorActionPreference = "Stop"
$new = (Get-Item dist/*.msi).FullName
$out = (New-Item -ItemType Directory -Force test-output).FullName
$app = "${env:ProgramFiles(x86)}\TPFanCtrl3"
$key = "HKLM:\Software\WOW6432Node\TPFanCtrl3"
$links = "$env:PUBLIC\Desktop\TPFanCtrl3.lnk", "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\TPFanCtrl3.lnk"

function Check($what, $ok) { if ($ok) { "  ok    $what" } else { "  FAILED $what"; $script:failed = $true } }
function Installed { @(Get-ItemProperty "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*" | Where-Object { $_.PSObject.Properties["DisplayName"] -and $_.DisplayName -eq "TPFanCtrl3" }) }
function Task { [bool](Get-ScheduledTask | Where-Object { ($_.Actions | ForEach-Object { $_.Execute }) -like "*TPFanCtrl3*" }) }
function Msi($name, $arguments) {
    $t = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process msiexec "$arguments /qn /l*v `"$out\$name.log`"" -Wait -PassThru
    "{0}: {1:n1} s, exit code {2}" -f $name, $t.Elapsed.TotalSeconds, $p.ExitCode
    if ($p.ExitCode) { throw "$name failed" }
}
function State($version, $layout, $startup, $desktop) {
    $i = Installed
    Check "one entry, version $version" ($i.Count -eq 1 -and $i[0].DisplayVersion -eq $version)
    Check "files" ((Get-ChildItem $app).Count -eq 5)
    $k = Get-ItemProperty $key
    Check "layout $layout, startup $startup, desktop $desktop" ($k.Layout -eq $layout -and $k.Startup -eq $startup -and $k.Desktop -eq $desktop)
    Check "startup task" ((Task) -eq ($startup -eq "1"))
    Check "desktop shortcut" ((Test-Path $links[0]) -eq ($desktop -eq "1"))
    Check "start menu" (Test-Path $links[1])
}
function Gone {
    Check "removed" ((Installed).Count -eq 0 -and -not (Test-Path $app) -and -not (Test-Path $key) -and -not (Task) -and -not (Test-Path $links[0]) -and -not (Test-Path $links[1]))
}

$version = [regex]::Match($new, "(\d+\.\d+\.\d+)\.msi$").Groups[1].Value
gh release download --pattern "*.zip" --dir old
if ($LASTEXITCODE) { throw "no older release" }
Expand-Archive old/*.zip old
$old = (Get-Item old/*.msi).FullName
$oldVersion = [regex]::Match($old, "(\d+\.\d+\.\d+)\.msi$").Groups[1].Value

Msi "old-install" "/i `"$old`" LAYOUT=basic STARTUP=1 DESKTOPSHORTCUT=1"
State $oldVersion "basic" "1" "1"
Msi "update" "/i `"$new`""
State $version "basic" "1" "1"
Msi "remove" "/x `"$new`""
Gone
Msi "old-again" "/i `"$old`""
Msi "old-remove" "/x `"$old`""
Msi "install" "/i `"$new`" STARTUP=0"
State $version "pro" "0" "0"
Msi "remove-2" "/x `"$new`""
Gone

# Another folder, and a silent update while the program runs.
Msi "old-running" "/i `"$old`""
Start-Process "$app\TPFanCtrl3.exe"; Start-Sleep 4
Msi "update-moved" "/i `"$new`" INSTALLDIR=`"$env:SystemDrive\Moved`""
Check "old folder is gone" (-not (Test-Path $app))
$app = "$env:SystemDrive\Moved"
State $version "pro" "1" "0"
Check "program was closed" (-not (Get-Process TPFanCtrl3 -ErrorAction SilentlyContinue))
Msi "remove-moved" "/x `"$new`""
Gone
$app = "${env:ProgramFiles(x86)}\TPFanCtrl3"

# The wizard.
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @"
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class W {
    public delegate bool Each(IntPtr h, IntPtr p);
    [DllImport("user32")] static extern bool EnumWindows(Each f, IntPtr p);
    [DllImport("user32")] static extern bool EnumChildWindows(IntPtr h, Each f, IntPtr p);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32")] public static extern bool IsWindowEnabled(IntPtr h);
    [DllImport("user32")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
    public struct Rect { public int L, T, R, B; }
    public static string Text(IntPtr h) { var s = new StringBuilder(500); GetWindowText(h, s, 500); return s.ToString(); }
    public static string Class(IntPtr h) { var s = new StringBuilder(99); GetClassName(h, s, 99); return s.ToString(); }
    public static List<IntPtr> Dialogs() { var l = new List<IntPtr>(); EnumWindows((h, p) => { if (IsWindowVisible(h) && Class(h).StartsWith("MsiDialog")) l.Add(h); return true; }, IntPtr.Zero); return l; }
    public static List<IntPtr> Children(IntPtr d) { var l = new List<IntPtr>(); EnumChildWindows(d, (h, p) => { if (IsWindowVisible(h)) l.Add(h); return true; }, IntPtr.Zero); return l; }
}
"@
function Find($text, $seconds = 60) {
    for ($i = 0; $i -lt $seconds * 10; $i++) {
        foreach ($d in [W]::Dialogs()) { foreach ($c in [W]::Children($d)) { if ([W]::Text($c).Replace("&", "") -like $text -and [W]::IsWindowEnabled($c)) { return @($d, $c) } } }
        Start-Sleep -Milliseconds 100
    }
    Shot "missing"
    throw "The wizard shows no '$text'"
}
function Click($text) { $f = Find $text; [void][W]::PostMessage($f[1], 0xF5, 0, 0); Start-Sleep -Milliseconds 400 }
# Waits for the last page. On the way, setup may ask because the program is running.
function Finish($shot) {
    for ($i = 0; $i -lt 600; $i++) {
        $texts = [W]::Dialogs() | ForEach-Object { [W]::Children($_) } | ForEach-Object { [W]::Text($_).Replace("&", "") }
        if ($texts -contains "Finish") { Shot $shot; return }
        if ($texts -contains "Continue") { "  asked about the running program"; Shot "$shot-running"; Click "Continue" }
        Start-Sleep -Milliseconds 100
    }
    Shot "missing"
    throw "The wizard does not finish"
}
function Shot($name) {
    $d = [W]::Dialogs() | Select-Object -First 1
    if (-not $d) { $s = [Windows.Forms.SystemInformation]::VirtualScreen; $x, $y, $w, $h = $s.X, $s.Y, $s.Width, $s.Height }
    else { [void][W]::SetForegroundWindow($d); Start-Sleep -Milliseconds 500; $r = New-Object W+Rect; [void][W]::GetWindowRect($d, [ref]$r); $x, $y, $w, $h = $r.L, $r.T, ($r.R - $r.L), ($r.B - $r.T) }
    $b = New-Object Drawing.Bitmap $w, $h
    [Drawing.Graphics]::FromImage($b).CopyFromScreen($x, $y, 0, 0, $b.Size)
    $b.Save("$out\$name.png")
}
"wizard"
$p = Start-Process msiexec "/i `"$new`" /l*v `"$out\wizard.log`"" -PassThru
[void](Find "Next >"); Shot "1-welcome"; Click "Next >"
[void](Find "I understand and accept"); Shot "2-notice"
Click "I understand and accept"; Click "Next >"
[void](Find "Install"); Shot "3-options"
Click "Basic: larger, several pages"; Click "Launch at startup*"; Click "Create a desktop shortcut"; Shot "4-options-changed"
$t = [Diagnostics.Stopwatch]::StartNew()
Click "Install"; Finish "5-finish"; "from Install to Finish: {0:n1} s" -f $t.Elapsed.TotalSeconds
Click "Finish"
$p.WaitForExit(20000) | Out-Null
State $version "basic" "0" "1"
Start-Sleep 4
Check "program was launched" ([bool](Get-Process TPFanCtrl3 -ErrorAction SilentlyContinue))
$p = Start-Process msiexec "/i `"$new`" /l*v `"$out\wizard-remove.log`"" -PassThru
[void](Find "Remove"); Shot "6-maintenance"; Click "Remove"
Finish "7-removed"; Click "Finish"
$p.WaitForExit(20000) | Out-Null
Gone
Check "program was closed" (-not (Get-Process TPFanCtrl3 -ErrorAction SilentlyContinue))

"wizard, update while the program and many others are running"
# Windows looks for files in use by going through all processes, which takes its time on a computer in daily use.
$others = 1..150 | ForEach-Object { Start-Process powershell "-NoProfile -Command Add-Type -AssemblyName System.Windows.Forms; Start-Sleep 600" -WindowStyle Hidden -PassThru }
Start-Sleep 25
"  {0} processes" -f (Get-Process).Count
# How long the step "Validating install" took, without the time for answering the question.
function Validating($log) {
    $time = { param($pattern) $m = [regex]::Match($text, "\[(\d+:\d+:\d+):(\d+)\]: $pattern"); if ($m.Success) { [timespan]::Parse($m.Groups[1].Value + "." + $m.Groups[2].Value) } }
    $text = Get-Content $log -Raw
    $from = & $time "Doing action: InstallValidate"
    $to = & $time "\d+ application\(s\) had been reported"
    if (-not $to) { $to = & $time "Doing action: RemoveExistingProducts" }
    ($to - $from).TotalSeconds
}
foreach ($from in "3.3.0", "last") {  # 3.3.0 has another toolset and still disables the restart manager
    if ($from -eq "last") { $msi = $old } else { gh release download "v$from" --pattern "*.msi" --dir $from; $msi = (Get-Item "$from/*.msi").FullName }
    Msi "old-$from" "/i `"$msi`" DESKTOPSHORTCUT=1"
    Start-Process "$app\TPFanCtrl3.exe"; Start-Sleep 5
    $p = Start-Process msiexec "/i `"$new`" /l*v `"$out\wizard-from-$from.log`"" -PassThru
    Click "Next >"; Click "I understand and accept"; Click "Next >"; Click "Create a desktop shortcut"
    $t = [Diagnostics.Stopwatch]::StartNew(); Click "Install"
    Finish "8-from-$from"; $s = $t.Elapsed.TotalSeconds
    Check ("from Install to Finish: {0:n1} s, validating {1:n1} s" -f $s, (Validating "$out\wizard-from-$from.log")) ($s -lt 12)
    Click "Finish"
    $p.WaitForExit(20000) | Out-Null
    State $version "pro" "1" "0"
    Check "new program" ((Get-Item "$app\TPFanCtrl3.exe").VersionInfo.FileVersion -like "$version*")
    Msi "remove-from-$from" "/x `"$new`""
    Gone
    Check "program was closed" (-not (Get-Process TPFanCtrl3 -ErrorAction SilentlyContinue))
}
$others | Stop-Process -ErrorAction SilentlyContinue
if ($failed) { exit 1 }
