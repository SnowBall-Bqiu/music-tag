# Invoked exclusively inside the hosted first-run test, for an isolated window
# whose process, path and UIA notice controls have already been checked.
param([Parameter(Mandatory)][ValidateSet('start','end')][string]$Phase)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$Hosted -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $Choice -ne 'Confirm' -or $runName -notmatch '^cli-desktop-[a-f0-9]{32}$' -or
    $run -ne (Join-Path $build $runName) -or $gui -ne (Join-Path $run 'MusicTag.WinUI.exe')) {
    throw 'Only the disposable hosted copyright notice is eligible'
}
if (!('RiffdenNoticeCapture' -as [type])) {
    Add-Type -AssemblyName System.Drawing
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class RiffdenNoticeCapture {
    [StructLayout(LayoutKind.Sequential)] struct Rect {public int L,T,R,B;}
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd,out Rect r);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr hwnd,IntPtr hdc,uint flag);
    static bool Own(IntPtr hwnd,int owner) {
        uint pid;
        return owner>0 && hwnd!=IntPtr.Zero && GetWindowThreadProcessId(hwnd,out pid)!=0 && pid==(uint)owner;
    }
    public static int[] Bounds(IntPtr hwnd,int owner) {
        IntPtr old=SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            Rect rect;
            if (!Own(hwnd,owner) || !GetWindowRect(hwnd,out rect)) throw new InvalidOperationException();
            return new[] {rect.R-rect.L,rect.B-rect.T};
        } finally {if(old!=IntPtr.Zero)SetThreadDpiAwarenessContext(old);}
    }
    public static bool Print(IntPtr hwnd,int owner,IntPtr dc) {
        return Own(hwnd,owner) && PrintWindow(hwnd,dc,2) && Own(hwnd,owner);
    }
}
'@
}
# Capture the notice window alone, never a region of the desktop.
Start-Sleep -Milliseconds 700
$desktop.Refresh()
$handle = $desktop.MainWindowHandle
if ($desktop.HasExited -or $desktop.MainModule.FileName -ne $gui -or !$handle -or
    $dialog.Current.NativeWindowHandle -ne $handle.ToInt64() -or $dialog.Current.ProcessId -ne $desktop.Id -or
    $confirm.Current.ProcessId -ne $desktop.Id -or $confirm.Current.AutomationId -ne 'UsageNoticeConfirm' -or
    $confirm.Current.IsEnabled -ne ($Phase -eq 'end')) { throw 'Notice window or control changed' }
$w,$h = [RiffdenNoticeCapture]::Bounds($handle, $desktop.Id)
if ($w -lt 360 -or $h -lt 320 -or $w * $h -gt 15000000) { throw 'Unexpected notice size' }
$bitmap = [Drawing.Bitmap]::new($w, $h)
try {
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $dc = $graphics.GetHdc()
        try {
            if (![RiffdenNoticeCapture]::Print($handle, $desktop.Id, $dc)) { throw 'Notice rendering unavailable' }
        } finally { $graphics.ReleaseHdc($dc) }
    } finally { $graphics.Dispose() }
    $language = if ($NoticeOnly) { 'en-US' } else { 'zh-CN' }
    $folder = Join-Path $build 'notice-preview'
    $null = [IO.Directory]::CreateDirectory($folder)
    $file = Join-Path $folder "notice-$language-$Phase.png"
    $bitmap.Save($file, [Drawing.Imaging.ImageFormat]::Png)
    Write-Host "Saved $language $Phase notice at $w x $h"
} finally { $bitmap.Dispose() }
