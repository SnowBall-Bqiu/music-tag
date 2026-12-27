# Real UIA bounds and scrolling on the isolated test instance.
if (!$desktop -or $desktop.HasExited -or $desktop.MainModule.FileName -ne $gui -or
    [IO.Path]::GetDirectoryName($gui) -ne $run -or $runName -notmatch '^cli-desktop-[a-f0-9]{32}$') {
    throw 'Layout checks require the isolated GUI.'
}

function Get-RiffdenFieldCheckBoxes([string]$Name) {
    $window = Get-RiffdenTestWindow
    $condition = [System.Windows.Automation.AndCondition]::new(
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,$Name),
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::CheckBox))
    $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Assert-RiffdenCheckState($Control, [string]$State) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($Control.Current.ToggleState -ne $State) {
        if ($timer.ElapsedMilliseconds -gt 2000) { throw "Expected $State, got $($Control.Current.ToggleState)" }
        Start-Sleep -Milliseconds 50
    }
}

function Test-RiffdenFieldSelection([string]$Caption, [switch]$Reopened) {
    $toggle = [System.Windows.Automation.TogglePattern]::Pattern
    $all = (Find-RiffdenElement 'Select all fields').GetCurrentPattern($toggle)
    $overwrite = (Find-RiffdenElement 'Overwrite all').GetCurrentPattern($toggle)
    $boxes = @(Get-RiffdenFieldCheckBoxes 'Overwrite')
    $artwork = @(Get-RiffdenFieldCheckBoxes 'Artwork')
    if ($boxes.Count -ne 10 -or $artwork.Count -ne 1) { throw "$Caption field table is incomplete" }
    $cover = $artwork[0].GetCurrentPattern($toggle)
    $first = $boxes[0].GetCurrentPattern($toggle)
    $second = $boxes[1].GetCurrentPattern($toggle)
    if (!$Reopened) {
        if ($all.Current.ToggleState -ne 'On') { $all.Toggle() }
        Assert-RiffdenCheckState $all 'On'
        if ($overwrite.Current.ToggleState -ne 'On') { $overwrite.Toggle() }
        Assert-RiffdenCheckState $overwrite 'On'
        foreach ($box in $boxes) { Assert-RiffdenCheckState $box.GetCurrentPattern($toggle) 'On' }
        $first.Toggle()
        Assert-RiffdenCheckState $overwrite 'Indeterminate'
        $overwrite.Toggle()
        Assert-RiffdenCheckState $overwrite 'On'
        Assert-RiffdenCheckState $first 'On'
        $overwrite.Toggle()
        Assert-RiffdenCheckState $overwrite 'Off'
        foreach ($box in $boxes) { Assert-RiffdenCheckState $box.GetCurrentPattern($toggle) 'Off' }
        $first.Toggle()
        if ($Caption -eq 'Auto match') { $second.Toggle() }
        $all.Toggle()
        Assert-RiffdenCheckState $all 'Off'
        if (@($boxes | Where-Object {$_.Current.IsEnabled}).Count) { throw 'Disabled fields allow overwrite' }
        $all.Toggle()
        Assert-RiffdenCheckState $all 'On'
        $cover.Toggle()
        Assert-RiffdenCheckState $all 'Indeterminate'
        $all.Toggle()
        Assert-RiffdenCheckState $all 'On'
        Assert-RiffdenCheckState $cover 'On'
        $cover.Toggle()
    }
    Assert-RiffdenCheckState $overwrite 'Indeterminate'
    Assert-RiffdenCheckState $all 'Indeterminate'
    Assert-RiffdenCheckState $first 'On'
    Assert-RiffdenCheckState $cover 'Off'
    Assert-RiffdenCheckState $second $(if ($Caption -eq 'Auto match') { 'On' } else { 'Off' })
    if ($boxes[0].Current.IsEnabled -or !$boxes[1].Current.IsEnabled) { throw 'Incorrect field availability' }
    Write-Host "PASS field selection '$Caption' mixed headers and disabled row reopened=$Reopened"
}

function Test-RiffdenDialogLayout {
    $previous = Invoke-RiffdenCheck @('settings','get')
    $null = Set-RiffdenTestSettings @{language='en-US'}
    $null = Invoke-RiffdenCheck @('list','select',$track)
    $hash = (Get-FileHash -LiteralPath $track).Hash
    $window = Get-RiffdenTestWindow
    $size = [RiffdenTestWindow]::Bounds($desktop.MainWindowHandle,$desktop.Id,'read')
    $transform = $window.GetCurrentPattern([System.Windows.Automation.TransformPattern]::Pattern)
    try {
        foreach($caption in 'Online metadata','Auto match','Settings','Rename files') {
            $transform.Resize(1280,830)
            Start-Sleep -Milliseconds 400
            if ($caption -eq 'Settings') { Invoke-RiffdenButton 'SettingsButton' -ById }
            else { Invoke-RiffdenButton $caption }
            $fieldPage = $caption -in 'Online metadata','Auto match'
            if ($fieldPage) {
                $credit = Find-RiffdenElement 'OnlineContentCredit' -ById
                $details = Find-RiffdenElement 'OnlineCopyrightNotice' -ById -Invokable
                if ($credit.Current.Name -notlike '*third-party services*' -or !$details.Current.IsEnabled) {
                    throw "$caption lacks the copyright notice or its details link"
                }
                Write-Host "PASS third-party credit and copyright link on '$caption'"
                Test-RiffdenFieldSelection $caption
                Invoke-RiffdenButton 'CloseButton' -ById
                Start-Sleep -Milliseconds 450
                Invoke-RiffdenButton $caption
                Test-RiffdenFieldSelection $caption -Reopened
            }
            $close = Find-RiffdenElement 'CloseButton' -Invokable -ById
            $buttons = @($close,(Find-RiffdenElement 'PrimaryButton' -ById))
            if ($caption -eq 'Auto match') { $buttons += Find-RiffdenElement 'SecondaryButton' -ById }
            foreach($dims in @(@(820,580),@(680,480),@(480,440))) {
                $transform.Resize($dims[0],$dims[1])
                Start-Sleep -Milliseconds 350
                $box = $window.Current.BoundingRectangle
                foreach ($button in $buttons) {
                    $b = $button.Current.BoundingRectangle
                    if ($b.Width -le 0 -or $b.Height -le 0 -or $button.Current.IsOffscreen -or
                        $b.Bottom -gt $box.Bottom+1 -or $b.Left -lt $box.Left-1 -or
                        $b.Right -gt $box.Right+1 -or $b.Top -lt $box.Top-1) {
                        throw "$caption clipped $($button.Current.AutomationId) $b in $box"
                    }
                }
                $regions=$window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                    [System.Windows.Automation.PropertyCondition]::new(
                        [System.Windows.Automation.AutomationElement]::IsScrollPatternAvailableProperty,$true))
                $scrollers=0
                foreach ($region in $regions) {
                    if (!$region.Current.IsEnabled -or $region.Current.IsOffscreen -or
                        $region.Current.AutomationId -in 'EditorScroll','FileList','LyricsEditor') {continue}
                    $scroll = $region.GetCurrentPattern([System.Windows.Automation.ScrollPattern]::Pattern)
                    if (!$scroll.Current.VerticallyScrollable) { continue }
                    $scroll.SetScrollPercent(-1,100)
                    $timer = [Diagnostics.Stopwatch]::StartNew()
                    while ($scroll.Current.VerticalScrollPercent -lt 95) {
                        if ($timer.ElapsedMilliseconds -gt 2500) { throw "$caption cannot reach last row" }
                        Start-Sleep -Milliseconds 75
                    }
                    $scroll.SetScrollPercent(-1,0)
                    $scrollers++
                }
                if ($fieldPage -and !$scrollers) { throw "No active $caption scroller" }
                Write-Host "PASS dialog '$caption' window=$($dims[0])x$($dims[1]) actions=$($buttons.Count) vertical_scroll=$scrollers"
            }
            Invoke-RiffdenButton 'CloseButton' -ById
            Start-Sleep -Milliseconds 400
        }
    } finally { $transform.Resize($size.Width,$size.Height) }
    Stop-RiffdenTestWindow
    $saved = Invoke-RiffdenCheck @('--mode','headless','settings','get') -ExpectedMode headless
    $restore = @{language=$previous.language}
    foreach ($key in 'online_application_options','auto_match_options') {
        $rows = $saved.$key.field_options
        if ($rows.COVER.enabled -ne $false -or $rows.COVER.overwrite -ne $true -or
            $rows.LYRICS.overwrite -ne ($key -eq 'auto_match_options') -or
            $rows.TITLE.enabled -ne $true -or $rows.TITLE.overwrite -ne $false) {
            throw "$key field states did not persist"
        }
        $restore[$key] = $previous.$key
    }
    $null = Set-RiffdenTestSettings $restore -Headless
    Start-RiffdenTestWindow @($track)
    $null = Wait-RiffdenFiles @($track)
    Write-Host 'PASS independent online and auto match field settings persisted to disk'
    if ((Get-FileHash -LiteralPath $track).Hash -ne $hash) { throw 'Opening dialogs changed the test track' }
}
Test-RiffdenDialogLayout
