# Run in the test application only. Exercise the real Win32 popup and close
# handler without manipulating the notification area or global mouse position.
if (!$desktop -or $desktop.HasExited -or $desktop.MainModule.FileName -ne $gui -or
    [IO.Path]::GetDirectoryName($gui) -ne $run -or $runName -notmatch '^cli-desktop-[a-f0-9]{32}$') {
    throw 'Tray checks require the isolated GUI.'
}
if (!('RiffdenTestTray' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class RiffdenTestTray {
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint process);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowExW(
        IntPtr parent, IntPtr child, string className, string name);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h,uint message,IntPtr w,IntPtr l,uint flags,uint timeout,out IntPtr result);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetMenuStringW(
        IntPtr menu,uint item,System.Text.StringBuilder label,int length,uint flags);
    [DllImport("oleacc.dll")] static extern int AccessibleObjectFromWindow(IntPtr h, uint obj,
        ref Guid iid,[MarshalAs(UnmanagedType.Interface)] out object accessible);
    public static object ExitPopup(IntPtr h, int expected) {
        IntPtr menu;
        if (h==IntPtr.Zero || FindMenu(expected)!=h ||
            SendMessageTimeoutW(h,0x01E1,IntPtr.Zero,IntPtr.Zero,3,2000,out menu)==IntPtr.Zero ||
            menu==IntPtr.Zero || GetMenuItemCount(menu)!=3) throw new InvalidOperationException("No test popup");
        var open = new System.Text.StringBuilder(64);
        var exit = new System.Text.StringBuilder(64);
        GetMenuStringW(menu,1,open,64,0);
        GetMenuStringW(menu,2,exit,64,0);
        if (!open.ToString().Contains("Riffden") || exit.ToString()!="Exit")
            throw new InvalidOperationException("Unexpected menu labels");
        object accessible;
        var iid = new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");
        int status = AccessibleObjectFromWindow(h,0xfffffffc,ref iid,out accessible);
        Marshal.ThrowExceptionForHR(status);
        return accessible;
    }
    public static void Open(IntPtr h, int expected) {
        uint process;
        if (GetWindowThreadProcessId(h,out process)==0 || process!=(uint)expected)
            throw new InvalidOperationException("Wrong test window");
        // Deliver WM_RBUTTONUP to the app's own Shell_NotifyIcon callback.
        if (!PostMessageW(h,0x8000+84,(IntPtr)1,(IntPtr)0x0205))
            throw new InvalidOperationException("Cannot open test popup");
    }
    public static IntPtr FindMenu(int expected) {
        IntPtr h = IntPtr.Zero;
        while ((h=FindWindowExW(IntPtr.Zero,h,"#32768",null)) != IntPtr.Zero) {
            uint process;
            if (GetWindowThreadProcessId(h,out process)!=0 && process==(uint)expected) return h;
        }
        return IntPtr.Zero;
    }
}
'@
}

function Invoke-RiffdenTrayExit {
    $null = Get-RiffdenTestWindow
    $handle = $desktop.MainWindowHandle
    $null = Invoke-RiffdenCheck @('window','hide')
    $checkDraft = Invoke-RiffdenCheck @('editor','get')
    Write-Host "Before tray exit hidden=true dirty=$($checkDraft.dirty) draft=$($checkDraft.fields.TITLE.value -eq 'TrayDraft')"
    if ([RiffdenTestTray]::FindMenu($desktop.Id) -ne [IntPtr]::Zero) { throw 'Another test menu is open' }
    [RiffdenTestTray]::Open($handle,$desktop.Id)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 80
        $menu = [RiffdenTestTray]::FindMenu($desktop.Id)
    } while (!$menu.ToInt64() -and $timer.ElapsedMilliseconds -lt 4000)
    if (!$menu.ToInt64()) { throw 'Test tray menu did not appear' }
    $popup = [RiffdenTestTray]::ExitPopup($menu, $desktop.Id)
    if ($popup.accName(3) -ne 'Exit' -or $popup.accChildCount -ne 3 -or
        [RiffdenTestTray]::FindMenu($desktop.Id) -ne $menu) { throw 'Unexpected accessibility menu' }
    $popup.accDoDefaultAction(3)
    $timer.Restart()
    do {
        Start-Sleep -Milliseconds 80
        if ($desktop.HasExited) { return }
        $desktop.Refresh()
        $popupClosed = [RiffdenTestTray]::FindMenu($desktop.Id) -eq [IntPtr]::Zero
        if ($popupClosed -and $desktop.MainWindowHandle -eq $handle) { return }
    } while ($timer.ElapsedMilliseconds -lt 4000)
    throw "Exit did not restore or close the hidden test window. ClosedMenu=$popupClosed"
}

function Test-RiffdenTrayExit {
    $previousSettings = Invoke-RiffdenCheck @('settings','get')
    $null = Set-RiffdenTestSettings @{language='en-US';always_show_tray_icon=$true;minimize_to_tray=$true}
    $other = Join-Path $run 'parked test.wav'
    New-RiffdenTestWave -Path $other
    $null = Invoke-RiffdenCheck @('list','import',$other)
    $null = Invoke-RiffdenCheck @('list','select',$track)
    $hash = (Get-FileHash -LiteralPath $track).Hash
    $null = Invoke-RiffdenCheck @('editor','set','--set','TITLE=TrayDraft')
    Invoke-RiffdenTrayExit
    Start-Sleep -Milliseconds 450
    if ($desktop.HasExited) {throw "Tray exit bypassed the draft dialog. Process exit code $($desktop.ExitCode)"}
    $desktop.Refresh()
    Write-Host "Visible after menu=$($desktop.MainWindowHandle -ne [IntPtr]::Zero)"
    Invoke-RiffdenButton 'Keep editing'
    Start-Sleep -Milliseconds 250
    $draft = Invoke-RiffdenCheck @('editor','get')
    if (!$draft.dirty -or $draft.fields.TITLE.value -ne 'TrayDraft' -or (Get-FileHash -LiteralPath $track).Hash -ne $hash) {
        throw 'Cancelled tray exit lost the draft or changed the file.'
    }
    $null = Invoke-RiffdenCheck @('list','select',$other,'--draft','preserve')
    $parked = Invoke-RiffdenCheck @('editor','get')
    if (!$parked.preserved_selections.Count) { throw 'Expected an inactive draft.' }
    Invoke-RiffdenTrayExit
    Start-Sleep -Milliseconds 300
    if ($desktop.HasExited) { throw 'Tray exit bypassed inactive drafts' }
    $primary = Find-RiffdenElement 'PrimaryButton' -ById
    $secondary = Find-RiffdenElement 'SecondaryButton' -ById
    if ($primary.Current.Name -ne 'Restore selection' -or $secondary.Current.Name -ne 'Discard all and close') {
        throw 'Expected the inactive draft confirmation.'
    }
    Invoke-RiffdenButton 'CloseButton' -ById
    Start-Sleep -Milliseconds 300
    $null = Invoke-RiffdenCheck @('list','select',$track)
    $restored = Invoke-RiffdenCheck @('editor','get')
    if (!$restored.dirty -or $restored.fields.TITLE.value -ne 'TrayDraft' -or
        (Get-FileHash -LiteralPath $track).Hash -ne $hash) { throw 'Lost inactive draft' }
    $null = Invoke-RiffdenCheck @('editor','discard')
    $null = Invoke-RiffdenCheck @('list','remove',$other)
    Invoke-RiffdenTrayExit
    if (!$desktop.WaitForExit(10000) -or $desktop.ExitCode) { throw 'Tray exit did not shut down cleanly.' }
    $null = Set-RiffdenTestSettings @{language=$previousSettings.language;always_show_tray_icon=$previousSettings.always_show_tray_icon
        minimize_to_tray=$previousSettings.minimize_to_tray} -Headless
    Start-RiffdenTestWindow @($track)
    $null = Wait-RiffdenFiles @($track)
    if ((Get-FileHash -LiteralPath $track).Hash -ne $hash) { throw 'Tray exit changed the file.' }
    Write-Host 'PASS tray callback, native Exit menu, cancel with active and parked drafts, clean exit, relaunch and unchanged audio'
}

Test-RiffdenTrayExit
