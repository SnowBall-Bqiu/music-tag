[CmdletBinding()]
param(
    [switch]$SkipNative,
    [switch]$SkipUI,
    [switch]$Online,
    [switch]$Offline,
    # Opt-in only: originals are read and hashed; writes use .build copies.
    [string]$TestFilesDirectory
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$repoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))

function Invoke-Checked {
    param([string]$File, [string[]]$Arguments)
    & $File @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$File failed with exit code $LASTEXITCODE" }
}

$priorNativePath = $env:MUSIC_TAG_NATIVE_PATH
$priorTagLibFixtures = $env:MUSIC_TAG_TAGLIB_FIXTURES
$priorUserFixtures = $env:MUSIC_TAG_USER_FIXTURES
$priorCredentials = $env:RIFFDEN_CREDENTIAL_DIR
$env:RIFFDEN_CREDENTIAL_DIR = Join-Path $repoRoot ('.build/test-credentials-' + [guid]::NewGuid().ToString('N'))
Push-Location -LiteralPath $repoRoot
try {
    if ($Online -and $Offline) { throw 'Run optional live checks separately from the offline suite.' }
    if ($SkipNative -and $TestFilesDirectory) {
        throw '-TestFilesDirectory requires native regression tests; omit -SkipNative.'
    }
    if ($TestFilesDirectory) {
        $testFiles = Get-Item -LiteralPath $TestFilesDirectory -ErrorAction Stop
        if (-not $testFiles.PSIsContainer) { throw '-TestFilesDirectory must name the explicitly authorized four-FLAC fixture directory.' }
        $env:MUSIC_TAG_USER_FIXTURES = $testFiles.FullName
    }
    Invoke-Checked 'cargo' @('fmt', '--all', '--', '--check')
    $testArguments = @('test', '--workspace', '--locked')
    if ($Offline) { $testArguments += '--offline' }
    Invoke-Checked 'cargo' $testArguments

    if (-not $SkipNative) {
        $nativeDll = Join-Path $repoRoot '.build/bin/music_tag_native.dll'
        if (-not (Test-Path -LiteralPath $nativeDll)) { throw 'Build the native bridge with scripts/build-native.ps1 before running native integration tests, or pass -SkipNative.' }
        $env:MUSIC_TAG_NATIVE_PATH = $nativeDll
        $tagLibFixtures = if ($priorTagLibFixtures) { $priorTagLibFixtures } else { Join-Path $repoRoot '.build/deps/taglib-2.3.2/tests/data' }
        if (-not (Test-Path -LiteralPath (Join-Path $tagLibFixtures 'no-tags.m4a'))) { throw 'Official TagLib fixtures are missing. Build native dependencies first or set MUSIC_TAG_TAGLIB_FIXTURES to their tests/data directory.' }
        $env:MUSIC_TAG_TAGLIB_FIXTURES = (Resolve-Path -LiteralPath $tagLibFixtures).Path
        $nativeTests = @('test', '-p', 'music-tag-taglib', '--test', 'native_roundtrip', '--locked')
        if ($Offline) { $nativeTests += '--offline' }
        $nativeTests += @('--', '--ignored')
        Invoke-Checked 'cargo' $nativeTests
        $cacheTests = @('test', '-p', 'music-tag-taglib', '--lib', '--locked')
        if ($Offline) { $cacheTests += '--offline' }
        $cacheTests += @('--', 'reuses_validated_library_across_threads', '--ignored')
        Invoke-Checked 'cargo' $cacheTests

        $coreNativeTests = @('test', '-p', 'music-tag-core', '--test', 'workflows', '--test', 'local_sources_removed', '--test', 'local_only', '--test', 'online_application', '--test', 'lyrics_review', '--test', 'cli', '--locked')
        if ($Offline) { $coreNativeTests += '--offline' }
        $coreNativeTests += @('--', '--ignored')
        Invoke-Checked 'cargo' $coreNativeTests

        $writePolicyTests = @('test', '-p', 'music-tag-core', '--lib', '--locked')
        if ($Offline) { $writePolicyTests += '--offline' }
        $writePolicyTests += @('--', '--ignored')
        Invoke-Checked 'cargo' $writePolicyTests

        $videoTests = @('test', '-p', 'music-tag-core', '--test', 'user_fixture_regression', '--locked')
        if ($Offline) { $videoTests += '--offline' }
        $videoTests += @('--', 'mp4_video_handler', '--ignored')
        Invoke-Checked 'cargo' $videoTests

        if ($TestFilesDirectory) {
            $userTests = @('test', '-p', 'music-tag-core', '--test', 'user_fixture_regression', '--locked')
            if ($Offline) { $userTests += '--offline' }
            $userTests += @('--', 'four_flac_copies', '--ignored', '--nocapture')
            Invoke-Checked 'cargo' $userTests
        }
    }
    if ($Online) {
        $onlineTests = @('test', '-p', 'music-tag-providers', '--locked', 'live_search_details_and_artwork')
        if ($Offline) { $onlineTests += '--offline' }
        $onlineTests += @('--', '--ignored', '--nocapture')
        Invoke-Checked 'cargo' $onlineTests
    }
    if (-not $SkipUI) {
        # Exercise the real import call layer without opening a WinUI window.
        & (Join-Path $PSScriptRoot 'test-import-regression.ps1') -NoRestore:$Offline
        $ui = @('build', 'apps/MusicTag.WinUI/MusicTag.WinUI.csproj', '-c', 'Release', '-p:Platform=x64')
        if ($Offline) { $ui += '--no-restore' }
        Invoke-Checked 'dotnet' $ui
    }
    Write-Host 'Requested checks passed.'
} finally {
    $env:MUSIC_TAG_NATIVE_PATH = $priorNativePath
    $env:MUSIC_TAG_TAGLIB_FIXTURES = $priorTagLibFixtures
    $env:MUSIC_TAG_USER_FIXTURES = $priorUserFixtures
    $env:RIFFDEN_CREDENTIAL_DIR = $priorCredentials
    Pop-Location
}
