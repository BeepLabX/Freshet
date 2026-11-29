# Times what a mouse user sees: a real left click, sent through the Windows input queue, on
# each sidebar tab and on a row checkbox, until the pixels under the page title (or the box)
# change. A click that changes nothing within -TimeoutMs counts as missed.
# Then checks the shortcuts (Ctrl+F, Ctrl+A, F5) the same way, and runs the preview queue with
# another window in front, to picture the taskbar progress and the finish notification.
# Runs the app with --preview (sample data, fake winget), so nothing is installed. CI only.
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Label = 'rust',
    [int]$Rounds = 3,
    [int]$TimeoutMs = 5000,
    [string]$Output = 'clicks.json'
)
$ErrorActionPreference = 'Stop'
trap { Write-Host $_.ScriptStackTrace; break }
if ($env:CI -ne 'true') { throw 'clicks.ps1 runs only on CI machines (CI=true). It moves the mouse.' }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing, System.Windows.Forms
Add-Type -ReferencedAssemblies System.Drawing, System.Windows.Forms -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Threading;
public static class Clicker {
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hwnd, int x, int y, int w, int h, bool repaint);
    static byte[] Snap(Rectangle r) {
        using (var bmp = new Bitmap(r.Width, r.Height, PixelFormat.Format32bppRgb)) {
            using (var g = Graphics.FromImage(bmp)) { g.CopyFromScreen(r.Location, Point.Empty, r.Size); }
            var data = bmp.LockBits(new Rectangle(0, 0, r.Width, r.Height), ImageLockMode.ReadOnly, bmp.PixelFormat);
            var bytes = new byte[data.Stride * r.Height];
            Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
            bmp.UnlockBits(data);
            return bytes;
        }
    }
    static bool Same(byte[] a, byte[] b) {
        if (a.Length != b.Length) return false;
        for (int i = 0; i < a.Length; i++) if (a[i] != b[i]) return false;
        return true;
    }
    // Milliseconds from button down until the region looks different, or -1.
    public static long Click(int x, int y, Rectangle watch, int timeoutMs) {
        SetCursorPos(x, y);
        Thread.Sleep(300);  // let any hover effect settle before the "before" picture
        var before = Snap(watch);
        var sw = Stopwatch.StartNew();
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
        while (sw.ElapsedMilliseconds < timeoutMs) {
            if (!Same(Snap(watch), before)) return sw.ElapsedMilliseconds;
            Thread.Sleep(2);
        }
        return -1;
    }
    // The same for keys sent to the window in front (SendKeys syntax: ^f is Ctrl+F).
    public static long Keys(string keys, Rectangle watch, int timeoutMs) {
        Thread.Sleep(300);
        var before = Snap(watch);
        var sw = Stopwatch.StartNew();
        System.Windows.Forms.SendKeys.SendWait(keys);
        while (sw.ElapsedMilliseconds < timeoutMs) {
            if (!Same(Snap(watch), before)) return sw.ElapsedMilliseconds;
            Thread.Sleep(2);
        }
        return -1;
    }
}
'@
$null = [Clicker]::SetProcessDPIAware()
$A = [Windows.Automation.AutomationElement]
# Walks the control view like uia-dump.ps1; property-condition searches came back empty here.
function Find($root, $type) {
    $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
    $found = New-Object System.Collections.ArrayList
    $stack = New-Object System.Collections.Stack
    $stack.Push($root)
    while ($stack.Count) {
        $el = $stack.Pop()
        if ($el.Current.ControlType -eq $type -and $el.Current.BoundingRectangle.Width -gt 0) { $null = $found.Add($el) }
        $child = $walker.GetFirstChild($el)
        while ($null -ne $child) { $stack.Push($child); $child = $walker.GetNextSibling($child) }
    }
    # Document order (the stack visits children last-first).
    @($found | Sort-Object { $_.Current.BoundingRectangle.Y }, { $_.Current.BoundingRectangle.X })
}
function Center($el) { $r = $el.Current.BoundingRectangle; @([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)) }
function Median([object[]]$Values) {
    $sorted = @($Values | Sort-Object)
    if (-not $sorted.Count) { return $null }
    $sorted[[int][math]::Floor(($sorted.Count - 1) / 2)]
}
function Summary($samples) {
    $hit = @($samples | Where-Object { $_.ms -ge 0 } | ForEach-Object { $_.ms })
    [pscustomobject][ordered]@{
        clicks = $samples.Count
        missed = @($samples | Where-Object { $_.ms -lt 0 }).Count
        median_ms = Median $hit
        max_ms = if ($hit.Count) { ($hit | Measure-Object -Maximum).Maximum } else { $null }
        samples = $samples
    }
}

$p = Start-Process -FilePath $Exe -ArgumentList '--preview', '--theme', 'light' -PassThru
try {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($p.MainWindowHandle -eq 0 -and $watch.ElapsedMilliseconds -lt 60000) { Start-Sleep -Milliseconds 100; $p.Refresh() }
    Start-Sleep -Seconds 3
    $tabs = @{}
    for ($try = 0; $try -lt 10 -and -not $tabs.Count; $try++) {
        # MainWindowHandle can name a small helper window; take the process's big top-level one.
        $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
        $root = $null
        $w = $walker.GetFirstChild($A::RootElement)
        while ($null -ne $w) {
            if ($w.Current.ProcessId -eq $p.Id -and $w.Current.BoundingRectangle.Width -gt 300) { $root = $w; break }
            $w = $walker.GetNextSibling($w)
        }
        if (-not $root) { Start-Sleep -Seconds 1; continue }
        foreach ($t in Find $root ([Windows.Automation.ControlType]::TabItem)) { $tabs[$t.Current.Name] = $t }
        if (-not $tabs.Count) { Start-Sleep -Seconds 1 }
    }
    if (-not $root) { throw 'Freshet window not found.' }
    Write-Output ("tabs: " + (($tabs.Keys | Sort-Object) -join ', '))
    if (-not $tabs.Count) {
        $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
        $c = $walker.GetFirstChild($root); $n = 0
        while ($null -ne $c -and $n -lt 40) {
            Write-Output ('  {0} "{1}" {2}' -f $c.Current.ControlType.ProgrammaticName, $c.Current.Name, $c.Current.BoundingRectangle)
            $c = $walker.GetNextSibling($c); $n++
        }
        Write-Output "root: $($root.Current.Name) $($root.Current.BoundingRectangle) children shown: $n"
    }
    $first = $tabs['앱 업데이트']
    if (-not $first) { throw 'Sidebar tabs not found in the accessibility tree.' }
    $nav = $first.Current.BoundingRectangle
    $win = $root.Current.BoundingRectangle
    # The page title sits right of the sidebar, above the first tab's row.
    $vs = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $left = [int]($nav.Right + 8); $right = [int][math]::Min($nav.Right + 420, [math]::Min($win.Right, $vs.Right))
    $top = [int][math]::Max($win.Top + 8, $vs.Top); $bottom = [int]$nav.Top
    $title = New-Object System.Drawing.Rectangle($left, $top, ($right - $left), ($bottom - $top))
    Write-Output "window $win, title area $title"
    # Activate the window with a click on empty space beside the page title.
    $null = [Clicker]::Click([int]($right - 20), [int]($bottom - 20), $title, 300)
    Start-Sleep -Milliseconds 500

    $order = @('업데이트 이력', '앱 업데이트', '설정', '앱 업데이트', '숨김 목록', '업데이트 이력', '설정', '업데이트 이력', '앱 업데이트')
    $tabSamples = @()
    for ($round = 0; $round -lt $Rounds; $round++) {
        foreach ($name in $order) {
            $xy = Center $tabs[$name]
            $ms = [Clicker]::Click($xy[0], $xy[1], $title, $TimeoutMs)
            $tabSamples += [pscustomobject]@{ target = $name; ms = $ms }
            Write-Output ("tab {0}: {1}" -f $name, $(if ($ms -ge 0) { "$ms ms" } else { "no change in $TimeoutMs ms" }))
            Start-Sleep -Milliseconds 400
        }
    }

    # Back on the update list (the order ends there), toggle one row's checkbox a few times.
    Start-Sleep -Milliseconds 500
    $box = Find $root ([Windows.Automation.ControlType]::CheckBox) |
        Where-Object { $_.Current.BoundingRectangle.Left -gt $nav.Right -and $_.Current.Name -notlike '*전체*' } | Select-Object -First 1
    $checkSamples = @()
    if ($box) {
        $r = $box.Current.BoundingRectangle
        $area = New-Object System.Drawing.Rectangle([int]$r.X, [int]$r.Y, [int]$r.Width, [int]$r.Height)
        $xy = Center $box
        for ($i = 0; $i -lt 6; $i++) {
            $ms = [Clicker]::Click($xy[0], $xy[1], $area, $TimeoutMs)
            $checkSamples += [pscustomobject]@{ target = $box.Current.Name; ms = $ms }
            Write-Output ("checkbox: {0}" -f $(if ($ms -ge 0) { "$ms ms" } else { "no change in $TimeoutMs ms" }))
            Start-Sleep -Milliseconds 400
        }
    } else { Write-Output 'No row checkbox found.' }

    # Shortcuts. A missing control (an older build) is reported, not thrown.
    $keySamples = @()
    function Rect($el) { $r = $el.Current.BoundingRectangle; New-Object System.Drawing.Rectangle([int]$r.X, [int]$r.Y, [int]$r.Width, [int]$r.Height) }
    function Named($type, $name) { Find $root $type | Where-Object { $_.Current.Name -eq $name } | Select-Object -First 1 }
    $search = Find $root ([Windows.Automation.ControlType]::Edit) | Where-Object { $_.Current.Name -eq '업데이트 검색' } | Select-Object -First 1
    if ($search) {
        $ms = [Clicker]::Keys('^f', (Rect $search), $TimeoutMs)
        $focused = [Windows.Automation.AutomationElement]::FocusedElement.Current.Name
        $keySamples += [pscustomobject]@{ target = 'Ctrl+F'; ms = $(if ($focused -eq '업데이트 검색') { $ms } else { -1 }) }
        Write-Output "Ctrl+F: $ms ms, focus on '$focused'"
    }
    # Leave the search box (a page change hands the keys back to the window), then Ctrl+A.
    $xy = Center $tabs['설정']; $null = [Clicker]::Click($xy[0], $xy[1], $title, $TimeoutMs)
    $xy = Center $tabs['앱 업데이트']; $null = [Clicker]::Click($xy[0], $xy[1], $title, $TimeoutMs)
    $all = Named ([Windows.Automation.ControlType]::CheckBox) '표시된 앱 전체 선택'
    if ($all) {
        $ms = [Clicker]::Keys('^a', (Rect $all), $TimeoutMs)
        $keySamples += [pscustomobject]@{ target = 'Ctrl+A'; ms = $ms }
        Write-Output "Ctrl+A: $ms ms"
    }
    # F5 rescans: the list and the status line change somewhere in the window.
    $ms = [Clicker]::Keys('{F5}', (Rect $root), $TimeoutMs)
    $keySamples += [pscustomobject]@{ target = 'F5'; ms = $ms }
    Write-Output "F5: $ms ms"

    # The queue on preview data with Notepad in front: taskbar progress, then the notification.
    function Shot($name, $r) {
        $bmp = New-Object System.Drawing.Bitmap($r.Width, $r.Height)
        $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($r.Location, [System.Drawing.Point]::Empty, $r.Size); $g.Dispose()
        $ms = New-Object IO.MemoryStream; $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
        Write-Output "---8<--- $name base64"; [Convert]::ToBase64String($ms.ToArray(), 'InsertLineBreaks'); Write-Output '--->8---'
    }
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    # The window is taller than the VM's screen, which puts the footer buttons under the taskbar.
    $wa = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $null = [Clicker]::MoveWindow([IntPtr]$root.Current.NativeWindowHandle, $wa.X, $wa.Y, $wa.Width, $wa.Height, $true)
    Start-Sleep -Seconds 1
    # The button ignores clicks while the rescan runs, so click until the review opens.
    $go = Named ([Windows.Automation.ControlType]::Button) '선택한 앱 업데이트'
    $start = $null
    $wait = [Diagnostics.Stopwatch]::StartNew()
    while ($go -and -not $start -and $wait.Elapsed.TotalSeconds -lt 40) {
        Start-Sleep -Milliseconds 1500
        $xy = Center $go; $null = [Clicker]::Click($xy[0], $xy[1], $title, 1000)
        Start-Sleep -Milliseconds 800
        $start = Named ([Windows.Automation.ControlType]::Button) '업데이트 시작'
    }
    if ($go) {
        if (-not $start) {
            $names = (Find $root ([Windows.Automation.ControlType]::Button) | ForEach-Object { $_.Current.Name }) -join ' | '
            Write-Output "Buttons seen: $names"
            Shot 'review-missing.png' $screen
        }
        $agree = Named ([Windows.Automation.ControlType]::CheckBox) '선택한 패키지와 winget 원본의 사용 조건에 동의합니다.'
        if ($agree) { $xy = Center $agree; $null = [Clicker]::Click($xy[0], $xy[1], $title, 1000) }
        if ($start) {
            $xy = Center $start; $null = [Clicker]::Click($xy[0], $xy[1], $title, 1000)
            $note = Start-Process notepad -PassThru
            Start-Sleep -Seconds 2
            Shot 'taskbar-running.png' (New-Object System.Drawing.Rectangle(0, ($screen.Bottom - 80), $screen.Width, 80))
            $wait = [Diagnostics.Stopwatch]::StartNew()
            while ((Named ([Windows.Automation.ControlType]::Button) '현재 앱 완료 후 중지') -and $wait.Elapsed.TotalSeconds -lt 180) { Start-Sleep -Milliseconds 500 }
            Write-Output ("queue finished after {0:n0} s" -f $wait.Elapsed.TotalSeconds)
            Start-Sleep -Seconds 3
            Shot 'notify.png' $screen
            Stop-Process -Id $note.Id -Force -ErrorAction SilentlyContinue
        } else { Write-Output 'Review dialog not found.' }
    } else { Write-Output 'Nothing selected to run.' }
} finally {
    Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
}
$result = [pscustomobject][ordered]@{ label = $Label; timeout_ms = $TimeoutMs; tab = Summary $tabSamples; checkbox = Summary $checkSamples; keys = $keySamples }
$json = $result | ConvertTo-Json -Depth 4 -Compress
Set-Content -LiteralPath $Output -Value $json -Encoding utf8
$short = $result | Select-Object label, @{ n = 'tab'; e = { $_.tab | Select-Object clicks, missed, median_ms, max_ms } }, @{ n = 'checkbox'; e = { $_.checkbox | Select-Object clicks, missed, median_ms, max_ms } }, keys
Write-Output ("::notice title=clicks {0}::{1}" -f $Label, ($short | ConvertTo-Json -Compress))
