# Dot-sourced in an isolated test process only. Never change the system's
# screen layout, DPI, associations or other applications' window geometry.
if (!$desktop -or $desktop.HasExited -or $desktop.MainModule.FileName -ne $gui -or
    [IO.Path]::GetDirectoryName($gui) -ne $run -or $runName -notmatch '^cli-desktop-[a-f0-9]{32}$') {
    throw 'Desktop screen checks require the isolated GUI.'
}
if (!('RiffdenScreens' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class RiffdenScreens {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect {
        public int Left, Top, Right, Bottom;
        public int Width { get { return Right - Left; } }
        public int Height { get { return Bottom - Top; } }
        public override string ToString() { return Left + "," + Top + "," + Width + "," + Height; }
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Monitor { public int Size; public Rect Screen, Work; public int Flags; }
    delegate bool Visit(IntPtr h, IntPtr dc, IntPtr rectangle, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, Visit visit, IntPtr state);
    [DllImport("user32.dll")] static extern bool GetMonitorInfo(IntPtr h, ref Monitor m);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int height, uint flags);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint process);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);

    [DllImport("user32.dll",SetLastError=true)] static extern IntPtr SendMessageTimeoutW(IntPtr h,uint message,IntPtr w,IntPtr l,uint flags,uint timeout,out IntPtr result);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);

    public static void SimulateDisplayChange(IntPtr h, int expected, Rect area, bool workArea) {
        uint process;
        if (GetWindowThreadProcessId(h, out process) == 0 || process != (uint)expected)
            throw new InvalidOperationException("Unrelated window");
        var previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            if (!SetWindowPos(h,IntPtr.Zero,area.Left + 12, area.Top - 100,840,540,0x14))
                throw new InvalidOperationException("Cannot offset test window");
            var dimensions = new IntPtr((GetSystemMetrics(1)<<16) | (GetSystemMetrics(0)&65535));
            IntPtr result;
            var sent = workArea
                ? SendMessageTimeoutW(h,0x001A,new IntPtr(0x002F),IntPtr.Zero,3,3000,out result)
                : SendMessageTimeoutW(h,0x007E,new IntPtr(32),dimensions,3,3000,out result);
            if (sent==IntPtr.Zero) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        } finally { if (previous != IntPtr.Zero) SetThreadDpiAwarenessContext(previous); }
    }
    public static Rect[] Screens() {
        var previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            var monitors = new List<Rect>();
            bool ok = EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (h,dc,rect,state) => {
                var m = new Monitor { Size = Marshal.SizeOf(typeof(Monitor)) };
                if (!GetMonitorInfo(h, ref m)) return false;
                if ((m.Flags & 1) != 0) monitors.Insert(0,m.Work);
                else monitors.Add(m.Work);
                return true;
            }, IntPtr.Zero);
            if (!ok || monitors.Count == 0) throw new InvalidOperationException("Cannot enumerate work areas");
            return monitors.ToArray();
        } finally {
            if (previous != IntPtr.Zero) SetThreadDpiAwarenessContext(previous);
        }
    }
    public static void Move(IntPtr h, int expected, Rect area) {
        uint process;
        if (GetWindowThreadProcessId(h, out process) == 0 || process != (uint)expected)
            throw new InvalidOperationException("Unrelated window");
        var previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            if (!SetWindowPos(h, IntPtr.Zero, area.Left+12,area.Top+20,
                    Math.Min(1200,area.Width-32), Math.Min(780,area.Height-40), 0x14))
                throw new InvalidOperationException("Cannot move test window");
        } finally {
            if (previous != IntPtr.Zero) SetThreadDpiAwarenessContext(previous);
        }
    }
}
'@
}

function Test-RiffdenScreenRestore {
    $screens = [RiffdenScreens]::Screens()
    $dpis = [Collections.Generic.HashSet[uint32]]::new()
    $sequence = @(0..($screens.Count - 1))
    if ($screens.Count -gt 1) { $sequence += 0 }
    foreach ($index in $sequence) {
        $target = $screens[$index]
        $null = Get-RiffdenTestWindow
        [RiffdenScreens]::Move($desktop.MainWindowHandle, $desktop.Id, $target)
        Start-Sleep -Milliseconds 500
        $actual = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle, $desktop.Id, 'area')
        if ([string]$actual -ne [string]$target) { throw "Unexpected test screen $actual instead of $target" }
        $dpi = [RiffdenScreens]::GetDpiForWindow($desktop.MainWindowHandle)
        if (!$dpi) { throw 'Window has no DPI' }
        $null = $dpis.Add($dpi)
        $before = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle, $desktop.Id, 'read')
        # A real DPI transition can resize the window. Save the actual final
        # device-pixel bounds, just as the app does, rather than assuming 96 DPI.
        $null = Invoke-RiffdenCheck @('window','status')
        Stop-RiffdenTestWindow
        $saved = (Invoke-RiffdenCheck @('--mode','headless','settings','get') -ExpectedMode headless).window_placement
        $persisted = "$($saved.X),$($saved.Y),$($saved.Width),$($saved.Height)"
        if ([string]$before -ne $persisted -or $saved.Maximized) { throw "DPI $dpi desktop $before disk $persisted" }
        Start-RiffdenTestWindow @($track)
        $null = Wait-RiffdenFiles @($track)
        $null = Get-RiffdenTestWindow
        Start-Sleep -Milliseconds 350
        $restored = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle, $desktop.Id, 'read')
        $restoredDpi = [RiffdenScreens]::GetDpiForWindow($desktop.MainWindowHandle)
        $w = [Math]::Min($before.Width, $target.Width)
        $h = [Math]::Min($before.Height, $target.Height)
        $x = [Math]::Clamp($before.Left, $target.Left, $target.Right - $w)
        $y = [Math]::Clamp($before.Top, $target.Top, $target.Bottom - $h)
        Write-Host "Screen $index area=$target dpi=$dpi saved=$before restored=$restored dpi_after=$restoredDpi"
        if ([string]$restored -ne "$x,$y,$w,$h" -or $dpi -ne $restoredDpi) {
            throw "Cross-monitor restore mismatch. Expected $x,$y,$w,$h on screen $index."
        }
        if (!$Hosted) {
            $null = Invoke-RiffdenCheck @('window','hide')
            $null = Invoke-RiffdenCheck @('window','show')
            $afterTray = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle, $desktop.Id, 'read')
            if ([string]$afterTray -ne [string]$restored) { throw 'Tray activation moved the restored window.' }
        }
    }
    # Only notify this test window. Do not change any physical display settings.
    foreach ($workArea in $false,$true) {
        [RiffdenScreens]::SimulateDisplayChange($desktop.MainWindowHandle,$desktop.Id,$screens[0],$workArea)
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            Start-Sleep -Milliseconds 80
            $visible = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle,$desktop.Id,'read')
        } while ($visible.Top -lt $screens[0].Top -and $timer.ElapsedMilliseconds -lt 3500)
        if ($visible.Top -ne $screens[0].Top) { throw "Simulated display change did not recover bounds $visible" }
    }
    Write-Host 'PASS simulated display and work-area change notifications'
    [RiffdenScreens]::Move($desktop.MainWindowHandle,$desktop.Id,$screens[0])
    $result = "PASS screen restore on available displays, screens=$($screens.Count) distinct_DPI=$($dpis.Count) relaunches=$($sequence.Count)"
    if ($Hosted) { Write-RiffdenHostedReport "- $result" } else { Write-Host $result }
    if ($screens.Count -lt 2) { Write-Warning 'No second screen. Cross-screen checks not run.' }
    if ($dpis.Count -lt 2) { Write-Warning 'Only one DPI. Mixed scaling not tested.' }
}

Test-RiffdenScreenRestore
