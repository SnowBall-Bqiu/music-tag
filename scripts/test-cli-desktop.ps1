# Optional Windows desktop test. Run after publishing the Windows x64 portable build.
# For windows-2025 use -Hosted -NoticeOnly and -Hosted -Extended in separate steps.
# The latter can be split into -HostedGroup Batch, Input and Layout. Each group
# starts its own packaged WinUI process and exercises the real first-run dialog.
[CmdletBinding()]
param(
    [string]$PackageDirectory, [switch]$Explorer, [switch]$Extended, [switch]$Recycle,
    [switch]$Platform, [switch]$NoticeOnly, [switch]$Hosted,
    [ValidateSet('All','Batch','Input','Layout')][string]$HostedGroup = 'All'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT') { throw 'This check requires a Windows desktop session.' }
if (($Recycle -or $Platform) -and !$Extended) { throw '-Recycle and -Platform require -Extended.' }
if ($PSBoundParameters.ContainsKey('HostedGroup') -and (!$Hosted -or !$Extended -or $NoticeOnly)) {
    throw '-HostedGroup requires -Hosted -Extended without -NoticeOnly.'
}
if ($Hosted) {
    if (!$PackageDirectory) { throw '-Hosted requires -PackageDirectory pointing to the extracted ZIP.' }
    if ($Explorer -or $Recycle -or $Platform) { throw 'Run -Explorer, -Recycle and -Platform in a separate full desktop session.' }
    if ($Extended -and $NoticeOnly) { throw 'Use separate hosted steps for -NoticeOnly and -Extended.' }
}

function Write-RiffdenHostedReport([string]$Message) {
    Write-Host $Message
    if ($env:GITHUB_ACTIONS -eq 'true' -and $env:GITHUB_STEP_SUMMARY) {
        Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $Message -Encoding utf8
    }
}

if ($Hosted) {
    $suite = if ($NoticeOnly) { 'English notice' } elseif ($Extended) { $HostedGroup } else { 'Core' }
    Write-RiffdenHostedReport "### Riffden hosted WinUI - $suite"
    Write-Host "Windows session=$([Diagnostics.Process]::GetCurrentProcess().SessionId) interactive=$([Environment]::UserInteractive)"
    if (!$NoticeOnly) {
        Write-RiffdenHostedReport '- NOT RUN on hosted Windows (physical displays): dual-monitor hardware and mixed physical DPI transitions.'
        Write-RiffdenHostedReport '- NOT RUN on hosted Windows (desktop shell): tray hide, restore and context menu, Explorer selection, actual Recycle Bin deletion and recovery.'
        Write-RiffdenHostedReport '- NOT RUN on hosted Windows (external applications and devices): associated image viewer, audio playback, seek, pause and codec timing.'
    }
}
if (!$PackageDirectory) {
    $last = Get-ChildItem -Directory -LiteralPath (Join-Path $PSScriptRoot '..\dist\releases') |
        Where-Object { (Test-Path -LiteralPath "$($_.FullName).zip.sha256") -and (Test-Path -LiteralPath (Join-Path $_.FullName 'MusicTag.WinUI.exe')) } |
        Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1
    if (!$last) { throw 'Build the Windows package first or use -PackageDirectory.' }
    $PackageDirectory = $last.FullName
}
$package = (Resolve-Path -LiteralPath $PackageDirectory).ProviderPath
$build = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\.build'))
$null = [IO.Directory]::CreateDirectory($build)
if ((Get-Item -LiteralPath $build).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw 'Expected .build to be a local project directory.'
}
$runName = 'cli-desktop-' + [Guid]::NewGuid().ToString('N')
$run = Join-Path $build $runName
$cli = Join-Path $run 'music-tag-cli.exe'
$track = Join-Path $run ("test " + [char]0x97f3 + [char]0x4e50 + '.wav')
$forwardedName = 'test ' + [char]0x53cc + [char]0x58f0 + '.tak'
$forwardedDir = Join-Path $run ('forwarded #' + [char]0x66f2 + ' 100%')
$tak = Join-Path $forwardedDir $forwardedName
$desktop = $null
$forwarder = $null

function Copy-RiffdenRuntime {
    # Copy only executable dependencies and named resources, never portable user data.
    $files = Get-ChildItem -LiteralPath $package -File | Where-Object {
        $_.Extension -in '.dll', '.winmd', '.pri', '.xbf' -or
        $_.Name -in 'MusicTag.WinUI.exe', 'music-tag-cli.exe', 'MusicTag.WinUI.deps.json',
            'MusicTag.WinUI.runtimeconfig.json', 'WindowsAppRuntime.png',
            'COPYRIGHT.md','COPYRIGHT.en.md','PRIVACY.md','LICENSE','THIRD-PARTY-NOTICES.txt','DEPENDENCIES.txt' -or
        $_.Name -like 'workloads*.json'
    }
    foreach ($file in $files) { Copy-Item -LiteralPath $file.FullName -Destination $run }
    foreach ($asset in 'Assets\Riffden.png', 'Assets\Riffden.ico', 'Microsoft.UI.Xaml\Assets\map.html',
            'Microsoft.UI.Xaml\Assets\NoiseAsset_256x256_PNG.png', 'NpuDetect\NPUDetect.dll') {
        $from = Join-Path $package $asset
        if (Test-Path -LiteralPath $from -PathType Leaf) {
            $target = Join-Path $run $asset
            $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
            Copy-Item -LiteralPath $from -Destination $target
        }
    }
    foreach ($locale in Get-ChildItem -LiteralPath $package -Directory) {
        if ($locale.Name -notmatch '^[a-z]{2,3}(-[a-z]{2,4}){1,2}$') { continue }
        $target = Join-Path $run $locale.Name
        $null = [IO.Directory]::CreateDirectory($target)
        Get-ChildItem -LiteralPath $locale.FullName -File -Filter '*.dll.mui' |
            Copy-Item -Destination $target
    }
}

function New-RiffdenTestWave {
    param([string]$Path = $track, [int]$Seconds = 1)
    # Mono, signed 16-bit PCM at 16 kHz.
    $length = 32000 * $Seconds
    $writer = [IO.BinaryWriter]::new([IO.File]::Create($Path))
    try {
        $writer.Write([Text.Encoding]::ASCII.GetBytes('RIFF'))
        $writer.Write([int]($length + 36))
        $writer.Write([Text.Encoding]::ASCII.GetBytes('WAVEfmt '))
        $writer.Write([int]16)
        $writer.Write([int16]1)
        $writer.Write([int16]1)
        $writer.Write([int]16000)
        $writer.Write([int]32000)
        $writer.Write([int16]2)
        $writer.Write([int16]16)
        $writer.Write([Text.Encoding]::ASCII.GetBytes('data'))
        $writer.Write([int]$length)
        $writer.Write([byte[]]::new($length))
    } finally { $writer.Dispose() }
}

function Assert-RiffdenReceipt {
    param($Response)
    $name = $Response.command
    $spec = $catalog[$name]
    if (!$spec) { throw "Unregistered CLI command $name" }
    $value = $Response.data
    if ($spec.data_type -eq 'array') {
        if ($value -isnot [array]) { throw "Expected array from $name" }
        foreach ($row in $value) {
            if ($spec.PSObject.Properties['one_of_item_fields']) {
                Assert-RiffdenVariant $name $row $spec.one_of_item_fields
            } elseif (!$row.PSObject.Properties['error'] -or !$row.error) {
                Assert-RiffdenFields $name $row $spec.item_fields
            }
        }
    } else {
        if ($value -isnot [pscustomobject]) { throw "Expected object from $name" }
        $alternative = $false
        if ($spec.PSObject.Properties['alternatives']) {
            foreach ($form in $spec.alternatives) {
                $matchesForm = $true
                foreach ($key in $form.PSObject.Properties.Name) {
                    if (!$value.PSObject.Properties[$key] -or $value.$key -ne $form.$key) { $matchesForm = $false }
                }
                if ($matchesForm) { $alternative = $true }
            }
        }
        if (!$alternative -or $value.PSObject.Properties['summary']) {
            if ($spec.PSObject.Properties['fields']) { Assert-RiffdenFields $name $value $spec.fields }
            if ($spec.PSObject.Properties['one_of_fields']) { Assert-RiffdenVariant $name $value $spec.one_of_fields }
            if ($spec.PSObject.Properties['desktop_fields'] -and $Response.mode -eq 'desktop') {
                Assert-RiffdenFields $name $value $spec.desktop_fields
            }
            if ($spec.PSObject.Properties['summary_fields']) {
                Assert-RiffdenFields "$name summary" $value.summary $spec.summary_fields
            }
        }
    }
    $null = $checkedOperations.Add($name)
}

function Assert-RiffdenFields {
    param([string]$Name, $Value, $Fields)
    foreach ($key in $Fields) {
        if (!$Value.PSObject.Properties[$key]) {
            throw "$Name did not return $key. Received $($Value.PSObject.Properties.Name -join ', ')"
        }
    }
}

function Assert-RiffdenVariant {
    param([string]$Name, $Value, $Variants)
    foreach ($fields in $Variants) {
        $missing = @($fields | Where-Object { !$Value.PSObject.Properties[$_] })
        if ($missing.Count -eq 0) { return }
    }
    throw "$Name returned an unsupported result with fields $($Value.PSObject.Properties.Name -join ', ')"
}

function Invoke-RiffdenCheck {
    param(
        [string[]]$Arguments,
        [int]$ExpectedExit = 0,
        [switch]$AllowBusy,
        [switch]$FullResponse,
        [int]$TimeoutSeconds = 30,
        [ValidateSet('desktop', 'headless')][string]$ExpectedMode = 'desktop'
    )
    $start = [Diagnostics.ProcessStartInfo]::new($cli)
    $start.WorkingDirectory = $run
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    # Windows PowerShell also supports Arguments. All test arguments are fixed
    # words or regular file paths, and no shell handles the resulting command.
    $start.Arguments = ($Arguments | ForEach-Object { '"' + $_ + '"' }) -join ' '
    $client = [Diagnostics.Process]::Start($start)
    try {
        $stdout = $client.StandardOutput.ReadToEndAsync()
        if (-not $client.WaitForExit($TimeoutSeconds * 1000)) {
            $client.Kill()
            throw "CLI timeout for $Arguments"
        }
        $body = $stdout.GetAwaiter().GetResult()
        $response = ConvertFrom-Json -InputObject $body
        if ($response.PSObject.Properties['data'] -and $null -ne $response.data) { Assert-RiffdenReceipt $response }
        if ($FullResponse) { return $response }
        if ($AllowBusy -and $client.ExitCode -eq 4 -and $response.error.code -eq 'busy') { return $null }
        if ($client.ExitCode -ne $ExpectedExit) { throw "CLI failed for $Arguments ($($client.ExitCode)): $body" }
        if ($Arguments[0] -ne 'desktop' -and $response.mode -ne $ExpectedMode) { throw "Unexpected execution mode for $Arguments" }
        if ($ExpectedExit -ne 0) { return $response.error }
        return $response.data
    } finally { $client.Dispose() }
}

function Test-RiffdenRename {
    $task = (Invoke-RiffdenCheck @('task', 'begin')).task_id
    $active = @('--task', $task)
    $sidecar = [IO.Path]::ChangeExtension($tak, 'lrc')
    [IO.File]::WriteAllText($sidecar, '[00:00.00]Hello')
    $preview = Invoke-RiffdenCheck ($active + @('rename', 'preview', $tak, '--pattern', 'Renamed', '--sidecars'))
    $request = Join-Path $run 'rename.json'
    [IO.File]::WriteAllText($request, (@{items = @($preview)} | ConvertTo-Json -Depth 10), [Text.UTF8Encoding]::new($false))
    $result = Invoke-RiffdenCheck ($active + @('rename', 'apply', '--input', $request, '--sidecars'))
    $renamed = Join-Path $forwardedDir 'Renamed.tak'
    $list = Invoke-RiffdenCheck ($active + @('list', 'get'))
    if ($list.files.path -notcontains $renamed -or $list.files.path -contains $tak -or
        !(Test-Path -LiteralPath (Join-Path $forwardedDir 'Renamed.lrc'))) { throw 'Desktop rename did not follow the audio and lyrics.' }
    if ($Explorer) {
        $shell = New-Object -ComObject Shell.Application
        $existingHandles = @($shell.Windows() | ForEach-Object { try { $_.HWND } catch { } })
        $opened = Invoke-RiffdenCheck ($active + @('window', 'folder', $renamed))
        if ($opened.directory -ne $forwardedDir) { throw 'Wrong parent sent to Explorer.' }
        $null = Invoke-RiffdenCheck ($active + @('window', 'locate', $renamed))
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $located = $false
        do {
            Start-Sleep -Milliseconds 200
            foreach ($folder in $shell.Windows()) {
                try {
                    if ($folder.Document.Folder.Self.Path -ne $forwardedDir) { continue }
                    if ($folder.Document.SelectedItems().Item(0).Path -ne $renamed) { continue }
                    $located = $true
                    if ($existingHandles -notcontains $folder.HWND) { $folder.Quit() }
                    break
                } catch { continue }
            }
        } until ($located -or $timer.Elapsed.TotalSeconds -gt 10)
        if (!$located) { throw 'Explorer did not select the renamed file.' }
        Write-Host 'PASS Explorer selected the exact file in the isolated test folder'
    }
    $null = Invoke-RiffdenCheck ($active + @('batch', 'undo', $result.operation_id))
    $list = Invoke-RiffdenCheck ($active + @('list', 'get'))
    if ($list.files.path -notcontains $tak -or $list.files.path -contains $renamed -or
        !(Test-Path -LiteralPath $sidecar) -or (Get-FileHash -LiteralPath $tak).Hash -ne $originalTak) {
        throw 'Desktop undo did not restore list, audio or lyrics.'
    }
    $null = Invoke-RiffdenCheck @('task', 'end', $task)
    Write-Host 'PASS desktop rename and batch undo update the live list and sidecars'
}

function Invoke-RiffdenTestNotice {
    param([ValidateSet('Confirm','Exit','Close','CloseAtEnd','Local')][string]$Choice)
    # Never target an installed application. Only exercise the fresh isolated fixture.
    if ($runName -notmatch '^cli-desktop-[a-f0-9]{32}$' -or $run -ne (Join-Path $build $runName) -or
        $gui -ne (Join-Path $run 'MusicTag.WinUI.exe')) {
        throw 'Unexpected notice test process'
    }
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $scope = [System.Windows.Automation.TreeScope]::Descendants
    $property = [System.Windows.Automation.AutomationElement]::AutomationIdProperty
    # The buttons can be visible to UI Automation before the ScrollView has
    # arranged its text. Require the full, locked view in the original deadline.
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $canScroll = [System.Windows.Automation.AutomationElement]::IsScrollPatternAvailableProperty
    $waiting = [Collections.Generic.HashSet[string]]::new()
    $ready = $false
    $pending = 'window'
    $ids = @('Confirm','Local','Exit','Contact','Scroll','FirstLine','LastLine')
    do {
        Start-Sleep -Milliseconds 120
        $desktop.Refresh()
        if ($desktop.HasExited) { throw "Desktop exited before confirmation ($($desktop.ExitCode))" }
        if ($desktop.MainWindowHandle -eq [IntPtr]::Zero -or $null -eq $desktop.MainModule) { continue }
        if ($desktop.MainModule.FileName -ne $gui) { throw 'Notice belongs to another program' }
        try {
            $dialog = [System.Windows.Automation.AutomationElement]::FromHandle($desktop.MainWindowHandle)
            if (!$dialog -or $dialog.Current.ProcessId -ne $desktop.Id) { throw 'Unexpected notice window' }
            $controls = @{}
            foreach ($id in $ids) {
                $condition = [System.Windows.Automation.PropertyCondition]::new($property, "UsageNotice$id")
                $element = $dialog.FindFirst($scope,$condition)
                if (!$element) { continue }
                if ($element.Current.ProcessId -ne $desktop.Id) { throw "Unexpected notice control $id" }
                if ($id -in 'Confirm','Local' -and $element.Current.IsEnabled) {
                    throw "$id enabled before reading the declaration"
                }
                $controls[$id] = $element
            }
            $pending = @($ids | Where-Object { !$controls.ContainsKey($_) }) -join ','
            if (!$pending) {
                $confirm = $controls.Confirm
                $localButton = $controls.Local
                $exitButton = $controls.Exit
                $contact = $controls.Contact
                $first = $controls.FirstLine
                $last = $controls.LastLine
                $scroll = $controls.Scroll
                $presenter = $scroll.FindFirst([System.Windows.Automation.TreeScope]::Subtree,
                    [System.Windows.Automation.PropertyCondition]::new($canScroll,$true))
                if ($first.Current.IsOffscreen -or $first.Current.BoundingRectangle.Height -le 0) {
                    $pending = 'first-line layout'
                } elseif ($first.Current.Name -notlike '*Riffden*' -or $last.Current.Name -notlike '*API*') {
                    $pending = 'statement text'
                } elseif ($contact.Current.Name -notlike '*report@bqiu.net*') {
                    $pending = 'contact'
                } elseif ($confirm.Current.IsOffscreen -or $localButton.Current.IsOffscreen -or
                    $exitButton.Current.IsOffscreen -or !$exitButton.Current.IsEnabled) {
                    $pending = 'action buttons'
                } elseif (!$presenter) {
                    $pending = 'scroll presenter'
                } else {
                    if ($presenter.Current.ProcessId -ne $desktop.Id) { throw 'Unexpected scroll presenter' }
                    $pattern = $presenter.GetCurrentPattern([System.Windows.Automation.ScrollPattern]::Pattern)
                    if ($pattern.Current.VerticallyScrollable) { $ready = $true; break }
                    $pending = 'scroll extent'
                }
            }
        } catch [System.Windows.Automation.ElementNotAvailableException] {
            $pending = 'transient automation tree'
        }
        $null = $waiting.Add($pending)
    } while ($timer.Elapsed.TotalSeconds -lt 25)
    if (!$ready) { throw "Incomplete copyright notice for $Choice, still waiting for $pending" }
    if ($waiting.Count) { Write-Host "Notice $Choice ready after $($timer.ElapsedMilliseconds) ms. Waited for $($waiting -join ', ')." }
    if ((Invoke-RiffdenCheck @('desktop','instances')).instances.Count -ne 0) { throw 'Desktop available before confirmation' }
    if ($Choice -eq 'Confirm' -and $NoticeOnly -and $first.Current.Name -notlike '*third-party content notice*') {
        throw 'Expected English copyright notice'
    }
    if ($Hosted -and $Choice -eq 'Confirm' -and !$NoticeOnly) {
        $heading = (Get-Content -LiteralPath (Join-Path $run 'COPYRIGHT.md') -Encoding utf8 -TotalCount 1) -replace '^#\s+', ''
        if (!$heading -or !$first.Current.Name.Contains($heading)) { throw 'Expected Chinese copyright notice' }
    }
    if (!$localButton -or $localButton.Current.IsOffscreen -or $localButton.Current.IsEnabled -or
        $confirm.Current.IsEnabled -or !$exitButton.Current.IsEnabled) {
        throw 'Both choices must start disabled, with exit available'
    }
    if (!$pattern.Current.VerticallyScrollable -or $pattern.Current.VerticalScrollPercent -gt 0.1) {
        throw 'The notice must open at the beginning of the full statement'
    }
    $preview = $Hosted -and $Choice -eq 'Confirm' -and ($NoticeOnly -or $HostedGroup -eq 'Layout') -and
        $env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted'
    if ($preview) { & (Join-Path $PSScriptRoot 'capture-test-notice.ps1') start }
    if ($Choice -ne 'Exit') {
        $pattern.SetScrollPercent(-1,45)
        $timer.Restart()
        while ($pattern.Current.VerticalScrollPercent -lt 43 -and $timer.ElapsedMilliseconds -lt 6000) {
            Start-Sleep -Milliseconds 80
        }
        if ([Math]::Abs($pattern.Current.VerticalScrollPercent - 45) -gt 2 -or
            $confirm.Current.IsEnabled -or $localButton.Current.IsEnabled -or !$exitButton.Current.IsEnabled) {
            throw 'Partial scroll must leave both choices disabled'
        }
    }
    if ($Choice -in 'Local','Confirm','CloseAtEnd') {
        $pattern.SetScrollPercent(-1,99)
        $timer.Restart()
        while ($pattern.Current.VerticalScrollPercent -lt 98.8 -and $timer.ElapsedMilliseconds -lt 6000) {
            Start-Sleep -Milliseconds 80
        }
        if ([Math]::Abs($pattern.Current.VerticalScrollPercent - 99) -gt 0.2 -or
            $confirm.Current.IsEnabled -or $localButton.Current.IsEnabled) {
            throw 'Reaching 99 percent is not the end of the copyright notice'
        }
        $pattern.SetScrollPercent(-1,100)
        $timer.Restart()
        do {
            Start-Sleep -Milliseconds 25
            if ($confirm.Current.IsEnabled -and $localButton.Current.IsEnabled) { break }
        } while ($timer.ElapsedMilliseconds -lt 6000)
        if ($pattern.Current.VerticalScrollPercent -lt 99.9 -or $last.Current.IsOffscreen -or
            $last.Current.BoundingRectangle.Bottom -gt $scroll.Current.BoundingRectangle.Bottom + 1 -or
            !$confirm.Current.IsEnabled -or !$localButton.Current.IsEnabled) {
            throw "Both choices should be enabled at the last line, percent=$($pattern.Current.VerticalScrollPercent)"
        }
        if ((Invoke-RiffdenCheck @('desktop','instances')).instances.Count -ne 0) {
            throw 'Scrolling alone started the desktop'
        }
        if ($Choice -in 'Local','CloseAtEnd' -and ((Test-Path -LiteralPath "$run/MusicTag.settings.json") -or (Test-Path -LiteralPath "$run/MusicTag.db"))) {
            throw 'Scrolling alone created user data'
        }
        if ($Choice -eq 'Confirm' -and (Get-Content -Raw -Encoding utf8 -LiteralPath "$run/MusicTag.settings.json" | ConvertFrom-Json).network_choice -ne 'ask') {
            throw 'Scrolling alone changed the stored preference'
        }
        if ($preview) { & (Join-Path $PSScriptRoot 'capture-test-notice.ps1') end }
        Write-Host "PASS inline copyright scroll locks both choices until the last line without accepting ($Choice)"
    }
    if ($Choice -in 'Close','CloseAtEnd') {
        if (!$desktop.CloseMainWindow()) { throw 'Cannot close usage notice' }
    } else {
        $button = if ($Choice -eq 'Confirm') { $confirm } elseif ($Choice -eq 'Local') { $localButton } else { $exitButton }
        if ($button.Current.ProcessId -ne $desktop.Id) { throw 'Unexpected notice target' }
        $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    }
    if ($Choice -in 'Exit','Close','CloseAtEnd') {
        if (!$desktop.WaitForExit(12000) -or $desktop.ExitCode) { throw 'Declined usage notice did not exit cleanly' }
        if ((Test-Path -LiteralPath "$run/MusicTag.db") -or (Test-Path -LiteralPath "$run/MusicTag.settings.json") -or
            (Get-FileHash -LiteralPath $track).Hash -ne $original) { throw 'Declining notice changed application or audio data' }
    }
    Write-Host "PASS usage notice $Choice, contact visible and desktop unavailable before consent"
}

function Wait-RiffdenConfirmedDesktop {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ($desktop.HasExited) { throw "Test desktop exited with code $($desktop.ExitCode)" }
        $instances = (Invoke-RiffdenCheck @('desktop', 'instances')).instances
        if ($instances.Count -gt 0) { break }
        Start-Sleep -Milliseconds 200
    } while ($timer.Elapsed.TotalSeconds -lt 30)
    if ($instances.Count -ne 1 -or $instances[0].pid -ne $desktop.Id) { throw 'Isolated desktop was not discovered.' }
    $null = Wait-RiffdenFiles @($track)
}

function Test-RiffdenLocalMode {
    Wait-RiffdenConfirmedDesktop
    $settings = Invoke-RiffdenCheck @('settings','get')
    if ($settings.network_choice -ne 'local') { throw 'Local-only choice not stored' }
    $refused = Invoke-RiffdenCheck @('update','check') -FullResponse
    if ($refused.ok -or $refused.error.code -ne 'local_only') { throw 'Local-only mode did not block updates' }
    $desktop.Refresh()
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($desktop.MainWindowHandle)
    if ($window.Current.ProcessId -ne $desktop.Id -or $desktop.MainModule.FileName -ne $gui) { throw 'Unexpected about window' }
    $scope = [System.Windows.Automation.TreeScope]::Descendants
    $id = [System.Windows.Automation.AutomationElement]::AutomationIdProperty
    function Find-RiffdenAboutControl([string]$Name) {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            $item = $window.FindFirst($scope,[System.Windows.Automation.PropertyCondition]::new($id,$Name))
            if ($item -and $item.Current.ProcessId -eq $desktop.Id) { return $item }
            Start-Sleep -Milliseconds 150
        } while ($timer.Elapsed.TotalSeconds -lt 10)
        throw "Missing about control $Name"
    }
    $about = Find-RiffdenAboutControl 'RiffdenAbout'
    $about.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    $toggle = Find-RiffdenAboutControl 'AboutNetworkChoice'
    $pattern = $toggle.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
    if ($pattern.Current.ToggleState -ne [System.Windows.Automation.ToggleState]::Off) { throw 'Wrong initial network choice' }
    $pattern.Toggle()
    $save = Find-RiffdenAboutControl 'PrimaryButton'
    $save.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 200
        $saved = Get-Content -Raw -Encoding utf8 -LiteralPath "$run/MusicTag.settings.json" | ConvertFrom-Json
    } until ($saved.network_choice -eq 'online' -or $timer.Elapsed.TotalSeconds -gt 10)
    if ($saved.network_choice -ne 'online') { throw 'Network preference was not changed in About' }
    Write-Host 'PASS local-only mode blocks updates and About changes the selection'
}

function Test-RiffdenCancelButton {
    # Address only the isolated window. No global keystrokes or mouse movement.
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $task = (Invoke-RiffdenCheck @('task', 'begin')).task_id
    $null = Invoke-RiffdenCheck @('--task', $task, 'list', 'select', $track)
    $desktop.Refresh()
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($desktop.MainWindowHandle)
    if ($window.Current.ProcessId -ne $desktop.Id) { throw 'Unexpected desktop test window.' }
    $scope = [System.Windows.Automation.TreeScope]::Descendants
    $property = [System.Windows.Automation.AutomationElement]::AutomationIdProperty
    $activity = $window.FindFirst($scope, [System.Windows.Automation.PropertyCondition]::new($property, 'AgentActivity'))
    $button = $window.FindFirst($scope, [System.Windows.Automation.PropertyCondition]::new($property, 'CancelAgent'))
    if (!$activity -or $activity.Current.Name -notlike 'AI*' -or $activity.Current.IsOffscreen) {
        throw 'The AI activity indicator was not visible in the active desktop session.'
    }
    if (!$button -or !$button.Current.IsEnabled -or $button.Current.IsOffscreen) { throw 'Missing AI stop button.' }
    $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 100
        $status = Invoke-RiffdenCheck @('task', 'status', $task)
    } until ($status.state -eq 'stopped' -or $timer.Elapsed.TotalSeconds -ge 5)
    if ($status.state -ne 'stopped') { throw 'Desktop stop did not terminate the entire task.' }
    $late = Invoke-RiffdenCheck @('--task', $task, 'tags', 'set', $track, '--set', 'TITLE=Late') -ExpectedExit 130
    if ($late.code -ne 'task_stopped' -or (Get-FileHash -LiteralPath $track).Hash -ne $original) {
        throw 'A write reached the file after pressing the desktop stop button.'
    }
    Write-Host 'PASS visible AI activity, desktop button cancellation and rejected late write'
}

function Wait-RiffdenFiles {
    param([string[]]$Paths)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $snapshot = Invoke-RiffdenCheck @('list', 'get') -AllowBusy
        if ($null -ne $snapshot) {
            $shown = @($snapshot.files | ForEach-Object { $_.path })
            $missing = @($Paths | Where-Object { $shown -notcontains $_ })
            if ($missing.Count -eq 0) { return $snapshot }
        }
        Start-Sleep -Milliseconds 150
    } while ($timer.Elapsed.TotalSeconds -lt 15)
    throw "Desktop did not import the expected launch paths: $Paths"
}

function Test-RiffdenListAndHistory {
    $first = Join-Path $run 'list test first.wav'
    $second = Join-Path $run 'list test second.wav'
    New-RiffdenTestWave -Path $first
    New-RiffdenTestWave -Path $second -Seconds 3

    $task = (Invoke-RiffdenCheck @('task', 'begin')).task_id
    $active = @('--task', $task)
    $null = Invoke-RiffdenCheck ($active + @('list', 'import', $first, $second))
    $null = Invoke-RiffdenCheck ($active + @('tags', 'set', $first,
        '--set', 'TITLE=Archive First', '--set', 'ARTIST=Field Match', '--set', 'ALBUM=Archive Album',
        '--set', 'DATE=2012', '--set', 'TRACKNUMBER=2', '--set', 'DISCNUMBER=1',
        '--set', 'COMPOSER=Fixture Composer', '--set', 'LYRICIST=Fixture Lyricist',
        '--set', 'COMMENT=Fixture Comment', '--set', 'LYRICS=[00:00.10]Fixture Lyrics'))
    $null = Invoke-RiffdenCheck ($active + @('tags', 'set', $second,
        '--set', 'TITLE=Field Match in Title', '--set', 'ARTIST=Other Artist'))

    $columns = @('name', 'tag_formats', 'composer', 'lyricist', 'comment', 'has_picture',
        'lyrics', 'bits_per_sample', 'channels', 'modified')
    $columnConfig = Join-Path $run 'list-columns.json'
    $config = @{ columns = $columns; widths = @{ composer = 180 } } | ConvertTo-Json -Compress
    [IO.File]::WriteAllText($columnConfig, $config, [Text.UTF8Encoding]::new($false))
    $null = Invoke-RiffdenCheck ($active + @('list', 'columns', '--input', $columnConfig))
    $columnState = Invoke-RiffdenCheck ($active + @('list', 'columns'))
    if (@($columns | Where-Object { $_ -notin $columnState.available }).Count -ne 0 -or
        ($columnState.columns -join ',') -ne ($columns -join ',') -or $columnState.widths.composer -ne 180) {
        throw 'The desktop did not expose and apply the restored file columns.'
    }

    $null = Invoke-RiffdenCheck ($active + @('list', 'clear'))
    $artistFilter = Invoke-RiffdenCheck ($active + @('list', 'filter', 'Field Match', '--file-field', 'artist'))
    if ($artistFilter.filter_field -ne 'artist' -or @($artistFilter.files).Count -ne 1 -or
        $artistFilter.files[0].path -ne $first) { throw 'The artist filter matched a title or omitted its artist match.' }
    $titleFilter = Invoke-RiffdenCheck ($active + @('list', 'filter', 'Field Match', '--file-field', 'title'))
    if ($titleFilter.filter_field -ne 'title' -or @($titleFilter.files).Count -ne 1 -or
        $titleFilter.files[0].path -ne $second) { throw 'Changing the filter field did not change the matching track.' }
    $null = Invoke-RiffdenCheck ($active + @('list', 'filter', '--file-field', 'any'))

    $list = Invoke-RiffdenCheck ($active + @('list', 'select', $first))
    $firstRow = $list.files | Where-Object { $_.path -eq $first }
    $secondRow = $list.files | Where-Object { $_.path -eq $second }
    $firstBytes = (Get-Item -LiteralPath $first).Length
    $secondBytes = (Get-Item -LiteralPath $second).Length
    if ($firstRow.composer -ne 'Fixture Composer' -or $firstRow.lyricist -ne 'Fixture Lyricist' -or
        $firstRow.comment -ne 'Fixture Comment' -or $firstRow.lyrics_text -notlike '*Fixture Lyrics*' -or
        $firstRow.bits_per_sample -ne 16 -or $firstRow.channels -ne 1 -or
        $firstRow.tag_formats.Count -eq 0 -or $null -eq $firstRow.modified_unix_seconds) {
        throw 'The desktop list did not load values for the restored file columns.'
    }
    if ($firstRow.duration_ms -ne 1000 -or $secondRow.duration_ms -ne 3000 -or
        $firstRow.file_size_bytes -ne $firstBytes -or $secondRow.file_size_bytes -ne $secondBytes) {
        throw 'The desktop list reported incorrect technical metadata for the generated tracks.'
    }
    $totalMilliseconds = ($list.files | Measure-Object -Property duration_ms -Sum).Sum
    $totalBytes = ($list.files | ForEach-Object { (Get-Item -LiteralPath $_.path).Length } | Measure-Object -Sum).Sum
    $totalDuration = [TimeSpan]::FromMilliseconds($totalMilliseconds).ToString('hh\:mm\:ss')
    $totalSize = '{0:N1} MiB' -f ($totalBytes / 1MB)
    $selectedSize = '{0:N1} MiB' -f ($firstBytes / 1MB)
    if ($list.total -ne 4 -or @($list.files).Count -ne 4 -or
        -not $list.list_summary.Contains("$totalDuration") -or -not $list.list_summary.Contains($totalSize) -or
        -not $list.selection_summary.Contains('00:00:01') -or -not $list.selection_summary.Contains($selectedSize)) {
        throw "Incorrect library or selection statistics: $($list.list_summary) / $($list.selection_summary)"
    }

    $null = Invoke-RiffdenCheck ($active + @('list', 'select', $first, $second))
    $mixed = Invoke-RiffdenCheck ($active + @('editor', 'get'))
    if ($mixed.paths.Count -ne 2 -or $mixed.fields.ARTIST.mode -ne 'keep' -or $mixed.fields.ARTIST.value -ne '') {
        throw 'Selecting two tracks with different artists did not preserve their values.'
    }
    $firstHash = (Get-FileHash -LiteralPath $first).Hash
    $secondHash = (Get-FileHash -LiteralPath $second).Hash
    $choice = Invoke-RiffdenCheck ($active + @('editor', 'set', '--set', 'ARTIST=Field Match'))
    if (-not $choice.dirty -or $choice.fields.ARTIST.value -ne 'Field Match' -or $choice.fields.TITLE.mode -ne 'keep' -or
        (Get-FileHash -LiteralPath $first).Hash -ne $firstHash -or (Get-FileHash -LiteralPath $second).Hash -ne $secondHash) {
        throw 'Staging a value from one track modified other fields or wrote to disk.'
    }
    $null = Invoke-RiffdenCheck ($active + @('editor', 'discard'))

    $null = Invoke-RiffdenCheck ($active + @('tags', 'set', $first, '--set', 'TITLE=Current First'))
    $entries = (Invoke-RiffdenCheck ($active + @('editor', 'history'))).history
    $previous = $entries[0]
    if ($previous.path -ne $first -or [string]::IsNullOrEmpty([string]$previous.created_at) -or
        $previous.tags.TITLE[0] -ne 'Archive First' -or $previous.tags.ARTIST[0] -ne 'Field Match' -or
        $previous.tags.ALBUM[0] -ne 'Archive Album' -or $previous.tags.DATE[0] -ne '2012' -or
        $previous.tags.TRACKNUMBER[0] -ne '2' -or $previous.tags.DISCNUMBER[0] -ne '1') {
        throw 'The latest desktop history entry did not contain the six prior tag values.'
    }
    if ($entries.Count -lt 2 -or $previous.tag_changes.TITLE[0] -ne 'Current First' -or
        $entries[1].tag_changes.TITLE[0] -ne 'Archive First' -or !$previous.can_undo -or
        (Get-FileHash -LiteralPath $previous.backup).Hash -ne $firstHash) {
        throw 'Desktop history lost an actual change or referenced the wrong backup.'
    }
    $currentHash = (Get-FileHash -LiteralPath $first).Hash
    $historyDraft = Invoke-RiffdenCheck ($active + @('editor', 'history', '--index', '0'))
    if (-not $historyDraft.dirty -or $historyDraft.fields.TITLE.value -ne 'Archive First' -or
        (Get-FileHash -LiteralPath $first).Hash -ne $currentHash) {
        throw 'Applying desktop history did not stage the previous tags without saving.'
    }
    $null = Invoke-RiffdenCheck ($active + @('editor', 'discard'))

    # Simulate external edits with the same CLI and a separate data directory.
    $external = @('--mode', 'headless', '--data-dir', (Join-Path $run 'external-edits'))
    $null = Invoke-RiffdenCheck ($external + @('tags', 'set', $first, '--set', 'TITLE=Changed First')) -ExpectedMode headless
    $null = Invoke-RiffdenCheck ($external + @('tags', 'set', $second, '--set', 'TITLE=Changed Second')) -ExpectedMode headless
    $refreshed = Invoke-RiffdenCheck ($active + @('list', 'refresh', '--selected-only'))
    $firstRow = $refreshed.files | Where-Object { $_.path -eq $first }
    $secondRow = $refreshed.files | Where-Object { $_.path -eq $second }
    if (@($refreshed.selected).Count -ne 1 -or $refreshed.selected[0] -ne $first -or
        $firstRow.title -ne 'Changed First' -or $secondRow.title -ne 'Field Match in Title') {
        throw 'Refreshing the selection did not reread only the selected track.'
    }
    $refreshed = Invoke-RiffdenCheck ($active + @('list', 'refresh'))
    $secondRow = $refreshed.files | Where-Object { $_.path -eq $second }
    if ($secondRow.title -ne 'Changed Second') { throw 'A full refresh did not reread the previously unselected track.' }
    if ((Invoke-RiffdenCheck @('task', 'end', $task)).state -ne 'closed') { throw 'The list and history task did not end.' }
    Write-Host 'PASS desktop columns, field filters, library and selection statistics, mixed draft values, history and selected-only refresh'
}

$null = New-Item -ItemType Directory -Path $run
$priorTemp = $env:TEMP
$priorTmp = $env:TMP
$priorCredentialDir = $env:RIFFDEN_CREDENTIAL_DIR
$env:RIFFDEN_CREDENTIAL_DIR = Join-Path $run 'credentials'
$completed = $false
try {
    if ($Platform -or $Hosted) { $env:TEMP = $env:TMP = (New-Item -ItemType Directory -Path (Join-Path $run 'temp')).FullName }
    Copy-RiffdenRuntime
    $catalog = @{}
    $checkedOperations = [Collections.Generic.HashSet[string]]::new()
    $schema = (& $cli schema) | ConvertFrom-Json
    if ($LASTEXITCODE -or $schema.commands.Count -lt 106) { throw 'Missing CLI schema.' }
    foreach ($spec in $schema.commands) { $catalog[$spec.operation] = $spec.result }
    New-RiffdenTestWave
    $null = New-Item -ItemType Directory -Path $forwardedDir
    $fixture = Join-Path $PSScriptRoot '../crates/music-tag-taglib/tests/fixtures/synthetic.tak'
    Copy-Item -LiteralPath $fixture -Destination $tak
    $original = (Get-FileHash -LiteralPath $track).Hash
    $originalTak = (Get-FileHash -LiteralPath $tak).Hash
    $gui = Join-Path $run 'MusicTag.WinUI.exe'
    $launchName = '"' + [IO.Path]::GetFileName($track) + '"'
    foreach ($choice in 'Exit','Close','CloseAtEnd') {
        $desktop = Start-Process -FilePath $gui -ArgumentList $launchName -WorkingDirectory $run -WindowStyle Hidden -PassThru
        Invoke-RiffdenTestNotice $choice
        $desktop.Dispose()
        $desktop = $null
    }
    $desktop = Start-Process -FilePath $gui -ArgumentList $launchName -WorkingDirectory $run -WindowStyle Hidden -PassThru
    Invoke-RiffdenTestNotice Local
    Wait-RiffdenConfirmedDesktop
    $desktop.Refresh()
    if (!$desktop.CloseMainWindow() -or !$desktop.WaitForExit(12000) -or $desktop.ExitCode) { throw 'Cannot close first local session' }
    $desktop.Dispose()
    $desktop = Start-Process -FilePath $gui -ArgumentList $launchName -WorkingDirectory $run -WindowStyle Hidden -PassThru
    Test-RiffdenLocalMode
    Write-Host 'PASS local preference skips repeat notice after restart'
    $desktop.Refresh()
    if (!$desktop.CloseMainWindow() -or !$desktop.WaitForExit(12000) -or $desktop.ExitCode) { throw 'Cannot close local mode test' }
    $desktop.Dispose()
    $desktop = $null
    $desktop = Start-Process -FilePath $gui -ArgumentList $launchName -WorkingDirectory $run -WindowStyle Hidden -PassThru
    Wait-RiffdenConfirmedDesktop
    Write-Host 'PASS saved choice skips repeat notice after restart'
    $desktop.Refresh()
    if (!$desktop.CloseMainWindow() -or !$desktop.WaitForExit(12000) -or $desktop.ExitCode) { throw 'Cannot close persistence test' }
    $desktop.Dispose()
    $desktop = $null
    $reset = Join-Path $run 'reset-notice.json'
    $settingsToReset = @{network_choice='ask'}
    if ($NoticeOnly) { $settingsToReset.language = 'en-US' }
    elseif ($Hosted) { $settingsToReset.language = 'zh-CN' }
    [IO.File]::WriteAllText($reset,(@{settings=$settingsToReset} | ConvertTo-Json -Compress))
    $null = Invoke-RiffdenCheck @('--mode','headless','settings','set','--input',$reset) -ExpectedMode headless
    $desktop = Start-Process -FilePath $gui -ArgumentList $launchName -WorkingDirectory $run -WindowStyle Hidden -PassThru
    Invoke-RiffdenTestNotice Confirm
    Wait-RiffdenConfirmedDesktop
    if ((Invoke-RiffdenCheck @('settings','get')).network_choice -ne 'online') { throw 'Online choice not stored' }
    if ($Hosted) {
        Write-RiffdenHostedReport "- PASS - exit, close, local mode, update blocking, About preference, restart, scroll gating and $($settingsToReset.language) confirmation"
    }
    if ($NoticeOnly) {
        $desktop.Refresh()
        if (!$desktop.CloseMainWindow() -or !$desktop.WaitForExit(12000) -or $desktop.ExitCode) { throw 'Cannot close confirmed session' }
        $desktop.Dispose()
        $desktop = Start-Process -FilePath $gui -ArgumentList $launchName -WorkingDirectory $run -WindowStyle Hidden -PassThru
        Wait-RiffdenConfirmedDesktop
        Write-Host 'PASS explicit confirmation skips the notice on the next launch'
        $completed = $true
        Write-Host 'PASS usage notice confirmed, desktop discovered and launch file loaded'
        return
    }
    if ($Extended -and $HostedGroup -ne 'Batch') {
        . (Join-Path $PSScriptRoot 'test-desktop-restart.ps1')
        if ($HostedGroup -ne 'Layout') {
            Test-RiffdenDesktopRestart
            if ($Platform -or $Hosted) { . (Join-Path $PSScriptRoot 'test-desktop-screens.ps1') }
        }
        . (Join-Path $PSScriptRoot 'test-desktop-input.ps1')
        if ($HostedGroup -ne 'Layout') {
            Test-RiffdenDesktopInput
            if ($Hosted) { Write-RiffdenHostedReport '- PASS - restart, window placement, F2, multi-file edit, history, prompts and stale recycle rejection' }
        }
        if ($Platform) { . (Join-Path $PSScriptRoot 'test-desktop-tray.ps1') }
        if ($Platform -or ($Hosted -and $HostedGroup -ne 'Input')) {
            . (Join-Path $PSScriptRoot 'test-desktop-layout.ps1')
            if ($Hosted) { Write-RiffdenHostedReport '- PASS - four dialogs at 820x580, 680x480 and 480x440, field selection and persistence' }
        }
        if ($Platform) {
            & (Join-Path $PSScriptRoot 'test-desktop-viewer.ps1')
            & (Join-Path $PSScriptRoot 'test-desktop-player.ps1')
        }
        if ($HostedGroup -in 'Input','Layout') {
            $completed = $true
            return
        }
    }
    $forwardName = '"' + $forwardedName + '"'
    $forwarder = Start-Process -FilePath $gui -ArgumentList @($forwardName, $forwardName) -WorkingDirectory $forwardedDir -WindowStyle Hidden -PassThru
    if (-not $forwarder.WaitForExit(12000) -or $forwarder.ExitCode -ne 0) {
        throw 'Second launch did not forward its paths and exit.'
    }
    $opened = Wait-RiffdenFiles @($track, $tak)
    if ($opened.total -ne 2 -or (Invoke-RiffdenCheck @('desktop', 'instances')).instances.Count -ne 1) {
        throw 'Forwarding duplicated a file or opened an extra desktop.'
    }
    $takAudio = Invoke-RiffdenCheck @('tags', 'read', $tak)
    if ($takAudio.format -ne 'TAK' -or $takAudio.sample_rate -ne 44100 -or $takAudio.channels -ne 2) {
        throw 'Portable TAK recognition or technical metadata was incorrect.'
    }
    $null = Invoke-RiffdenCheck @('tags', 'set', $tak, '--set', 'TITLE=Portable TAK', '--set', 'ARTIST=Keep')
    $takAudio = Invoke-RiffdenCheck @('tags', 'read', $tak)
    if ($takAudio.tags.TITLE[0] -ne 'Portable TAK' -or $takAudio.tag_formats[0] -ne 'APEv2') {
        throw 'Portable TAK write did not produce APEv2 tags.'
    }
    $null = Invoke-RiffdenCheck @('tags', 'clear', $tak, '--tag', 'TITLE')
    $takAudio = Invoke-RiffdenCheck @('tags', 'read', $tak)
    if ($null -ne $takAudio.tags.PSObject.Properties['TITLE'] -or $takAudio.tags.ARTIST[0] -ne 'Keep') {
        throw 'Selective TAK clear did not preserve the other tag.'
    }
    $null = Invoke-RiffdenCheck @('tags', 'clear', $tak)
    $takAudio = Invoke-RiffdenCheck @('tags', 'read', $tak)
    if (@($takAudio.tags.PSObject.Properties).Count -ne 0 -or (Get-FileHash -LiteralPath $tak).Hash -ne $originalTak) {
        throw 'Clearing the TAK tag failed to restore the original encoded stream.'
    }

    $id = (Invoke-RiffdenCheck @('task', 'begin')).task_id
    $null = Invoke-RiffdenCheck @('--task', $id, 'list', 'import', $track)
    $null = Invoke-RiffdenCheck @('--task', $id, 'list', 'select', $track)
    $null = Invoke-RiffdenCheck @('--task', $id, 'editor', 'set', '--set', 'TITLE=Draft')
    $null = Invoke-RiffdenCheck @('--task', $id, 'editor', 'set', '--set', 'ARTIST=Agent', '--draft', 'preserve')
    if ((Get-FileHash -LiteralPath $track).Hash -ne $original) { throw 'Staging changed the audio.' }
    $save = Invoke-RiffdenCheck @('--task', $id, 'editor', 'save')
    if (-not $save.succeeded[0].tag_saved) { throw 'Save did not report a committed tag.' }
    $disk = Invoke-RiffdenCheck @('--task', $id, 'tags', 'read', '--selected')
    if ($disk.tags.ARTIST[0] -ne 'Agent' -or $null -ne $disk.tags.PSObject.Properties['TITLE']) {
        throw 'The committed fields included a draft or lost the agent edit.'
    }
    $editor = Invoke-RiffdenCheck @('--task', $id, 'editor', 'get')
    if (-not $editor.dirty -or $editor.fields.TITLE.value -ne 'Draft') { throw 'The earlier draft was lost.' }
    $null = Invoke-RiffdenCheck @('--task', $id, 'editor', 'discard')
    $null = Invoke-RiffdenCheck @('--task', $id, 'tags', 'undo', '--selected')
    if ((Get-FileHash -LiteralPath $track).Hash -ne $original) { throw 'Undo did not restore the generated WAV.' }

    $stop = Invoke-RiffdenCheck @('task', 'cancel', $id)
    if ($stop.state -ne 'stopped') { throw 'Cancelling the task did not release it.' }
    $late = Invoke-RiffdenCheck @('--task', $id, 'tags', 'set', '--selected', '--set', 'TITLE=Late') -ExpectedExit 130
    if ($late.code -ne 'task_stopped' -or (Get-FileHash -LiteralPath $track).Hash -ne $original) {
        throw 'A late write was accepted after cancellation.'
    }
    Test-RiffdenCancelButton
    $next = (Invoke-RiffdenCheck @('task', 'begin')).task_id
    $null = Invoke-RiffdenCheck @('--task', $next, 'list', 'refresh')
    $primary = @{
        provider = 'itunes'
        id = 'offline-primary'
        title = 'Test'
        artists = @('Artist')
        lyrics = "[00:00.00]First`n[00:00.30]Second`n[00:00.60]Third"
    }
    $other = $primary.Clone()
    $other.id = 'offline-alternative'
    $other.lyrics = $other.lyrics.Replace('First', 'A').Replace('Second', 'B').Replace('Third', 'C')
    $candidate = @{
        candidate = $primary
        alternatives = @($other)
        field_options = @{ LYRICS = @{ enabled = $true ; write_mode = 'tag' ; overwrite = $true } }
        lyric_translation_mode = 'original'
        skip_instrumental_lyrics = $false
    }
    $fixturePath = Join-Path $run 'candidate.json'
    [IO.File]::WriteAllText($fixturePath, ($candidate | ConvertTo-Json -Depth 8), [Text.UTF8Encoding]::new($false))
    $review = Invoke-RiffdenCheck @('--task', $next, 'review', 'open', '--path', $track, '--input', $fixturePath)
    $null = Invoke-RiffdenCheck @('--task', $next, 'review', 'source', '--candidate', $other.id)
    $changes = Invoke-RiffdenCheck @('--task', $next, 'review', 'replace', '--lines', '0,2')
    if ($changes.current_lyrics -notmatch '(?s)\]A.*\]Second.*\]C') { throw 'Unexpected non-contiguous lyric replacement.' }
    $staged = Invoke-RiffdenCheck @('--task', $next, 'review', 'stage')
    if (!$staged.staged -or (Get-FileHash -LiteralPath $track).Hash -ne $original) { throw 'Invalid review stage.' }
    $null = Invoke-RiffdenCheck @('--task', $next, 'match', 'apply', '--preview', $review.preview)
    $disk = Invoke-RiffdenCheck @('--task', $next, 'tags', 'read', $track)
    if ($disk.tags.LYRICS[0] -ne $changes.current_lyrics) { throw 'Applied lyric text differs from the review.' }
    $null = Invoke-RiffdenCheck @('--task', $next, 'tags', 'undo', $track)
    if ((Get-FileHash -LiteralPath $track).Hash -ne $original) { throw 'Review undo failed.' }
    if ((Invoke-RiffdenCheck @('task', 'end', $next)).state -ne 'closed') { throw 'The second task did not end.' }
    Write-Host 'PASS desktop discovery, file launch and forwarding, TAK, draft isolation, readback, undo, task stop, control recovery and lyric review'
    Test-RiffdenListAndHistory
    Test-RiffdenRename
    if ($Hosted) { Write-RiffdenHostedReport '- PASS - launch and forwarding, TAK, edits, undo, stop button, review, history, rename and sidecars' }
    if ($Extended) {
        & (Join-Path $PSScriptRoot 'test-desktop-extended.ps1')
        if ($Hosted) { Write-RiffdenHostedReport '- PASS - source composition, artwork, drafts, 1024-line review, disconnect, batch cancellation, 10000 files and five live filters' }
    }
    Write-Host "PASS verified $($checkedOperations.Count) command result contracts. $(($checkedOperations | Sort-Object) -join ' ')"
    $completed = $true
} finally {
    $env:TEMP = $priorTemp
    $env:TMP = $priorTmp
    $env:RIFFDEN_CREDENTIAL_DIR = $priorCredentialDir
    if ($null -ne $forwarder) {
        if (-not $forwarder.HasExited) {
            $forwarder.Kill()
            $forwarder.WaitForExit()
        }
        $forwarder.Dispose()
    }
    if ($null -ne $desktop) {
        if (-not $desktop.HasExited) {
            $null = $desktop.CloseMainWindow()
            if (-not $desktop.WaitForExit(5000)) {
                $desktop.Kill()
                $desktop.WaitForExit()
            }
        }
        $desktop.Dispose()
    }
    $created = Get-Item -LiteralPath $run
    if ($created.Parent.FullName -eq $build -and $created.Name -eq $runName -and
        -not ($created.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        try { Remove-Item -LiteralPath $created.FullName -Recurse -Force }
        catch {
            if ($completed) { throw }
            # Report the original test failure even if cleanup failed too.
            Write-Warning "Desktop test cleanup also failed. $($_.Exception.Message)"
        }
    }
    if ($Hosted) {
        if ($completed) { Write-RiffdenHostedReport "- PASS - $suite (selected hosted cases)" }
        else { Write-RiffdenHostedReport "- FAILED - $suite (see the step log for the failing assertion)" }
    }
}
