# Dot-sourced by test-cli-desktop.ps1. All automation targets this script's test process.
if (!$desktop -or $desktop.HasExited -or $desktop.MainModule.FileName -ne $gui -or
    [IO.Path]::GetDirectoryName($gui) -ne $run -or $runName -notmatch '^cli-desktop-[a-f0-9]{32}$') {
    throw 'Refusing to restart a non-test application.'
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
if (!('RiffdenTestWindow' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class RiffdenTestWindow {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect {
        public int Left, Top, Right, Bottom;
        public int Width { get { return Right - Left; } }
        public int Height { get { return Bottom - Top; } }
        public override string ToString() { return Left + "," + Top + "," + Width + "," + Height; }
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Monitor { public int Size; public Rect Screen, Work; public int Flags; }
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr hwnd, int flags);
    [DllImport("user32.dll")] static extern bool GetMonitorInfo(IntPtr h, ref Monitor m);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint process);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
    public static Rect Bounds(IntPtr hwnd, int expected, string action) {
        uint process;
        if (GetWindowThreadProcessId(hwnd, out process) == 0 || process != (uint)expected)
            throw new InvalidOperationException("Test window handle changed");
        var previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            var m = new Monitor { Size = Marshal.SizeOf(typeof(Monitor)) };
            if (!GetMonitorInfo(MonitorFromWindow(hwnd, 2), ref m)) throw new InvalidOperationException("No test work area");
            if (action == "area") return m.Work;
            if (action == "move" && !SetWindowPos(hwnd, IntPtr.Zero, m.Work.Left + 12, m.Work.Top + 20,
                    Math.Min(1140,m.Work.Width - 32), Math.Min(748,m.Work.Height - 44), 0x14))
                throw new InvalidOperationException("Test window did not move");
            Rect result;
            if (!GetWindowRect(hwnd, out result)) throw new InvalidOperationException("Invalid test window bounds");
            return result;
        } finally {
            if (previous != IntPtr.Zero) SetThreadDpiAwarenessContext(previous);
        }
    }
}
'@
}

function Get-RiffdenTestWindow {
    $desktop.Refresh()
    if ($desktop.HasExited -or $desktop.MainModule.FileName -ne $gui -or !$desktop.MainWindowHandle) { throw 'No active test process' }
    $element = [System.Windows.Automation.AutomationElement]::FromHandle($desktop.MainWindowHandle)
    if (!$element -or $element.Current.ProcessId -ne $desktop.Id) { throw 'Unexpected process on the desktop' }
    return $element
}

function Stop-RiffdenTestWindow {
    $null = Get-RiffdenTestWindow
    if (!$desktop.CloseMainWindow() -or !$desktop.WaitForExit(12000) -or $desktop.ExitCode) {
        throw 'Expected a clean desktop shutdown with no dirty draft or active task.'
    }
}

function Start-RiffdenTestWindow {
    param([string[]]$Names)
    if (!$desktop.HasExited) { throw 'Previous test window still active.' }
    $desktop.Dispose()
    $argsList = @($Names | ForEach-Object { '"' + $_ + '"' })
    # A pre-warmed photo viewer can retain the launching process's working directory.
    $working = if ($Platform) { $build } else { $run }
    $script:desktop = Start-Process -FilePath $gui -ArgumentList $argsList -WorkingDirectory $working -WindowStyle Hidden -PassThru
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ($desktop.HasExited) { throw 'Test application exited during relaunch.' }
        $found = (Invoke-RiffdenCheck @('desktop','instances')).instances
        if ($found.Count -eq 1 -and $found[0].pid -eq $desktop.Id) { return }
        Start-Sleep -Milliseconds 150
    } while ($timer.Elapsed.TotalSeconds -lt 30)
    throw 'Did not discover the relaunched test process.'
}

function Set-RiffdenTestSettings {
    param([hashtable]$Patch, [switch]$Headless)
    $out = Join-Path $run 'restart-settings.json'
    [IO.File]::WriteAllText($out,(@{settings=$Patch} | ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
    if ($Headless) {
        return Invoke-RiffdenCheck @('--mode','headless','settings','set','--input',$out) -ExpectedMode headless
    }
    return Invoke-RiffdenCheck @('settings','set','--input',$out)
}

function Test-RiffdenDesktopRestart {
    $probe = Join-Path $run 'C02 probe.wav'
    New-RiffdenTestWave -Path $probe
    $null = Invoke-RiffdenCheck @('list','import',$probe)
    $null = Invoke-RiffdenCheck @('tags','set',$probe,'--set','TITLE=RestartProbe','--set','ARTIST=Two')
    $saved = Invoke-RiffdenCheck @('settings','get')
    $custom = @{filename_workspace='regex'; filename_tags_pattern='^(.+) - (.+)$'; filename_tags_regex=$true
        filename_tags_groups="1=TITLE`n2=ARTIST"; rename_pattern='{albumartist}_{track}_{comment}'}
    $null = Set-RiffdenTestSettings $custom
    $all = Invoke-RiffdenCheck @('list','all')
    if ($all.selected.Count -ne 2) { throw 'Unexpected select all before restart' }
    $invert = Invoke-RiffdenCheck @('list','invert')
    if ($invert.selected.Count -ne 0) { throw 'Unexpected inverted selection' }
    $null = Invoke-RiffdenCheck @('list','select',$probe)
    $only = Invoke-RiffdenCheck @('list','selected')
    if ($only.files.Count -ne 1 -or $only.selected[0] -ne $probe) { throw 'Selected list mismatch.' }
    $null = Invoke-RiffdenCheck @('list','clear')
    $null = Invoke-RiffdenCheck @('list','sort','--key','title','--descending')
    $null = Invoke-RiffdenCheck @('window','details')
    foreach ($field in 'any','artist','title') {
        $filtered = Invoke-RiffdenCheck @('list','filter','--file-field',$field,'--query','RestartProbe')
        $expected = if ($field -eq 'artist') { 0 } else { 1 }
        if ($filtered.files.Count -ne $expected -or $filtered.filter_field -ne $field) {
            throw "Unselected $field search returned $($filtered.files.Count) instead of $expected"
        }
    }
    $null = Get-RiffdenTestWindow
    $bounds = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle, $desktop.Id, 'move')
    $null = Invoke-RiffdenCheck @('window','status')
    Stop-RiffdenTestWindow
    $disk = Invoke-RiffdenCheck @('--mode','headless','settings','get') -ExpectedMode headless
    foreach ($key in $custom.Keys) {
        if ($disk.$key -ne $custom[$key]) { throw "Naming settings did not persist $key" }
    }
    if ($disk.file_filter_field -ne 'title' -or $disk.file_filter_text -ne 'RestartProbe' -or
        $disk.file_sort_key -ne 'title' -or !$disk.file_sort_descending) { throw 'Filter or sorting lost after shutdown.' }
    $placement = $disk.window_placement
    $persisted = "$($placement.X),$($placement.Y),$($placement.Width),$($placement.Height)"
    if ([string]$bounds -ne $persisted -or $placement.Maximized) { throw "Window was $bounds but saved $persisted" }
    Start-RiffdenTestWindow @($track,$probe,$probe)
    $list = Wait-RiffdenFiles @($probe)
    if ($list.total -ne 2 -or $list.files.Count -ne 1 -or $list.filter_field -ne 'title' -or
        $list.filter -ne 'RestartProbe' -or !$list.sort_descending -or $list.sort_key -ne 'title') {
        throw "Relaunch lost filter or imported duplicates. Visible $($list.files.Count) of $($list.total)"
    }
    $window = Get-RiffdenTestWindow
    $restored = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle, $desktop.Id, 'read')
    if ([string]$restored -ne $persisted) { throw "Window saved $persisted but restored $restored" }
    $pattern = $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern)
    $pattern.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Maximized)
    $null = Invoke-RiffdenCheck @('list','clear')
    $null = Invoke-RiffdenCheck @('list','filter','--file-field','any')
    if ($pattern.Current.WindowVisualState -ne 'Maximized') { throw 'Could not maximize test window.' }
    Stop-RiffdenTestWindow
    $disk = Invoke-RiffdenCheck @('--mode','headless','settings','get') -ExpectedMode headless
    if (!$disk.window_placement.Maximized -or $disk.window_placement.Width -ne $placement.Width) {
        throw 'Maximizing the window lost restore bounds.'
    }
    Start-RiffdenTestWindow @($track)
    $null = Wait-RiffdenFiles @($track)
    $window = Get-RiffdenTestWindow
    $pattern = $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern)
    if ($pattern.Current.WindowVisualState -ne 'Maximized') { throw 'Desktop did not resume maximized.' }
    if (!$Hosted) {
        $null = Invoke-RiffdenCheck @('window','hide')
        $null = Invoke-RiffdenCheck @('window','show')
        if ($pattern.Current.WindowVisualState -ne 'Maximized') { throw 'Tray activation lost the maximized state.' }
        Write-Host 'PASS A07 tray activation restored a maximized window'
    }
    $pattern.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Normal)
    $null = Invoke-RiffdenCheck @('window','status')
    Stop-RiffdenTestWindow
    # A saved monitor no longer exists. The application must clamp the entire window to a real work area.
    $originalSettings = @{window_placement=@{X=85000; Y=-85000; Width=$bounds.Width; Height=$bounds.Height; Maximized=$false}
        file_sort_key=$saved.file_sort_key; file_sort_descending=$saved.file_sort_descending; file_filter_field='any'; file_filter_text=''}
    foreach ($key in $custom.Keys) { $originalSettings[$key] = $saved.$key }
    $null = Set-RiffdenTestSettings $originalSettings -Headless
    Start-RiffdenTestWindow @($track)
    $null = Wait-RiffdenFiles @($track)
    $null = Get-RiffdenTestWindow
    $area = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle,$desktop.Id,'area')
    $visible = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle,$desktop.Id,'read')
    if ($visible.Left -lt $area.Left -or $visible.Top -lt $area.Top -or $visible.Right -gt $area.Right -or
        $visible.Bottom -gt $area.Bottom) { throw "Offscreen after monitor change. Visible $visible, work area $area" }
    Write-Host "PASS C02 C14 B07 restart, filters, sort, template, regex, multi-file launch, bounds $bounds, maximized and missing monitor $visible"
}
