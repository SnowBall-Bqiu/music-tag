# Exercise actual Windows playback sessions, without touching system audio.
if (!$desktop -or $desktop.HasExited -or $desktop.MainModule.FileName -ne $gui -or
    [IO.Path]::GetDirectoryName($gui) -ne $run -or $runName -notmatch '^cli-desktop-[a-f0-9]{32}$') {
    throw 'Playback checks require the isolated GUI.'
}

function Test-RiffdenPlayback {
    $fixtures = Join-Path $run 'playback'
    $project = Join-Path $PSScriptRoot '../tests/MusicTag.PlaybackFixtures/MusicTag.PlaybackFixtures.csproj'
    # A shared Roslyn server can keep WinRT analyzers mapped inside this run's
    # private TEMP after playback finishes, preventing teardown.
    dotnet run --project $project -c Release --no-restore --disable-build-servers -p:UseSharedCompilation=false -- $fixtures
    if ($LASTEXITCODE) { throw 'Windows codec round trip failed.' }
    $markers = @(500,1600,3050,5200,6710)
    $lines = "[00:00.50]one`n[00:01.60]two`n[00:03.05]three`n[00:05.20]four`n[00:06.71]five"
    $candidate = @{
        candidate = @{provider='itunes';id='fixture-pulse';title='Timing fixture';artists=@('Test');lyrics=$lines}
        field_options = @{ LYRICS = @{enabled=$true;write_mode='tag';overwrite=$true} }
        lyric_translation_mode='original'
        skip_instrumental_lyrics=$false
    }
    $inputFile = Join-Path $run 'timing.json'
    [IO.File]::WriteAllText($inputFile,($candidate | ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
    foreach ($ext in 'wav','mp3','m4a','flac','wma') {
        $source = Join-Path $fixtures "sync.$ext"
        $original = (Get-FileHash -LiteralPath $source).Hash
        $task = (Invoke-RiffdenCheck @('task','begin')).task_id
        $active = @('--task',$task)
        $null = Invoke-RiffdenCheck ($active+@('list','import',$source))
        $null = Invoke-RiffdenCheck ($active+@('list','select',$source))
        $opened = Invoke-RiffdenCheck ($active+@('review','open','--path',$source,'--input',$inputFile))
        if ($opened.lines.Count -ne 5) { throw "$ext missing markers" }
        $null = Invoke-RiffdenCheck ($active+@('playback','volume','--volume','0'))
        $null = Invoke-RiffdenCheck ($active+@('playback','follow','--enabled'))
        $state = Invoke-RiffdenCheck ($active+@('playback','play'))
        if ($state.volume -ne 0 -or !$state.follow -or !$state.can_seek -or
            [Math]::Abs($state.duration_ms-8000) -gt 160) { throw "Unexpected $ext player state" }
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $seen = [Collections.Generic.HashSet[int]]::new()
        do {
            $state = Invoke-RiffdenCheck ($active+@('playback','status'))
            $actualTime = if ($state.PSObject.Properties['active_line_time_ms']) { $state.active_line_time_ms }
            $expectedTime = $markers | Where-Object {$_ -le $state.position_ms} | Select-Object -Last 1
            # A boundary may be crossed between the position and UI samples.
            if ($expectedTime -ne $actualTime -and ($state.position_ms-$expectedTime) -gt 60) {
                throw "$ext at $($state.position_ms) ms highlighted $actualTime instead of $expectedTime"
            }
            if ($null -ne $actualTime) { $null = $seen.Add($actualTime) }
            Start-Sleep -Milliseconds 80
        } while ($state.position_ms -lt 2000 -and $timer.Elapsed.TotalSeconds -lt 6)
        if (!$seen.Contains(500) -or !$seen.Contains(1600)) { throw "$ext did not follow both early markers" }
        $state = Invoke-RiffdenCheck ($active+@('playback','pause'))
        $duration = $state.duration_ms
        if ($state.state -ne 'paused') { throw "$ext did not pause" }
        $worst = 0
        $seeks = 0
        foreach ($target in 3500,5700,7100,1000,100,2200) {
            $null = Invoke-RiffdenCheck ($active+@('playback','seek','--position-ms',[string]$target))
            $timer.Restart()
            do {
                Start-Sleep -Milliseconds 100
                $point = Invoke-RiffdenCheck ($active+@('playback','status'))
                $gap = [Math]::Abs($target-$point.position_ms)
            } while ($gap -gt 120 -and $timer.ElapsedMilliseconds -lt 1800)
            $worst = [Math]::Max([long]$worst,[long]$gap)
            $expected = @($markers | Where-Object {$_ -le $target})
            $start = if ($point.PSObject.Properties['active_line_time_ms']) { $point.active_line_time_ms }
            $index = if ($point.PSObject.Properties['active_line_index']) { $point.active_line_index }
            if ($point.state -ne 'paused' -or $gap -gt 120 -or !$point.follow -or
                ($expected.Count -and ($expected[-1] -ne $start -or $expected.Count-1 -ne $index)) -or
                (!$expected.Count -and ($null -ne $start -or $null -ne $index))) {
                throw "$ext target=$target current=$($point.position_ms) state=$($point.state) line=$index start=$start"
            }
            $seeks++
        }
        $null = Invoke-RiffdenCheck ($active+@('playback','follow','--no-enabled'))
        $null = Invoke-RiffdenCheck ($active+@('playback','play'))
        Start-Sleep -Milliseconds 280
        $end = Invoke-RiffdenCheck ($active+@('playback','pause'))
        if ($end.follow -or $end.position_ms -lt $point.position_ms + 120) { throw "$ext failed to resume" }
        $null = Invoke-RiffdenCheck ($active+@('review','close','--draft','discard'))
        $null = Invoke-RiffdenCheck ($active+@('list','remove',$source))
        $null = Invoke-RiffdenCheck @('task','end',$task)
        if ((Get-FileHash -LiteralPath $source).Hash -ne $original) { throw "$ext playback changed the file" }
        Write-Host "PASS playback $ext duration_ms=$duration seeks=$seeks worst_seek_ms=$worst follow=verified resumed=verified unchanged=verified"
    }
}

Test-RiffdenPlayback
