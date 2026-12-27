# Dot-sourced only by the isolated desktop regression. Post keyboard messages
# to the focus window of this test thread, never to the system input queue.
if (!$desktop -or $desktop.HasExited -or $desktop.MainModule.FileName -ne $gui -or
    [IO.Path]::GetDirectoryName($gui) -ne $run -or $runName -notmatch '^cli-desktop-[a-f0-9]{32}$') {
    throw 'Refusing to interact with a non-test application.'
}
if (!('RiffdenInputTest' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class RiffdenInputTest {
    [StructLayout(LayoutKind.Sequential)]
    struct Gui {
        public int Size,Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public int Left,Top,Right,Bottom;
    }
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint process);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref Gui info);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyW(uint code, uint type);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr key, IntPtr data);
    public static void Key(IntPtr hwnd, int expected, int key) {
        uint process;
        uint thread = GetWindowThreadProcessId(hwnd, out process);
        var gui = new Gui { Size = Marshal.SizeOf(typeof(Gui)) };
        if (thread == 0 || process != (uint)expected || !GetGUIThreadInfo(thread,ref gui) || gui.Focus == IntPtr.Zero ||
            GetWindowThreadProcessId(gui.Focus, out process) != thread || process != (uint)expected)
            throw new InvalidOperationException("Keyboard focus is outside the test window");
        if (key != 113 && key != 13 && key != 27) throw new ArgumentException("Unexpected key");
        int data = 1 | ((int)MapVirtualKeyW((uint)key,0) << 16);
        if (!PostMessageW(gui.Focus,0x100,(IntPtr)key,(IntPtr)data) ||
            !PostMessageW(gui.Focus,0x101,(IntPtr)key,(IntPtr)(data | unchecked((int)0xC0000000))))
            throw new InvalidOperationException("Cannot deliver a key to the test window");
    }
}
'@
}

function Find-RiffdenElement {
    param([string]$Name,[switch]$ById,[switch]$Invokable,[int]$Wait = 4500)
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $field = if ($ById) { [System.Windows.Automation.AutomationElement]::AutomationIdProperty }
        else { [System.Windows.Automation.AutomationElement]::NameProperty }
    $condition = [System.Windows.Automation.PropertyCondition]::new($field, $Name)
    if ($Invokable) {
        $condition = [System.Windows.Automation.AndCondition]::new($condition,
            [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::IsInvokePatternAvailableProperty,$true))
    }
    $scope = [System.Windows.Automation.TreeScope]::Descendants
    $window = Get-RiffdenTestWindow
    do {
        $item = $window.FindFirst($scope,$condition)
        if ($item -and $item.Current.ProcessId -eq $desktop.Id) { return $item }
        Start-Sleep -Milliseconds 80
    } while ($clock.ElapsedMilliseconds -lt $Wait)
    throw "Control '$Name' not found in test window."
}

function Invoke-RiffdenButton {
    param([string]$Name,[switch]$ById)
    $control = Find-RiffdenElement $Name -ById:$ById -Invokable
    if (!$control.Current.IsEnabled) { throw "Control '$Name' is disabled." }
    $control.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Invoke-RiffdenOverflow {
    param([string]$Name,[switch]$Exact)
    $menu = Find-RiffdenElement 'MoreButton' -ById
    $toggle = $null
    if ($menu.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern,[ref]$toggle)) {
        $toggle.Toggle()
    } else {
        $menu.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    }
    if ($Exact) { Invoke-RiffdenButton $Name }
    else { Invoke-RiffdenButton ($Name + [char]0x2026) }
}

function Test-RiffdenHistoryDialog {
    $path = Join-Path $run 'history dialog.wav'
    New-RiffdenTestWave -Path $path
    $null = Invoke-RiffdenCheck @('tags','set',$path,'--set','TITLE=Recorded One','--set','ARTIST=HistoryArtist',
        '--set','ALBUM=HistoryAlbum','--set','DATE=1991','--set','TRACKNUMBER=17','--set','DISCNUMBER=3')
    $null = Invoke-RiffdenCheck @('tags','set',$path,'--set','TITLE=Recorded Two')
    $hash = (Get-FileHash -LiteralPath $path).Hash
    $window = Get-RiffdenTestWindow
    $size = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle,$desktop.Id,'read')
    $transform = $window.GetCurrentPattern([System.Windows.Automation.TransformPattern]::Pattern)
    Invoke-RiffdenButton 'History'
    try {
        $null = Find-RiffdenElement 'Apply selected snapshot' -Invokable
        foreach ($label in 'Recorded at','Title','Artist','Album','Year','Track','Disc','Backup status',
                'Recorded One','HistoryArtist','HistoryAlbum','1991','17','3','Verified and ready to undo') {
            $null = Find-RiffdenElement $label
        }
        $texts = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Text))
        $comparison = @($texts | Where-Object { $_.Current.Name -like '*Before this save*Recorded One*Recorded Two*' })
        if (!$comparison.Count) { throw 'History did not show both stored values.' }
        $transform.Resize(860,620)
        Start-Sleep -Milliseconds 280
        $close = Find-RiffdenElement 'CloseButton' -Invokable -ById
        if ($close.Current.IsOffscreen) { throw 'Clipped history confirmation at narrow window size.' }
        Invoke-RiffdenButton 'CloseButton' -ById
        Start-Sleep -Milliseconds 300
    } finally {
        $transform.Resize($size.Width,$size.Height)
    }
    if ((Get-FileHash -LiteralPath $path).Hash -ne $hash) { throw 'Browsing history wrote tags.' }
    $null = Invoke-RiffdenCheck @('list','remove',$path)
    Write-Host 'PASS C06 live history columns, verified backup, recorded before and after values, reduced window size'
}

function Test-RiffdenDesktopPrompts {
    $probe = Join-Path $run 'prompt.wav'
    New-RiffdenTestWave -Path $probe
    $null = Invoke-RiffdenCheck @('tags','set',$probe,'--set','TITLE=Kept')
    $hash = (Get-FileHash -LiteralPath $probe).Hash
    $null = Invoke-RiffdenCheck @('editor','set','--set','TITLE=Draft')
    foreach ($action in 'cancel','remove','recycle') {
        if ($action -eq 'recycle') {
            Invoke-RiffdenOverflow 'Move to Recycle Bin'
            Invoke-RiffdenButton 'Move to Recycle Bin'
            Invoke-RiffdenButton 'Keep editing'
        } else {
            Invoke-RiffdenOverflow 'Remove all tags'
            if ($action -eq 'remove') {
                Invoke-RiffdenButton 'Continue'
                $null = Find-RiffdenElement 'Remove tags' -Invokable
            }
            Invoke-RiffdenButton 'Cancel'
        }
        Start-Sleep -Milliseconds 300
        $draft = Invoke-RiffdenCheck @('editor','get')
        if (!$draft.dirty -or $draft.fields.TITLE.value -ne 'Draft' -or (Get-FileHash -LiteralPath $probe).Hash -ne $hash) {
            throw "Cancelling prompt $action discarded edits or changed audio"
        }
    }
    $null = Invoke-RiffdenCheck @('editor','discard')
    $null = Invoke-RiffdenCheck @('list','remove',$probe)
    Write-Host 'PASS cancelling either remove-tags prompt or the recycle draft prompt preserves edits and audio'
}

function Test-RiffdenRecycle {
    # One self-created file in this run. Never enumerate paths for deletion,
    # empty the Recycle Bin, or restore an item from any other location.
    $stem = 'riffden-' + [Guid]::NewGuid().ToString('N')
    $probe = Join-Path $run ($stem + '.wav')
    $side = Join-Path $run ($stem + '.lrc')
    New-RiffdenTestWave -Path $probe
    [IO.File]::WriteAllText($side,'unchanged')
    $null = Invoke-RiffdenCheck @('list','import',$probe)
    $null = Invoke-RiffdenCheck @('list','select',$probe)
    $read = Invoke-RiffdenCheck @('tags','read',$probe,'--versioned-preview')
    $versions = @{}
    $versions[$probe] = $read.source_version
    $request = Join-Path $run 'recycle-guard.json'
    [IO.File]::WriteAllText($request,(@{source_versions=$versions} | ConvertTo-Json -Depth 4),[Text.UTF8Encoding]::new($false))
    # Replace only the test fixture at the same path after selection.
    $next = Join-Path $run ($stem+'-new.wav')
    New-RiffdenTestWave -Path $next -Seconds 2
    [IO.File]::Replace($next,$probe,(Join-Path $run ($stem + '.bak')))
    $digest = (Get-FileHash -LiteralPath $probe).Hash
    $size = (Get-Item -LiteralPath $probe).Length
    $stale = Invoke-RiffdenCheck @('--mode','headless','files','recycle',$probe,'--input',$request) -FullResponse
    if ($stale.ok -or $stale.data.failed[0].code -ne 'stale_preview' -or (Get-FileHash -LiteralPath $probe).Hash -ne $digest) {
        throw 'Unaccepted version sent to the Recycle Bin.'
    }
    $stale = Invoke-RiffdenCheck @('files','recycle','--selected') -FullResponse
    if ($stale.ok -or $stale.data.failed[0].code -ne 'stale_preview' -or (Get-FileHash -LiteralPath $probe).Hash -ne $digest) {
        throw 'Changed desktop selection sent to the Recycle Bin.'
    }
    $null = Invoke-RiffdenCheck @('list','refresh','--selected-only')
    $selected = Invoke-RiffdenCheck @('list','selected')
    if ($selected.files.Count -ne 1 -or $selected.files[0].path -ne $probe -or (Get-FileHash -LiteralPath $probe).Hash -ne $digest) {
        throw 'Only the new, verified synthetic file may be recycled.'
    }
    if ($Hosted) {
        $null = Invoke-RiffdenCheck @('list','remove',$probe)
        if ((Get-FileHash -LiteralPath $probe).Hash -ne $digest -or [IO.File]::ReadAllText($side) -ne 'unchanged') {
            throw 'A rejected recycle or list removal changed the audio or its sidecar.'
        }
        Write-Host 'PASS stale desktop and headless recycle requests rejected, refreshed selection verified, audio and lyrics retained'
        return
    }
    Invoke-RiffdenOverflow 'Move to Recycle Bin'
    Invoke-RiffdenButton 'Move to Recycle Bin'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 150
        $list = Invoke-RiffdenCheck @('list','get') -AllowBusy
        if ($list -and $list.files.path -notcontains $probe -and !(Test-Path -LiteralPath $probe)) { break }
    } while ($clock.Elapsed.TotalSeconds -lt 10)
    if (Test-Path -LiteralPath $probe) {
        $msg = (Invoke-RiffdenCheck @('window','status')).error
        throw "Windows did not confirm recycling the synthetic file. $msg"
    }
    $shell = New-Object -ComObject Shell.Application
    $bin = $shell.NameSpace(10)
    $clock.Restart()
    $restored = $false
    do {
        $items = $bin.Items()
        foreach ($item in $items) {
            if ($item.Name -notin $stem,($stem+'.wav')) { continue }
            if ($item.ExtendedProperty('System.Recycle.DeletedFrom') -ne $run -or [long]$item.Size -ne $size) { continue }
            if (Test-Path -LiteralPath $probe) { throw 'Restore destination now occupied.' }
            $item.InvokeVerb('undelete')
            $restored = $true
            break
        }
        if (!$restored) { Start-Sleep -Milliseconds 200 }
    } while (!$restored -and $clock.Elapsed.TotalSeconds -lt 8)
    $clock.Restart()
    while ($restored -and !(Test-Path -LiteralPath $probe) -and $clock.Elapsed.TotalSeconds -lt 8) { Start-Sleep -Milliseconds 150 }
    if (!$restored -or !(Test-Path -LiteralPath $probe) -or (Get-FileHash -LiteralPath $probe).Hash -ne $digest) {
        throw "Cannot verify recovery of generated $stem.wav from the Windows Recycle Bin."
    }
    if ($null -eq $list -or $list.files.path -contains $probe -or $list.selected.Count -ne 0 -or
        [IO.File]::ReadAllText($side) -ne 'unchanged') { throw 'Stale list, selection, or altered sidecar after recycling.' }
    Write-Host 'PASS stale desktop and CLI recycle blocked, confirmed WinUI recycle, list removal, lyric retained, exact shell restore'
}

function Test-RiffdenDesktopInput {
    $one = Join-Path $run 'first input.wav'
    $two = Join-Path $run 'second input.wav'
    $renamed = Join-Path $run 'inline.wav'
    New-RiffdenTestWave -Path $one
    New-RiffdenTestWave -Path $two
    $null = Set-RiffdenTestSettings @{language='en-US'}
    $null = Invoke-RiffdenCheck @('tags','set',$one,'--set','ARTIST=Amber')
    $null = Invoke-RiffdenCheck @('tags','set',$two,'--set','ARTIST=Cobalt')
    $null = Invoke-RiffdenCheck @('list','select',$one,$two)
    Invoke-RiffdenButton 'Existing values'
    Invoke-RiffdenButton 'Cobalt'
    $draft = Invoke-RiffdenCheck @('editor','get')
    if (!$draft.dirty -or $draft.fields.ARTIST.mode -ne 'write' -or $draft.fields.ARTIST.value -ne 'Cobalt' -or
        $draft.fields.ALBUM.mode -ne 'keep') { throw 'Choosing an existing value changed the wrong field.' }
    $null = Invoke-RiffdenCheck @('editor','save')
    foreach ($name in $one,$two) {
        $value = Invoke-RiffdenCheck @('tags','read',$name)
        if ($value.tags.ARTIST[0] -ne 'Cobalt') { throw 'Existing value not written to each test track.' }
    }
    Write-Host 'PASS C05 live existing value menu, multi-file save and readback'
    $null = Invoke-RiffdenCheck @('list','select',$one)
    $side = [IO.Path]::ChangeExtension($one,'lrc')
    [IO.File]::WriteAllText($side,'fixture')
    $hash = (Get-FileHash -LiteralPath $one).Hash
    foreach ($key in 27,13) {
        $list = Find-RiffdenElement 'FileList' -ById
        $items = $list.GetCurrentPattern([System.Windows.Automation.SelectionPattern]::Pattern).Current.GetSelection()
        if ($items.Count -ne 1) { throw 'Expected one selected test row for F2.' }
        $items[0].SetFocus()
        [RiffdenInputTest]::Key($desktop.MainWindowHandle,$desktop.Id,113)
        $text = Find-RiffdenElement 'Renaming files'
        $text.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue('inline')
        if (!$text.Current.HasKeyboardFocus) { $text.SetFocus() }
        [RiffdenInputTest]::Key($desktop.MainWindowHandle,$desktop.Id,$key)
        if ($key -eq 27) {
            Start-Sleep -Milliseconds 240
            if (!(Test-Path -LiteralPath $one) -or (Test-Path -LiteralPath $renamed)) { throw 'Escape changed the file.' }
        }
    }
    $null = Wait-RiffdenFiles @($renamed)
    $lyrics = [IO.Path]::ChangeExtension($renamed,'lrc')
    if ((Test-Path -LiteralPath $one) -or (Test-Path -LiteralPath $side) -or
        (Get-FileHash -LiteralPath $renamed).Hash -ne $hash -or [IO.File]::ReadAllText($lyrics) -ne 'fixture') {
        throw 'Inline rename changed the audio or missed its sidecar.'
    }
    Write-Host 'PASS C16 live F2 cancel and commit, unchanged audio, list path and lyric sidecar'
    $null = Invoke-RiffdenCheck @('list','remove',$renamed,$two)
    Test-RiffdenHistoryDialog
    Test-RiffdenDesktopPrompts
    if ($Recycle -or $Hosted) { Test-RiffdenRecycle }
    $null = Set-RiffdenTestSettings @{language='zh-CN'}
}
