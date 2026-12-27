# Only a new viewer window displaying the randomly named, verified test
# image is eligible for pixel sampling and closure. Never capture the desktop.
if (!$desktop -or $desktop.HasExited -or $desktop.MainModule.FileName -ne $gui -or
    [IO.Path]::GetDirectoryName($gui) -ne $run -or $runName -notmatch '^cli-desktop-[a-f0-9]{32}$' -or
    [IO.Path]::GetFullPath($env:TEMP) -ne (Join-Path $run 'temp')) {
    throw 'Viewer checks require a separate profile and temporary folder.'
}

Add-Type -AssemblyName System.Drawing
if (!('RiffdenTestImage' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;

public static class RiffdenTestImage {
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int L,T,R,B; }
    delegate bool Visit(IntPtr window, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit callback, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern int GetWindowTextW(IntPtr h, StringBuilder title, int max);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect rect);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint owner);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("shlwapi.dll", CharSet=CharSet.Unicode)] static extern uint AssocQueryStringW(
        uint flags, uint str, string ext, string verb, StringBuilder output, ref uint size);
    public static bool HasViewer() {
        uint size = 1024;
        var result = new StringBuilder((int)size);
        return AssocQueryStringW(0,4,".png","open",result,ref size) == 0 && result.Length != 0;
    }
    public static IntPtr[] Windows() {
        var items = new List<IntPtr>();
        EnumWindows((h,state) => { items.Add(h); return true; },IntPtr.Zero);
        return items.ToArray();
    }
    public static int VisibleOwner(IntPtr h) {
        uint owner;
        return !IsWindowVisible(h) || GetWindowThreadProcessId(h,out owner)==0 ? 0 : (int)owner;
    }
    public static int Owner(IntPtr h, string name) {
        if (!Regex.IsMatch(name, @"^cover-[a-f0-9]{32}\.png$") || !IsWindowVisible(h)) return 0;
        var title = new StringBuilder(1024);
        if (GetWindowTextW(h,title,title.Capacity) == 0 || !title.ToString().Contains(name.Substring(0,38))) return 0;
        uint owner;
        return GetWindowThreadProcessId(h,out owner)==0 ? 0 : (int)owner;
    }
    public static int[] Size(IntPtr h, string name, int pid) {
        var old = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            Rect r;
            if (pid == 0 || VisibleOwner(h)!=pid || !GetWindowRect(h,out r)) throw new InvalidOperationException();
            return new[] {r.R-r.L,r.B-r.T};
        } finally { if (old != IntPtr.Zero) SetThreadDpiAwarenessContext(old); }
    }
    public static bool Render(IntPtr h, string name, int pid, IntPtr dc) {
        return pid != 0 && VisibleOwner(h)==pid && PrintWindow(h,dc,2) && VisibleOwner(h)==pid;
    }
    public static void Close(IntPtr h, string name, int pid) {
        if (pid != 0 && VisibleOwner(h)==pid) PostMessageW(h,0x0010,IntPtr.Zero,IntPtr.Zero);
    }
}
'@
}

function Get-RiffdenViewerOwner {
    param([IntPtr]$Handle,[string]$Name,[switch]$Describe)
    if ($Name -notmatch '^cover-[a-f0-9]{32}\.png$') { return 0 }
    $proc = [RiffdenTestImage]::VisibleOwner($Handle)
    if (!$proc -or $proc -eq $desktop.Id) { return 0 }
    if ([RiffdenTestImage]::Owner($Handle,$Name) -eq $proc) { return $proc }
    # Packaged Photos may display the filename inside its XAML frame instead
    # of exposing it in the Win32 window title.
    $app = Get-Process -Id $proc -ErrorAction SilentlyContinue
    if (!$app -or $app.ProcessName -notin 'Photos','Microsoft.Photos','ApplicationFrameHost','PhotoViewer') { return 0 }
    try {
        $window = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
        $stem = [IO.Path]::GetFileNameWithoutExtension($Name)
        if ($window.Current.Name.Contains($stem)) { return $proc }
        $controls=$window.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
        if ($Describe) { Write-Host "Viewer frame $($app.ProcessName) controls=$($controls.Count) titleLength=$($window.Current.Name.Length)" }
        foreach ($item in $controls) {
            if ($item.Current.Name -and $item.Current.Name.Contains($stem)) { return $proc }
        }
    } catch [System.Windows.Automation.ElementNotAvailableException] { }
    return 0
}

function Test-RiffdenViewerPixels {
    param([IntPtr]$Handle,[string]$Name,[int]$ViewerProcess)
    if ((Get-RiffdenViewerOwner $Handle $Name) -ne $ViewerProcess) { return $false }
    $w,$h = [RiffdenTestImage]::Size($Handle,$Name,$ViewerProcess)
    if ($w -lt 140 -or $h -lt 140 -or $w*$h -gt 33554432) { return $false }
    $frame = [Drawing.Bitmap]::new($w,$h)
    try {
        $draw = [Drawing.Graphics]::FromImage($frame)
        try {
            $device = $draw.GetHdc()
            try { $ok = [RiffdenTestImage]::Render($Handle,$Name,$ViewerProcess,$device) }
            finally { $draw.ReleaseHdc($device) }
        } finally { $draw.Dispose() }
        if (!$ok) { return $false }
        $counts = @(0,0,0,0)
        $xs = @(0,0,0,0)
        $ys = @(0,0,0,0)
        $step = [Math]::Max(3,[int]([Math]::Max($w,$h)/160))
        for ($y=0; $y -lt $h; $y+=$step) {
            for ($x=0; $x -lt $w; $x+=$step) {
                $color = $frame.GetPixel($x,$y)
                if ($color.R -gt 200 -and $color.G -lt 60 -and $color.B -lt 60) { $idx=0 }
                elseif ($color.R -lt 60 -and $color.G -gt 200 -and $color.B -lt 60) { $idx=1 }
                elseif ($color.R -lt 60 -and $color.G -lt 60 -and $color.B -gt 200) { $idx=2 }
                elseif ($color.R -gt 200 -and $color.G -gt 200 -and $color.B -lt 60) { $idx=3 }
                else { continue }
                $counts[$idx]++
                $xs[$idx] += $x
                $ys[$idx] += $y
            }
        }
        if (($counts | Measure-Object -Minimum).Minimum -lt 18) { return $false }
        foreach ($index in 0..3) {
            $xs[$index] /= $counts[$index]
            $ys[$index] /= $counts[$index]
        }
        $ordered = ($xs[1]-$xs[0] -gt 40 -and $xs[3]-$xs[2] -gt 40 -and
            $ys[2]-$ys[0] -gt 30 -and $ys[3]-$ys[1] -gt 30)
        if ($ordered) { Write-Host "PASS viewer sample counts=$($counts -join ',') ordered_quadrants=4" }
        return $ordered
    } finally { $frame.Dispose() }
}

function Test-RiffdenImageViewer {
    if (![RiffdenTestImage]::HasViewer()) { throw 'No Windows default viewer for PNG.' }
    $picture = Join-Path $run 'fixture.png'
    $bmp = [Drawing.Bitmap]::new(640,480)
    try {
        $draw = [Drawing.Graphics]::FromImage($bmp)
        try {
            $draw.FillRectangle([Drawing.Brushes]::Red,0,0,320,240)
            $draw.FillRectangle([Drawing.Brushes]::Lime,320,0,320,240)
            $draw.FillRectangle([Drawing.Brushes]::Blue,0,240,320,240)
            $draw.FillRectangle([Drawing.Brushes]::Yellow,320,240,320,240)
        } finally { $draw.Dispose() }
        $bmp.Save($picture,[Drawing.Imaging.ImageFormat]::Png)
    } finally { $bmp.Dispose() }
    $hash = (Get-FileHash -LiteralPath $picture).Hash
    $file = Join-Path $run 'viewer.wav'
    New-RiffdenTestWave -Path $file
    $null = Set-RiffdenTestSettings @{language='en-US'}
    $task = (Invoke-RiffdenCheck @('task','begin')).task_id
    $argsList = @('--task',$task)
    $null = Invoke-RiffdenCheck ($argsList+@('list','import',$file))
    $null = Invoke-RiffdenCheck ($argsList+@('list','select',$file))
    $null = Invoke-RiffdenCheck ($argsList+@('editor','cover','--action','add','--path',$picture))
    $null = Invoke-RiffdenCheck ($argsList+@('editor','save'))
    $null = Invoke-RiffdenCheck @('task','end',$task)
    $folder = Join-Path $env:TEMP 'Riffden-ViewedCovers'
    # Photos sometimes pre-creates a hidden frame for its next activation.
    # Exclude all already visible windows, including any unrelated viewer.
    $old = @([RiffdenTestImage]::Windows() | Where-Object { [RiffdenTestImage]::VisibleOwner($_) })
    $seen = [Collections.Generic.HashSet[IntPtr]]::new()
    $handle = [IntPtr]::Zero
    $owner = 0
    $image = $null
    try {
        Invoke-RiffdenButton 'Open full-size artwork'
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            Start-Sleep -Milliseconds 200
            if (!$image) {
                $images = @(Get-ChildItem -LiteralPath $folder -Filter 'cover-*.png' -File -ErrorAction SilentlyContinue)
                if ($images.Count -eq 0) { continue }
                if ($images.Count -ne 1 -or $images[0].Name -notmatch '^cover-[a-f0-9]{32}\.png$' -or
                    (Get-FileHash -LiteralPath $images[0].FullName).Hash -ne $hash) { throw 'Unexpected viewer export.' }
                $image=$images[0]
                Write-Host "PASS original image handed off byte-for-byte ($($image.Length) bytes)"
            }
            if (!$owner) {
                foreach ($candidate in [RiffdenTestImage]::Windows()) {
                    if ($old -contains $candidate) { continue }
                    if (![RiffdenTestImage]::VisibleOwner($candidate)) { continue }
                    $found = Get-RiffdenViewerOwner $candidate $image.Name -Describe:($seen.Add($candidate))
                    if ($found -and $found -ne $desktop.Id) { $handle=$candidate; $owner=$found; break }
                }
            }
            if ($owner -and (Test-RiffdenViewerPixels $handle $image.Name $owner)) { return }
        } while ($timer.Elapsed.TotalSeconds -lt 18)
        throw "Viewer pixels not verified. Exported=$([bool]$image) identified_new_window=$([bool]$owner)"
    } finally {
        if ($owner -and (Get-RiffdenViewerOwner $handle $image.Name) -eq $owner) {
            [RiffdenTestImage]::Close($handle,$image.Name,$owner)
            Start-Sleep -Milliseconds 600
        }
        $null = Invoke-RiffdenCheck @('list','remove',$file)
        $null = Set-RiffdenTestSettings @{language='zh-CN'}
    }
}

Test-RiffdenImageViewer
