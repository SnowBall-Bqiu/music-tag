# Offline protocol fixture. Creates an isolated registration owned by this
# process, reads requests, deliberately omits a receipt and never touches audio.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Cli)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$executable = (Resolve-Path -LiteralPath $Cli).Path
$root = [IO.Directory]::CreateTempSubdirectory('riffden-stall-').FullName
$instanceId = [guid]::NewGuid().ToString('N')
$pipeName = "Riffden.v1.$instanceId"
$registration = Join-Path $root "cache/desktop/$instanceId.json"
$null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($registration))
$encoding = [Text.UTF8Encoding]::new($false)

function New-RiffdenFixturePipe {
    return [IO.Pipes.NamedPipeServerStream]::new($pipeName, [IO.Pipes.PipeDirection]::InOut,
        2, [IO.Pipes.PipeTransmissionMode]::Byte, [IO.Pipes.PipeOptions]::Asynchronous -bor [IO.Pipes.PipeOptions]::CurrentUserOnly)
}

function Read-RiffdenFixtureFrame([IO.Pipes.NamedPipeServerStream]$Pipe) {
    if (-not $Pipe.WaitForConnectionAsync().Wait(5000)) { throw 'Missing desktop request' }
    $head = [byte[]]::new(4)
    $Pipe.ReadExactly($head, 0, 4)
    $size = [BitConverter]::ToUInt32($head)
    if ($size -gt 8192) { throw 'Unexpected test request length' }
    $message = [byte[]]::new($size)
    $Pipe.ReadExactly($message, 0, $size)
    return ($encoding.GetString($message) | ConvertFrom-Json)
}

function Send-RiffdenFixtureFrame([IO.Pipes.NamedPipeServerStream]$Pipe, [hashtable]$Data) {
    $bytes = $encoding.GetBytes(($Data | ConvertTo-Json -Depth 4 -Compress))
    $Pipe.Write([BitConverter]::GetBytes([uint32]$bytes.Length), 0, 4)
    $Pipe.Write($bytes, 0, $bytes.Length)
    $Pipe.Flush()
}

function Test-RiffdenStall([string]$Case) {
    $pipe = New-RiffdenFixturePipe
    $control = New-RiffdenFixturePipe
    $process = $null
    $timer = [Diagnostics.Stopwatch]::StartNew()
    try {
        $start = [Diagnostics.ProcessStartInfo]::new($executable)
        $start.WorkingDirectory = $root
        $start.CreateNoWindow = $true
        $start.UseShellExecute = $false
        $start.RedirectStandardOutput = $true
        $start.StandardOutputEncoding = $encoding
        foreach ($word in @('--data-dir', $root, '--desktop-idle-ms', '650', '--cancel-wait-ms', '450', '--request-id', $Case)) {
            $start.ArgumentList.Add($word)
        }
        $operation = if ($Case -eq 'cancel') { @('task', 'cancel', "$instanceId.task") } else { @('tags', 'set', 'example.wav', '--set', 'TITLE=fixture') }
        foreach ($word in $operation) { $start.ArgumentList.Add($word) }
        $process = [Diagnostics.Process]::Start($start)
        $receipt = $process.StandardOutput.ReadToEndAsync()
        $request = Read-RiffdenFixtureFrame $pipe
        if ($request.request_id -ne $Case) { throw 'Request ID lost' }
        if ($Case -eq 'cancel') {
            if ($request.command -ne 'task_cancel') { throw 'Wrong control frame' }
        } elseif ($Case -eq 'progress') {
            foreach ($number in 1..4) {
                Start-Sleep -Milliseconds 245
                Send-RiffdenFixtureFrame $pipe @{ progress = @{ done = $number } }
            }
            Send-RiffdenFixtureFrame $pipe @{ ok = $true; data = @{ succeeded = @(); failed = @(); uncertain = @(); cancelled = $false } }
        } else {
            if ($request.command -ne 'save') { throw 'Missing write frame' }
            $cancel = Read-RiffdenFixtureFrame $control
            if ($cancel.command -ne 'task_cancel' -or $cancel.args.request_id -ne $Case) {
                throw 'Cancellation was not tied to the original request'
            }
            if ($Case -eq 'ack') { Send-RiffdenFixtureFrame $control @{ ok = $true; data = @{ state = 'stopped' } } }
        }
        if (-not $process.WaitForExit(6000)) { throw 'CLI stalled after timeouts' }
        $result = $receipt.GetAwaiter().GetResult() | ConvertFrom-Json
        if ($Case -eq 'progress') {
            if ($process.ExitCode -ne 0 -or $result.status -ne 'success') { throw 'Useful progress failed to renew the timeout' }
        } elseif ($process.ExitCode -ne 5 -or $result.error.code -ne 'outcome_unknown' -or $result.status -ne 'uncertain') {
            throw "Missing final receipt should be uncertain in $Case"
        }
        if ($result.mode -ne 'desktop' -or (Test-Path -LiteralPath (Join-Path $root 'MusicTag.db'))) {
            throw 'The missing write receipt triggered a local replay'
        }
        Write-Output "PASS desktop transport $Case ($($timer.ElapsedMilliseconds) ms)"
    } finally {
        $pipe.Dispose()
        $control.Dispose()
        if ($null -ne $process) {
            if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
            $process.Dispose()
        }
    }
}

try {
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    $record = @{ instance = $instanceId; pid = $PID; session = $session; protocol = 1 }
    [IO.File]::WriteAllText($registration, ($record | ConvertTo-Json -Compress), $encoding)
    foreach ($case in 'silent', 'ack', 'cancel', 'progress') { Test-RiffdenStall $case }
} finally {
    $resolved = (Resolve-Path -LiteralPath $root).Path
    if ([IO.Path]::GetDirectoryName($resolved) -eq [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -and
        [IO.Path]::GetFileName($resolved).StartsWith('riffden-stall-') -and $resolved -eq $root) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
