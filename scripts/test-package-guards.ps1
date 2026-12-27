# Never use an installed package. Every sentinel is created inside this test.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$base = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\.build'))
$null = [IO.Directory]::CreateDirectory($base)
if ((Get-Item -LiteralPath $base).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Unsafe test directory' }
$name = 'test-package-' + [Guid]::NewGuid().ToString('N')
$work = Join-Path $base $name
$null = New-Item -ItemType Directory -Path $work
try {
    $index = 0
    foreach ($relative in 'MusicTag.settings.json','MusicTag.db','MusicTag.db-wal','music.flac','error.log',
        'credentials/lastfm-synthetic.key','logs/application.log','backups/tag.wav','move-recovery/journal.json','tasks/task.json','testfile/private.wav') {
        $index++
        $target = Join-Path $work "data-$index"
        $sentinel = Join-Path $target $relative
        $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($sentinel))
        [IO.File]::WriteAllText($sentinel,'Generated fixture only')
        $digest = (Get-FileHash -LiteralPath $sentinel).Hash
        $refused = $false
        try { & (Join-Path $PSScriptRoot 'package-windows.ps1') -PackageDirectory $target }
        catch {
            if ($_.Exception.Message -notmatch '^Unapproved release file|^User directory in package') { throw }
            $refused = $true
        }
        if (!$refused -or (Test-Path -LiteralPath "$target.zip") -or (Test-Path -LiteralPath "$target.zip.sha256")) {
            throw "Packaged $relative"
        }
        if ($index -eq 1) {
            $refused = $false
            try { & (Join-Path $PSScriptRoot 'build.ps1') -PackageDirectory $target -Offline -SkipNative -SkipUI }
            catch {
                if ($_.Exception.Message -notlike '*new or empty directory*') { throw }
                $refused = $true
            }
            if (!$refused -or @(Get-ChildItem -LiteralPath $target -Force).Count -ne 1) { throw 'Modified a used folder' }
        }
        if ((Get-FileHash -LiteralPath $sentinel).Hash -ne $digest) { throw "Overwrote $relative" }
    }
    . (Join-Path $PSScriptRoot 'release-paths.ps1')
    $priorCargo = $env:CARGO_HOME
    $priorFlags = $env:CARGO_ENCODED_RUSTFLAGS
    $priorPlain = $env:RUSTFLAGS
    try {
        $env:CARGO_HOME = Join-Path $work ('cargo home ' + [char]0x66f2)
        $env:RUSTFLAGS = '-C opt-level=2'
        $env:CARGO_ENCODED_RUSTFLAGS = $null
        $flags = (Get-RiffdenReleaseRustFlags).Split([char]31)
        if ($flags[0] -ne '-C' -or $flags[1] -ne 'opt-level=2' -or
            $flags -notcontains "--remap-path-prefix=$env:CARGO_HOME=/riffden/cargo") { throw 'Lost release flags' }
        $env:CARGO_ENCODED_RUSTFLAGS = '--cfg' + [char]31 + 'example="two words"'
        $flags = (Get-RiffdenReleaseRustFlags).Split([char]31)
        if ($flags[1] -ne 'example="two words"' -or $flags -contains 'opt-level=2') { throw 'Lost encoded flags' }
        $cases = 0
        foreach ($dir in (Get-RiffdenBuildRoots).Values) {
            foreach ($encoding in [Text.Encoding]::UTF8,[Text.Encoding]::Unicode) {
                $cases++
                $target = [IO.Directory]::CreateDirectory((Join-Path $work "paths-$cases")).FullName
                $dll = Join-Path $target 'music_tag_core.dll'
                $local = Join-Path $dir 'dependency/src/lib.rs'
                if ($cases % 2 -eq 0) { $local = $local.Replace('\','/') }
                [IO.File]::WriteAllBytes($dll,[byte[]](@(1,2,3) + $encoding.GetBytes($local)))
                $refused = $false
                try { & (Join-Path $PSScriptRoot 'package-windows.ps1') -PackageDirectory $target }
                catch {
                    if ($_.Exception.Message -notlike 'Local build path in release binary*') { throw }
                    $refused = $true
                }
                if (!$refused -or (Test-Path -LiteralPath "$target.zip")) { throw 'Embedded build path was packaged' }
                [IO.File]::WriteAllBytes($dll,$encoding.GetBytes('/riffden/cargo/registry/src/lib.rs'))
                Assert-RiffdenReleasePaths $dll
            }
        }
        Write-Host "PASS $cases binary path sentinels and Rust flags with spaces"
    } finally {
        $env:CARGO_HOME = $priorCargo
        $env:CARGO_ENCODED_RUSTFLAGS = $priorFlags
        $env:RUSTFLAGS = $priorPlain
    }
    $target = [IO.Directory]::CreateDirectory((Join-Path $work 'license-check')).FullName
    foreach ($document in 'LICENSE','COPYRIGHT.md','COPYRIGHT.en.md','PRIVACY.md') {
        $fixture = Join-Path $target $document
        foreach ($expected in "Missing release file $document","Release $document differs from the project file") {
            $refused = $false
            try { & (Join-Path $PSScriptRoot 'package-windows.ps1') -PackageDirectory $target }
            catch {
                if ($_.Exception.Message -ne $expected) { throw }
                $refused = $true
            }
            if (!$refused -or (Test-Path -LiteralPath "$target.zip")) { throw "Invalid $document was packaged" }
            [IO.File]::WriteAllText($fixture, 'Incomplete document fixture')
        }
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot "../$document") -Destination $fixture -Force
        Write-Host "PASS missing and modified $document are rejected"
    }
    $old = Join-Path $work 'published.zip'
    [IO.File]::WriteAllText($old,'Simulated previous archive')
    $hash = (Get-FileHash -LiteralPath $old).Hash
    $refused = $false
    try { & (Join-Path $PSScriptRoot 'build.ps1') -PackageDirectory (Join-Path $work 'published') -Offline -SkipNative -SkipUI }
    catch {
        if ($_.Exception.Message -notlike '*Refusing to overwrite*') { throw }
        $refused = $true
    }
    if (!$refused -or (Get-FileHash -LiteralPath $old).Hash -ne $hash) { throw 'Overwrote previous archive' }
    Write-Host "PASS package guards: $index user data sentinels, occupied installation and existing release"
} finally {
    $created = Get-Item -LiteralPath $work
    if ($created.Parent.FullName -eq $base -and $created.Name -eq $name -and
        !($created.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $created.FullName -Recurse -Force
    }
}
