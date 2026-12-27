# Included only by test-cli-desktop.ps1 -Extended after it has isolated a new desktop.
# Never issue a write or a cancellation against the user's running installation.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$desktop -or $desktop.HasExited -or [IO.Path]::GetDirectoryName($cli) -ne $run -or
    $desktop.MainModule.FileName -ne (Join-Path $run 'MusicTag.WinUI.exe')) {
    throw 'Run test-cli-desktop.ps1 -Extended in a Windows desktop session.'
}

$colorData = @(
    'iVBORw0KGgoAAAANSUhEUgAAAEAAAAAwCAIAAAAuKetIAAAAXElEQVR4nO3PAQkAQBCEwO1f+j6GyAsGGHebOl7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7w+8ADpcH0po8sVC8AAAAASUVORK5CYII='
    'iVBORw0KGgoAAAANSUhEUgAAAEAAAAAwCAIAAAAuKetIAAAAXElEQVR4nO3PAQkAQBCEwO1f+j6GyAsGGLebO17QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7w+cADsQ30pl2JSk8AAAAASUVORK5CYII='
    'iVBORw0KGgoAAAANSUhEUgAAAEAAAAAwCAIAAAAuKetIAAAAXElEQVR4nO3PAQkAQBCEwO1f+j6GyAsGGLedPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7QgDxe0IA8XtCAPF7w98ADvFn0pnAtDEAAAAAASUVORK5CYII='

)
$pictures = 0..2 | ForEach-Object {
    $path = Join-Path $run "color-$_.png"
    [IO.File]::WriteAllBytes($path, [Convert]::FromBase64String($colorData[$_]))
    $path
}
function Test-RiffdenDesktopSources {
    $probe = Join-Path $run 'composition.wav'
    New-RiffdenTestWave -Path $probe -Seconds 2
    $before = (Get-FileHash -LiteralPath $probe).Hash
    $task = (Invoke-RiffdenCheck @('task','begin')).task_id
    $active = @('--task',$task)
    $null = Invoke-RiffdenCheck ($active + @('list','import',$probe))
    $null = Invoke-RiffdenCheck ($active + @('list','select',$probe))
    $candidate = @{provider='itunes';id='test-compose';title='Example';artists=@('One','Two')
        lyrics='[00:00.00]Alpha';translated_lyrics='[00:00.00]Beta'}
    $selected = @{selected=@($candidate);providers=@('itunes');include_cover=$false;expand_selected=$true
        lyric_translation_mode='translation';lyric_cleanup=@{remove_timestamps=$true};existing=@{ARTIST=@('Local')}}
    $sourceFile = Join-Path $run 'compose.json'
    [IO.File]::WriteAllText($sourceFile,($selected | ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
    $preview = Invoke-RiffdenCheck ($active + @('online','compose','--input',$sourceFile))
    if ($preview.updates.LYRICS[0].Trim() -ne 'Beta' -or $preview.updates.PSObject.Properties['ARTIST'] -or
        $preview.field_sources.LYRICS.id -ne $candidate.id) { throw 'Desktop ignored supplied composition settings.' }
    $staged = Invoke-RiffdenCheck ($active + @('online','compose-stage','--fields','LYRICS'))
    $draft = Invoke-RiffdenCheck ($active + @('editor','get'))
    if ($staged.written -or !$staged.staged -or $draft.fields.LYRICS.value.Trim() -ne 'Beta' -or
        !$draft.fields.LYRICS.fill_empty -or $draft.fields.TITLE.mode -ne 'keep') { throw 'Wrong composed fields staged.' }
    $null = Invoke-RiffdenCheck ($active + @('editor','discard'))
    $alternative = $candidate.Clone()
    $alternative.id = 'test-alternative'
    $alternative.title = 'Second'
    $alternative.lyrics = '[00:00.00]Alternate'
    $fixture = @{candidate=$candidate;field_options=@{TITLE=@{enabled=$true;write_mode='tag';overwrite=$true}}
        combine_sources=$false;skip_instrumental_lyrics=$false}
    [IO.File]::WriteAllText($sourceFile,($fixture | ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
    $read = Invoke-RiffdenCheck ($active + @('tags','read',$probe,'--versioned-preview'))
    $online = Invoke-RiffdenCheck ($active + @('online','preview','--path',$probe,'--source-version',$read.source_version,'--input',$sourceFile))
    if ($online.updates.TITLE[0] -ne 'Example') { throw 'Online preview ignored explicit title.' }
    $staged = Invoke-RiffdenCheck ($active + @('online','stage','--path',$probe,'--input',$sourceFile))
    $draft = Invoke-RiffdenCheck ($active + @('editor','get'))
    if ($staged.written -or !$staged.staged -or $draft.fields.TITLE.value -ne 'Example') { throw 'Online staging failure.' }
    $null = Invoke-RiffdenCheck ($active + @('editor','discard'))
    $fixture.alternatives = @($alternative)
    $fixture.field_options.LYRICS = @{enabled=$true;write_mode='tag';overwrite=$true}
    [IO.File]::WriteAllText($sourceFile,($fixture | ConvertTo-Json -Depth 8),[Text.UTF8Encoding]::new($false))
    $review = Invoke-RiffdenCheck ($active + @('review','open','--path',$probe,'--input',$sourceFile))
    $lines = Invoke-RiffdenCheck ($active + @('review','select','--indices','0'))
    $null = Invoke-RiffdenCheck ($active + @('review','edit','--text','Changed'))
    $restored = Invoke-RiffdenCheck ($active + @('review','undo'))
    if ($lines.selected_indices.Count -ne 1 -or $restored.current_lyrics -ne $review.current_lyrics) {
        throw 'Line selection or undo did not preserve supplied review.'
    }
    $null = Invoke-RiffdenCheck ($active + @('review','close','--draft','discard'))
    $match = Invoke-RiffdenCheck ($active + @('match','status','--preview',$review.preview))
    $deselected = Invoke-RiffdenCheck ($active + @('match','select','--track','0','--no-selected'))
    $choice = Invoke-RiffdenCheck ($active + @('match','candidate','--track','0','--id',$alternative.id))
    if ($match.matches.Count -ne 1 -or $deselected.matches[0].selected -or !$choice.matches[0].selected -or
        $choice.matches[0].candidate.id -ne $alternative.id) { throw 'Match selection did not update the candidate.' }
    $staged = Invoke-RiffdenCheck ($active + @('match','stage','--track','0'))
    $draft = Invoke-RiffdenCheck ($active + @('editor','get'))
    if ($staged.written -or !$staged.staged -or $draft.fields.TITLE.value -ne $alternative.title) { throw 'Match staging failure.' }
    $null = Invoke-RiffdenCheck ($active + @('editor','discard'))
    $null = Invoke-RiffdenCheck ($active + @('editor','lyrics','--action','set','--text','aa AA aa'))
    $edit = Invoke-RiffdenCheck ($active + @('editor','lyrics','--action','transform','--operation','replace',
        '--find','aa','--no-case-sensitive','--match-index','1','--replacement','xx','--draft','merge'))
    if ($edit.fields.LYRICS.value -cne 'aa xx aa') { throw 'Editing the second lyric occurrence changed other text.' }
    $null = Invoke-RiffdenCheck ($active + @('editor','discard'))
    if ((Get-FileHash -LiteralPath $probe).Hash -ne $before) { throw 'Desktop preview/staging modified a source.' }
    $null = Invoke-RiffdenCheck @('task','end',$task)
    Write-Host 'PASS desktop composition, preview, staging, candidate changes, lyric line selection, undo and indexed replacement'
}

function Test-RiffdenDesktopDrafts {
    $track = Join-Path $run 'first draft.wav'
    New-RiffdenTestWave -Path $track
    $id = (Invoke-RiffdenCheck @('task','begin')).task_id
    $active = @('--task',$id)
    $null = Invoke-RiffdenCheck ($active + @('list','import',$track))
    $null = Invoke-RiffdenCheck ($active + @('list','select',$track))
    $cols=Invoke-RiffdenCheck ($active+@("list","columns"))
    if ($cols.available.Count -ne 23) { throw 'Incomplete live column set' }
    $null=Invoke-RiffdenCheck ($active+@("editor","set","--set","TITLE=A; B","--set","COMMENT=Keep;as text"))
    $result=Invoke-RiffdenCheck ($active+@("editor","save"))
    Write-Host "First save: $($result.summary | ConvertTo-Json -Compress)"
    $disk=Invoke-RiffdenCheck ($active+@("tags","read","--selected"))
    if ($disk.tags.TITLE.Count -ne 1 -or $disk.tags.TITLE[0] -cne 'A; B' -or
        $disk.tags.COMMENT.Count -ne 1 -or $disk.tags.COMMENT[0] -cne 'Keep;as text') { throw 'Single-valued tags split on semicolons' }
    $result=Invoke-RiffdenCheck ($active+@("editor","save"))
    if (!$result.unchanged) { throw 'Unchanged save misreported' }
    $null=Invoke-RiffdenCheck ($active+@("editor","set","--set","ARTIST=Human"))
    $null=Invoke-RiffdenCheck ($active+@("list","select",$tak,"--draft","preserve"))
    $state=Invoke-RiffdenCheck ($active+@("editor","get"))
    if ($state.dirty -or $state.preserved_selections.Count -ne 1) { throw 'Draft not parked' }
    $null=Invoke-RiffdenCheck ($active+@("list","select",$track))
    $state=Invoke-RiffdenCheck ($active+@("editor","get"))
    if (!$state.dirty -or $state.fields.ARTIST.value -ne 'Human') { throw 'Parked draft not restored' }
    $null=Invoke-RiffdenCheck ($active+@("editor","discard"))


    $pic0, $pic1, $pic2 = $pictures
    $other=Join-Path $run 'other.wav'
    New-RiffdenTestWave -Path $other
    $null=Invoke-RiffdenCheck ($active+@('list','import',$other))
    $names=@($track,$other)
    $images=@($pic0,$pic1)
    for ($index=0;$index -lt 2;$index++){
        $null=Invoke-RiffdenCheck ($active+@('list','select',$names[$index]))
        $null=Invoke-RiffdenCheck ($active+@('editor','cover','--action','add','--path',$images[$index]))
        $null=Invoke-RiffdenCheck ($active+@('editor','save'))
        $previous=Invoke-RiffdenCheck ($active+@('tags','read',$names[$index]))
        if($previous.pictures.Count -ne 1){throw 'Missing initial image'}
        $bytes=[byte[]]($previous.pictures[0].data)
        $ok=([Convert]::ToBase64String($bytes) -eq [Convert]::ToBase64String([IO.File]::ReadAllBytes($images[$index])))
        if (!$ok) { throw 'First picture changed' }
    }
    $null=Invoke-RiffdenCheck ($active+@('list','select',$track,$other))
    $null=Invoke-RiffdenCheck ($active+@('editor','cover','--action','add','--path',$pic2))
    $applied=Invoke-RiffdenCheck ($active+@('editor','save'))
    Write-Host "Save summary $($applied.summary | ConvertTo-Json -Compress)"

    for ($i=0; $i -lt 2; $i++) {
        $changed = Invoke-RiffdenCheck ($active + @('tags','read',$names[$i]))
        $bytes = @($changed.pictures | ForEach-Object { [Convert]::ToBase64String([byte[]]$_.data) })
        if ($bytes.Count -ne 2 -or $bytes -cnotcontains $colorData[$i] -or $bytes -cnotcontains $colorData[2]) {
            throw 'Multi-file add lost one of the images'
        }
        $compact = Invoke-RiffdenCheck ($active + @('--compact-pictures','tags','read',$names[$i]))
        if ($compact.pictures[0].data -isnot [string] -or $compact.pictures[0].data -cne $bytes[0]) { throw 'Compact desktop picture mismatch' }
    }
    $pic = $pic0
    foreach ($kind in @('preserve','merge','save','discard')){
        $sample=Join-Path $run "$kind.wav"
        New-RiffdenTestWave -Path $sample
        $null=Invoke-RiffdenCheck ($active+@('list','import',$sample))
        $null=Invoke-RiffdenCheck ($active+@('list','select',$sample))
        $null=Invoke-RiffdenCheck ($active+@('editor','set','--set','TITLE=HumanDraft'))
        $stage=Invoke-RiffdenCheck ($active+@('editor','cover','--action','add','--path',$pic,'--draft',$kind))
        $beforeCoverSave=Invoke-RiffdenCheck ($active+@('tags','read',$sample))
        if (($null -ne $beforeCoverSave.tags.PSObject.Properties['TITLE']) -ne ($kind -eq 'save')) {
            throw "Unexpected disk change before cover save in $kind"
        }
        $draft=Invoke-RiffdenCheck ($active+@('editor','get'))
        $saved=Invoke-RiffdenCheck ($active+@('editor','save'))
        $new=Invoke-RiffdenCheck ($active+@('editor','get'))
        $value=Invoke-RiffdenCheck ($active+@('tags','read',$sample))
        Write-Host "Draft $kind stagedTitle $($draft.fields.TITLE.value) stagedImages $($draft.pictures.Count) newDirty $($new.dirty) newValue $($new.fields.TITLE.value) diskTags $($value.tags | ConvertTo-Json -Compress) diskImages $($value.pictures.Count)"
        if ($new.dirty -ne ($kind -eq 'preserve') -or $value.pictures.Count -ne 1 -or
            ($null -ne $value.tags.PSObject.Properties['TITLE']) -ne ($kind -in 'merge','save')) {
            throw "Unexpected draft or disk result in $kind"
        }
        if($new.dirty){$null=Invoke-RiffdenCheck ($active+@('editor','discard'))}
    }
    $null=Invoke-RiffdenCheck ($active+@('list','select',$track))
    $filter=Invoke-RiffdenCheck ($active+@('list','filter','--file-field','title','--query','HumanDraft'))
    $after=Invoke-RiffdenCheck ($active+@('list','clear'))
    $query=Invoke-RiffdenCheck ($active+@('list','get'))
    if ($filter.files.Count -ne 3 -or $query.files.Count -ne 2 -or $query.selected.Count) { throw 'Filter kept a stale selection' }
    Write-Host 'PASS live desktop literal fields, distinct covers, compact transport, four draft policies and filter'
    $null=Invoke-RiffdenCheck ($active+@('list','filter'))
    $null=Invoke-RiffdenCheck ($active+@('list','select',$track))

    $track = Join-Path $run 'review 4s.wav'
    New-RiffdenTestWave -Path $track -Seconds 4
    $original = (Get-FileHash -LiteralPath $track).Hash
    $null = Invoke-RiffdenCheck ($active + @('list','import',$track))
    $null = Invoke-RiffdenCheck ($active + @('list','select',$track))
    $null = Invoke-RiffdenCheck ($active + @('tags','set',$track,'--set','COMMENT=comment','--set','TITLE=title',
        '--set','ALBUM=album','--set','ARTIST=artist','--set','COMPOSER=c','--set','LYRICIST=l','--set','DATE=2000','--set','GENRE=genre'))
    $original = (Get-FileHash -LiteralPath $track).Hash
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
    $review=Invoke-RiffdenCheck ($active+@('review','open','--path',$track,'--input',$fixturePath))
    $null=Invoke-RiffdenCheck ($active+@('playback','volume','--volume','0'))
    $null=Invoke-RiffdenCheck ($active+@('playback','follow','--enabled'))
    if ($Hosted) {
        $s=Invoke-RiffdenCheck ($active+@('playback','status'))
        if ($s.volume -ne 0 -or !$s.follow) { throw 'Review player controls did not update.' }
        Write-Host "PASS review volume and follow controls, player status=$($s.state). No audio output requested."
    } else {
        $p=Invoke-RiffdenCheck ($active+@('playback','play'))
        Start-Sleep -Milliseconds 280
        $s=Invoke-RiffdenCheck ($active+@('playback','status'))
        $null=Invoke-RiffdenCheck ($active+@('playback','seek','--position-ms','1000'))
        $paused=Invoke-RiffdenCheck ($active+@('playback','pause'))
        Write-Host "Player initial $($p.state) state $($s.state) position $($s.position_ms) then $($paused.state) at $($paused.position_ms) follow $($paused.follow)"
        if ($s.position_ms -le 0 -or $paused.position_ms -lt 800 -or !$paused.follow -or $paused.state -ne 'paused') { throw 'Player seek or follow failed' }
    }
    # Opening can return before the XAML Loaded event creates the first rows.
    $readyTimer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $reviewReady = Invoke-RiffdenCheck ($active + @('review','status'))
        if ($reviewReady.comparison_rows_created -ge 8) { break }
        Start-Sleep -Milliseconds 80
    } while ($readyTimer.Elapsed.TotalSeconds -lt 5)
    if ($reviewReady.comparison_rows_created -lt 8) { throw 'Review comparison rows did not load.' }
    $text = (1..1024 | ForEach-Object { '[{0:00}:{1:00}.00]line{2}' -f [math]::Floor($_ / 60),($_ % 60),$_ }) -join [Environment]::NewLine
    $long = Join-Path $run 'long.json'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    for ($i = 0; $i -lt 5; $i++) {
        [IO.File]::WriteAllText($long, (@{text = "$text-$i"} | ConvertTo-Json -Compress), [Text.UTF8Encoding]::new($false))
        $afterEdit = Invoke-RiffdenCheck ($active + @('review','edit','--input',$long))
        if ($reviewReady.comparison_rows_created -lt 8 -or $afterEdit.comparison_rows_created -ne $reviewReady.comparison_rows_created -or
            $afterEdit.lines.Count -ne 1024) { throw "Unexpected review controls before=$($reviewReady.comparison_rows_created) after=$($afterEdit.comparison_rows_created) tagrows=$($review.tags.Count) lines=$($afterEdit.lines.Count) length=$($afterEdit.current_lyrics.Length)" }
    }
    Write-Host "PASS D10 rows=$($reviewReady.comparison_rows_created) edits=5 lines=1024 recreated=0 total_ms=$($clock.ElapsedMilliseconds)"
    $edit=Invoke-RiffdenCheck ($active+@('review','edit','--text','[00:01.00]ManualStage'))
    $closed=Invoke-RiffdenCheck ($active+@('review','close','--draft','preserve'))
    $reopen=Invoke-RiffdenCheck ($active+@('review','open','--preview',$review.preview,'--path',$track))
    if (!$closed.preserved -or $reopen.current_lyrics -cne '[00:01.00]ManualStage') { throw 'Review draft not restored' }
    $pending=Invoke-RiffdenCheck ($active+@('review','stage'))
    if (!$pending.staged -or (Get-FileHash -LiteralPath $track).Hash -ne $original) { throw 'Unexpected disk change' }
    $null=Invoke-RiffdenCheck ($active+@('list','remove',$track))
    $null=Invoke-RiffdenCheck ($active+@('list','select',$sample))
    $shown=Invoke-RiffdenCheck ($active+@('list','get'))
    $shownPaths=@($shown.files | ForEach-Object {$_.path})
    Write-Host "Removed $($shownPaths -notcontains $track), picked last $($shown.selected -contains $sample)"
    $oldTrack=Join-Path $run 'untouched.wav'
    Move-Item -LiteralPath $track -Destination $oldTrack
    New-RiffdenTestWave -Path $track -Seconds 2
    $replaceHash=(Get-FileHash -LiteralPath $track).Hash

    $outcome = Invoke-RiffdenCheck ($active + @('match','apply','--preview',$review.preview)) -FullResponse
    if ($outcome.ok -or (Get-FileHash -LiteralPath $track).Hash -ne $replaceHash -or
        (Get-FileHash -LiteralPath $oldTrack).Hash -ne $original) { throw 'Removed review matched a replacement' }
    Write-Host "PASS U08 stale review after removal and same-path replacement, status=$($outcome.status)"
    $null = Invoke-RiffdenCheck ($active + @('task','end',$id))
}

function Test-RiffdenDesktopDisconnect {
    foreach($scenario in @('disconnect','stop')){
        $task=(Invoke-RiffdenCheck @('task','begin')).task_id
        $testdir=Join-Path $run $scenario
        $null=New-Item -ItemType Directory -Path $testdir
        $songs=@(1..48|ForEach-Object { $tempfile=Join-Path $testdir "$_.wav"; New-RiffdenTestWave -Path $tempfile; $tempfile })
        $startSize=(Get-Item -LiteralPath $songs[0]).Length
        $start=[Diagnostics.ProcessStartInfo]::new($cli)
        $start.WorkingDirectory=$run
        $start.CreateNoWindow=$true
        $start.UseShellExecute=$false
        $start.RedirectStandardOutput=$true
        $start.StandardOutputEncoding=[Text.Encoding]::UTF8
        $params=@('--task',$task,'tags','set')+$songs+@('--set','TITLE=Operation')
        $start.Arguments=($params | ForEach-Object {'"'+$_+'"'}) -join ' '
        $client=[Diagnostics.Process]::Start($start)
        try{
          $responseTask=$client.StandardOutput.ReadToEndAsync()
          $clock=[Diagnostics.Stopwatch]::StartNew()
          $first = [IO.FileInfo]::new($songs[0])
          do {
              Start-Sleep -Milliseconds 8
              # Windows can briefly hide the path while replacing this file.
              # Treat only the observed, replaced file as a completed write.
              $first.Refresh()
              $firstWritten = $first.Exists -and $first.Length -ne $startSize
          } until($client.HasExited -or $firstWritten -or $clock.Elapsed.TotalSeconds -gt 12)
          if($client.HasExited -or !$firstWritten) {throw "No active batch for $scenario"}
          if($scenario -eq 'disconnect'){
            $client.Kill()
          }else{
            $stop=Invoke-RiffdenCheck @('task','cancel',$task)
            Write-Host "Cancellation acknowledged $($stop.state)"
          }
          if(-not $client.WaitForExit(30000)){throw "$scenario timeout"}
          $clock.Restart()
          do{
             Start-Sleep -Milliseconds 110
             $status=Invoke-RiffdenCheck @('task','status',$task)
             $busy=$null -ne $status.PSObject.Properties['request_id'] -and $null -ne $status.request_id
          }while($busy -and $clock.Elapsed.TotalSeconds -lt 20)
           if ($busy) { throw "Desktop did not finish $scenario" }
          $committed=@($songs|Where-Object {(Get-Item -LiteralPath $_).Length -ne $startSize})
          Write-Host "Case $scenario task $($status.state) changed $($committed.Count) total $($songs.Count)"
          if($scenario -eq 'disconnect'){
             $history=Invoke-RiffdenCheck @('--task',$task,'tags','history',$songs[0])
             $count=@($history).Count
             if ($count -ne 1 -or $committed.Count -ne 48) { throw 'Disconnect repeated or abandoned a write' }
             $null=Invoke-RiffdenCheck @('task','end',$task)
          }else{
             $reply=ConvertFrom-Json -InputObject ($responseTask.GetAwaiter().GetResult())
             Assert-RiffdenReceipt $reply
             Write-Host "Cancelled receipt exit $($client.ExitCode) status $($reply.status) counts $($reply.data.summary | ConvertTo-Json -Compress)"
             $late=Invoke-RiffdenCheck @('--task',$task,'tags','set',$songs[47],'--set','TITLE=Late') -ExpectedExit 130
             if ($client.ExitCode -ne 130 -or $late.code -ne 'task_stopped' -or $reply.data.summary.total -ne 48 -or
                 $reply.data.summary.written -ne $committed.Count -or $reply.data.summary.unreported) { throw 'Wrong cancellation accounting' }
          }
        }finally{
           if(-not $client.HasExited){$client.Kill();$client.WaitForExit()}
           $client.Dispose()
        }
    }

}

function Test-RiffdenDesktopMidWrite {
    $track = Join-Path $run 'cancel-first.wav'
    New-RiffdenTestWave -Path $track -Seconds 4
    $init = (Invoke-RiffdenCheck @('task','begin')).task_id
    $null = Invoke-RiffdenCheck @('--task',$init,'list','import',$track)
    $null = Invoke-RiffdenCheck @('task','end',$init)
    $original = (Get-FileHash -LiteralPath $track).Hash
    $desktop.Refresh()
    $initialHandle=$desktop.MainWindowHandle
    $second = Join-Path $run 'second.wav'
    $third = Join-Path $run 'third.wav'
    New-RiffdenTestWave -Path $second -Seconds 4096
    New-RiffdenTestWave -Path $third -Seconds 2
    $hash2=(Get-FileHash -LiteralPath $second).Hash
    $hash3=(Get-FileHash -LiteralPath $third).Hash
    $next=(Invoke-RiffdenCheck @('task','begin')).task_id
    $active=@('--task',$next)
    $null=Invoke-RiffdenCheck ($active+@('list','import',$second,$third))
    $null=Invoke-RiffdenCheck ($active+@('list','select',$track,$second,$third))
    $primary = @{
        provider = 'itunes'
        id = 'offline-primary'
        album = 'Fixture'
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

    $todo = @{
      matches = @(
       @{path=$track;candidate=$primary;reviewed_lyrics=$changes.current_lyrics},
       @{path=$second;candidate=$primary;reviewed_lyrics='[00:01.00]Sample2'},
       @{path=$third;candidate=$primary;reviewed_lyrics='[00:01.00]Sample3'}
      )
      field_options = @{ LYRICS = @{enabled=$true;write_mode='tag';overwrite=$true } }
      skip_instrumental_lyrics=$false
    }
    $inputFile = Join-Path $run 'matches.json'
    [IO.File]::WriteAllText($inputFile,($todo|ConvertTo-Json -Depth 9),[Text.UTF8Encoding]::new($false))
    $destination = Join-Path $run 'late'
    $moved = Join-Path $destination 'third.wav'
    $lateFile = Join-Path $run 'organize.json'
    # Use an executable plan. A malformed request could fail without exercising task exclusion.
    $planned = @(Invoke-RiffdenCheck ($active+@('organize','preview',$third,'--destination',$run,'--pattern','late/{filename}','--include-sidecars')))
    if ($planned.Count -ne 1 -or $planned[0].from -ne $third -or $planned[0].to -ne $moved) { throw 'Incorrect move plan' }
    $moveData = @{items=$planned;include_sidecars=$true}
    [IO.File]::WriteAllText($lateFile,($moveData|ConvertTo-Json -Depth 12),[Text.UTF8Encoding]::new($false))
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
    $desktop.Refresh()
    $window=[System.Windows.Automation.AutomationElement]::FromHandle($initialHandle)
    if($window.Current.ProcessId -ne $desktop.Id){throw 'Wrong desktop window'}
    $scope = [System.Windows.Automation.TreeScope]::Descendants
    $property=[System.Windows.Automation.AutomationElement]::AutomationIdProperty
    $button=$window.FindFirst($scope,[System.Windows.Automation.PropertyCondition]::new($property,'CancelAgent'))
    if(!$button -or !$button.Current.IsEnabled -or $button.Current.IsOffscreen) { throw 'No usable cancel button' }
    $invoke=$button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    $start = [Diagnostics.ProcessStartInfo]::new($cli)
    $start.WorkingDirectory=$run
    $start.CreateNoWindow=$true
    $start.UseShellExecute=$false
    $start.RedirectStandardOutput=$true
    $start.StandardOutputEncoding=[Text.Encoding]::UTF8
    $params=$active+@('match','apply','--input',$inputFile)
    $start.Arguments=($params|ForEach-Object{'"'+$_+'"'}) -join ' '
    $client=[Diagnostics.Process]::Start($start)
    try{
        $response=$client.StandardOutput.ReadToEndAsync()
        $clock=[Diagnostics.Stopwatch]::StartNew()
        $sawSecond=$false
        # The desktop refuses concurrent commands instead of queueing them for later execution.
        do {
            $running = Invoke-RiffdenCheck @('task','status',$next)
            # The status process can win the launch race on a busy runner. An idle
            # task omits request_id; still require observing this exact active batch.
            $inFlight = $null -ne $running.PSObject.Properties['request_id'] -and $running.request_id
            if ($inFlight) { break }
            Start-Sleep -Milliseconds 3
        } until ($client.HasExited -or $clock.Elapsed.TotalSeconds -gt 5)
        if (!$inFlight -or $running.command -ne 'batch_apply') { throw 'Missed running batch' }
        $conflict = Invoke-RiffdenCheck ($active+@('organize','apply','--input',$lateFile)) -ExpectedExit 4
        if ($conflict.code -ne 'busy' -or (Test-Path -LiteralPath $destination)) { throw 'Concurrent move entered the running batch' }
        Write-Host 'PASS concurrent archive rejected as busy while match apply holds the desktop'
        do {
            $stageFiles=[IO.Directory]::GetFiles($run,'.second.musictag-*.wav')
            if ($stageFiles.Count -gt 0) {
                $sawSecond=$true
                $seenAt=$clock.ElapsedMilliseconds
                $invoke.Invoke()
                break
            }
            Start-Sleep -Milliseconds 4
        } until($client.HasExited -or $clock.Elapsed.TotalSeconds -gt 20)
        if(!$client.WaitForExit(30000)){throw 'Match apply timeout'}
        $reply=$response.GetAwaiter().GetResult()|ConvertFrom-Json
        if(!$sawSecond){ Write-Host "Missed second stage: $($reply |ConvertTo-Json -Depth 7 -Compress)"; throw 'Missed second file' }
        Assert-RiffdenReceipt $reply
        $summary=$reply.data.summary
        Write-Host "Button invoked on second file at $seenAt ms, returned $($clock.ElapsedMilliseconds) ms. Exit $($client.ExitCode) status $($reply.status)"
        Write-Host "Summary $($summary|ConvertTo-Json -Compress)"
        if($client.ExitCode -ne 130){throw 'Cancellation did not reach match apply'}
        $status=Invoke-RiffdenCheck @('task','status',$next)
        $late=Invoke-RiffdenCheck ($active+@('organize','apply','--input',$lateFile)) -ExpectedExit 130
        $retry=Invoke-RiffdenCheck ($active+@('match','apply','--input',$inputFile)) -ExpectedExit 130
        Write-Host "State $($status.state), archive $($late.code), retry $($retry.code)"
        if ($status.state -ne 'stopped' -or $late.code -ne 'task_stopped' -or $retry.code -ne 'task_stopped') { throw 'Late task commands were not stopped.' }
        if ((Get-FileHash -LiteralPath $third).Hash -ne $hash3 -or (Test-Path -LiteralPath $destination)) { throw 'Third track moved or changed' }
        $match2=(Get-FileHash -LiteralPath $second).Hash -eq $hash2
        if (!$match2 -or $summary.total -ne 3 -or $summary.written -ne 1 -or $summary.interrupted -ne 1 -or
            $summary.not_started -ne 1 -or $summary.unreported) { throw 'Started / interrupted / unstarted tracks not distinguished' }
        $after1=Invoke-RiffdenCheck @('tags','read',$track)
        $after2=Invoke-RiffdenCheck @('tags','read',$second)
        if($after1.tags.LYRICS[0] -ne $changes.current_lyrics){throw 'First track did not contain reviewed output'}
        Write-Host "First matched reviewed lyrics, second identical $match2, third identical True, destination not created $(!(Test-Path -LiteralPath $destination))"
        $newTask=Invoke-RiffdenCheck @('task','begin')
        $null=Invoke-RiffdenCheck @('task','end',$newTask.task_id)
        if ((Test-Path -LiteralPath $destination) -or !(Test-Path -LiteralPath $third)) { throw 'Deferred move started after cancellation' }
        Write-Host "New test session accepted after cancellation"
    } finally {
        if (!$client.HasExited){$client.Kill();$client.WaitForExit()}
        $client.Dispose()
    }
}

function Test-RiffdenDesktopLargeLibrary {
    $many = Join-Path $run 'many'
    $null = New-Item -ItemType Directory -Path $many
    $base = Join-Path $run 'template.wav'
    New-RiffdenTestWave -Path $base
    $wave = [IO.File]::ReadAllBytes($base)
    for ($i=0; $i -lt 10000; $i++) {
        [IO.File]::WriteAllBytes((Join-Path $many ("rdperf{0:D5}.wav" -f $i)), $wave)
    }
    $id = (Invoke-RiffdenCheck @('task','begin')).task_id
    $active = @('--task',$id)
    if (!$Hosted) {
        $hidden = Invoke-RiffdenCheck ($active + @('window','hide'))
        if ($hidden.visible -or !$hidden.tray) { throw 'Tray icon was not available while hidden' }
        if (!(Invoke-RiffdenCheck ($active + @('window','show'))).visible) { throw 'Main window did not return from tray' }
        Write-Host 'PASS tray hide/show'
    }
    $null = Invoke-RiffdenCheck ($active + @('list','clear'))
    $null = Invoke-RiffdenCheck ($active + @('list','filter','--file-field','name','--query','rdperf00000'))
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $null = Invoke-RiffdenCheck ($active + @('list','import',$many)) -TimeoutSeconds 240
    $desktop.Refresh()
    Write-Host "10000-file import through live CLI ms=$($clock.ElapsedMilliseconds) working_set=$($desktop.WorkingSet64)"
    $null = Invoke-RiffdenCheck ($active + @('task','end',$id))
    $desktop.Refresh()
    $window = [System.Windows.Automation.AutomationElement]::FromHandle($desktop.MainWindowHandle)
    if ($window.Current.ProcessId -ne $desktop.Id) { throw 'Wrong performance window' }
    $scope = [System.Windows.Automation.TreeScope]::Descendants
    $property = [System.Windows.Automation.AutomationElement]::AutomationIdProperty
    $summary = $window.FindFirst($scope, [System.Windows.Automation.PropertyCondition]::new($property,'LibrarySummary'))
    $filter = $window.FindFirst($scope, [System.Windows.Automation.PropertyCondition]::new($property,'LibraryFilter'))
    if (!$summary -or !$filter) { throw 'Missing library UI automation peers' }
    $edit = $filter.FindFirst([System.Windows.Automation.TreeScope]::Subtree, [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::IsValuePatternAvailableProperty, $true))
    if (!$edit) { throw 'No editable filter box' }
    $inputPattern = $edit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    foreach ($sample in @(@('rdperf',10000),@('rdperf0000',10),@('rdperf-miss',0),@('rdperf0',10000),@('rdperf00000',1))) {
        $query = $sample[0]
        $expected = $sample[1]
        $clock.Restart()
        $inputPattern.SetValue($query)
        do {
            Start-Sleep -Milliseconds 12
            $text = $summary.Current.Name
            $rows = $text.Split('/')[0] -replace '\D',''
        } until (($rows.Length -gt 0 -and [int]$rows -eq $expected) -or $clock.Elapsed.TotalSeconds -gt 5)
        $ms = $clock.ElapsedMilliseconds
        $state = Invoke-RiffdenCheck @('window','status')
        if ($state.filter -ne $query -or $state.visible_files -ne $expected -or [int]$rows -ne $expected) {
            throw "Unexpected filter state, expected=$expected automation=$text actual=$($state.visible_files) query=$($state.filter)"
        }
        $desktop.Refresh()
        Write-Host "PASS D09 rows=$expected filter_to_visible_summary_ms=$ms peak_working_set_bytes=$($desktop.PeakWorkingSet64)"
    }
    Write-Host 'PASS 10000-file import through live CLI and five UI filters'
}

Test-RiffdenDesktopSources
Test-RiffdenDesktopDrafts
Test-RiffdenDesktopDisconnect
Test-RiffdenDesktopMidWrite
Test-RiffdenDesktopLargeLibrary
