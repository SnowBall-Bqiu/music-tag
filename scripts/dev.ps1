[CmdletBinding()]
param(
    [switch]$NoInitialBuild,
    [switch]$Once,
    [switch]$RebuildWhenClosed,
    [string]$PreviewDirectory
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$repoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$projectRoot = Join-Path $repoRoot 'apps/MusicTag.WinUI'
$project = Join-Path $projectRoot 'MusicTag.WinUI.csproj'
$output = Join-Path $projectRoot 'bin/x64/Debug/net10.0-windows10.0.19041.0/win-x64'
if ($PreviewDirectory) {
    $previewPath = if ([IO.Path]::IsPathRooted($PreviewDirectory)) { $PreviewDirectory } else { Join-Path $repoRoot $PreviewDirectory }
    $output = [IO.Path]::GetFullPath($previewPath)
}
$executable = Join-Path $output 'MusicTag.WinUI.exe'
$devRoot = Join-Path $repoRoot '.build/dev'
New-Item -ItemType Directory -Force -Path $devRoot | Out-Null
$env:DOTNET_CLI_HOME = Join-Path $projectRoot '.build/dotnet'
$env:NUGET_PACKAGES = Join-Path $projectRoot '.build/nuget'
$env:DOTNET_SKIP_FIRST_TIME_EXPERIENCE = '1'
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$env:DOTNET_NOLOGO = '1'
$pidPath = Join-Path $devRoot 'watcher.pid'
$logPath = Join-Path $devRoot 'watcher.log'

function Write-Status([string]$Message) {
    $line = "$(Get-Date -Format 'HH:mm:ss') $Message"
    Write-Host $line
    Add-Content -LiteralPath $logPath -Value $line -Encoding utf8
}

function Get-SourceStamp {
    # Prune build/package directories before enumerating them. The local NuGet
    # cache can contain many thousands of files and is unrelated to UI changes.
    $pending = [Collections.Generic.Stack[IO.DirectoryInfo]]::new()
    $pending.Push([IO.DirectoryInfo]::new($projectRoot))
    $sources = [Collections.Generic.List[IO.FileInfo]]::new()
    while ($pending.Count -gt 0) {
        $directory = $pending.Pop()
        foreach ($file in $directory.EnumerateFiles()) {
            if ($file.Extension -in @('.cs', '.xaml', '.csproj', '.manifest', '.json', '.resw', '.png', '.ico')) { $sources.Add($file) }
        }
        foreach ($child in $directory.EnumerateDirectories()) {
            if ($child.Name -notin @('bin', 'obj', '.build', '.git')) { $pending.Push($child) }
        }
    }
    $files = $sources | Sort-Object FullName
    return ($files | ForEach-Object { "$($_.FullName)|$($_.Length)|$($_.LastWriteTimeUtc.Ticks)" }) -join "`n"
}

function Get-PreviewProcess {
    return Get-Process -Name 'MusicTag.WinUI' -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $executable } | Select-Object -First 1
}

function Copy-NativeLibraries {
    $core = Join-Path $repoRoot 'target/debug/music_tag_core.dll'
    if (-not (Test-Path -LiteralPath $core)) { $core = Join-Path $repoRoot 'target/debug/deps/music_tag_core.dll' }
    $native = Join-Path $repoRoot '.build/bin/music_tag_native.dll'
    foreach ($library in @($core, $native)) {
        if (-not (Test-Path -LiteralPath $library)) { throw "Missing $library. Run scripts/build.ps1 -Configuration Debug first." }
        Copy-Item -LiteralPath $library -Destination $output -Force
    }
}

function Close-Preview {
    $preview = Get-PreviewProcess
    if ($preview) {
        [void]$preview.CloseMainWindow()
        if (-not $preview.WaitForExit(1500)) {
            Write-Status 'The preview is still open. Resolve its unsaved-changes dialog or close it to continue rebuilding.'
            return $false
        }
    }
    return $true
}

function Build-Preview {
    Write-Status 'Building the WinUI 3 development UI (no tests).'
    $buildLog = Join-Path $devRoot 'build.log'
    $outputArgument = '-p:OutDir=' + $output.Replace('\', '/') + '/'
    & dotnet build $project -c Debug -p:Platform=x64 $outputArgument --no-restore --nologo *> $buildLog
    if ($LASTEXITCODE -ne 0) {
        Write-Status "Build failed; details: $buildLog"
        Get-Content -LiteralPath $buildLog -Tail 25 | Write-Host
        return $false
    }
    foreach ($asset in @('Assets/Riffden.png', 'Assets/Riffden.ico')) {
        $assetPath = Join-Path $output $asset
        if (-not (Test-Path -LiteralPath $assetPath -PathType Leaf) -or (Get-Item -LiteralPath $assetPath).Length -eq 0) {
            Write-Status "Build output is incomplete: missing brand asset $asset."
            return $false
        }
    }
    Copy-NativeLibraries
    return $true
}

function Open-Preview {
    $preview = Get-PreviewProcess
    if (-not $preview) {
        # The user explicitly requested a visible, interactive preview window.
        $preview = Start-Process -FilePath $executable -WorkingDirectory $output -PassThru
    }
    Write-Status "WinUI 3 preview running, PID $($preview.Id)."
    return $preview
}

# The lock prevents two watchers from rebuilding/restarting the same preview.
$lock = $null
try {
    $lock = [IO.File]::Open((Join-Path $devRoot 'watcher.lock'), [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
} catch { throw 'A Riffden UI watcher is already running. See .build/dev/watcher.pid.' }

Push-Location -LiteralPath $repoRoot
try {
    Set-Content -LiteralPath $pidPath -Value $PID -Encoding ascii
    $deferredBuild = $RebuildWhenClosed.IsPresent
    if ($deferredBuild -and -not (Get-PreviewProcess)) {
        # There is no live editor to protect, so do not open an outdated build
        # merely to wait for it to close again.
        if (-not (Build-Preview)) { throw 'Initial UI build failed.' }
        $deferredBuild = $false
    }
    if (-not $NoInitialBuild -and -not $RebuildWhenClosed) {
        if (-not (Close-Preview)) { throw 'The preview has unsaved changes. Close it, then restart this script.' }
        if (-not (Build-Preview)) { throw 'Initial UI build failed.' }
    }
    if (-not (Test-Path -LiteralPath $executable)) { throw "Missing preview executable: $executable" }
    $preview = Open-Preview
    if ($Once) { return }
    Write-Status 'Watching C#/XAML and localization resources. Saved edits rebuild and restart this window. Ctrl+C stops the watcher.'
    $previous = Get-SourceStamp
    $pendingBuild = $deferredBuild
    if ($pendingBuild) { Write-Status 'Latest build queued. Keeping the current window and edits intact; rebuilding after it closes normally.' }
    while ($true) {
        Start-Sleep -Milliseconds 700
        $current = Get-SourceStamp
        if ($current -eq $previous) {
            if (-not $pendingBuild -or (Get-PreviewProcess)) { continue }
        } else {
            # Debounce editor save bursts before touching the running window.
            Start-Sleep -Milliseconds 400
            $previous = Get-SourceStamp
            $pendingBuild = $true
            if (-not (Close-Preview)) { continue }
        }
        $pendingBuild = $false
        if (Build-Preview) { $preview = Open-Preview }
        else { Write-Status 'Waiting for the next saved edit to retry.' }
    }
} finally {
    Remove-Item -LiteralPath $pidPath -ErrorAction SilentlyContinue
    if ($lock) { $lock.Dispose() }
    Pop-Location
}
