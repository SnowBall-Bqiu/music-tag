[CmdletBinding()]
param(
    [ValidateSet('Release', 'Debug')][string]$Configuration = 'Release',
    [switch]$SkipNative,
    [switch]$SkipUI,
    [switch]$Offline,
    [string]$PackageDirectory
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$repoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$manifest = Get-Content -Raw -LiteralPath (Join-Path $repoRoot 'Cargo.toml')
$version = [regex]::Match($manifest, '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"').Groups[1].Value
if (!$version) { throw 'Missing Cargo workspace version' }
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
$name = "Riffden-$version-win-x64-$Configuration-$stamp"
$destination = if ($PackageDirectory) { [IO.Path]::GetFullPath($PackageDirectory) } else { Join-Path $repoRoot "dist/releases/$name" }
if (Test-Path -LiteralPath $destination) {
    $target = Get-Item -Force -LiteralPath $destination
    if (!$target.PSIsContainer -or ($target.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Get-ChildItem -Force -LiteralPath $destination | Select-Object -First 1)) {
        throw "PackageDirectory must be a new or empty directory. Keep your installed copy separate: $destination"
    }
}
if ((Test-Path -LiteralPath "$destination.zip") -or (Test-Path -LiteralPath "$destination.zip.sha256")) {
    throw "Refusing to overwrite an earlier release: $destination.zip"
}
$nativeDll = Join-Path $repoRoot ".build/native/$Configuration/music_tag_native.dll"
$cargoTarget = Join-Path $repoRoot 'target'

function Invoke-Checked {
    param([string]$File, [string[]]$Arguments)
    & $File @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$File failed with exit code $LASTEXITCODE" }
}

Push-Location -LiteralPath $repoRoot
try {
    if ($env:OS -ne 'Windows_NT') { throw 'The WinUI 3 application and TagLib bridge require Windows x64.' }
    if (-not $SkipNative) { & (Join-Path $PSScriptRoot 'build-native.ps1') -Configuration $Configuration -Offline:$Offline }
    if (-not (Test-Path -LiteralPath $nativeDll)) { throw "Missing native bridge $nativeDll. Build it first or omit -SkipNative." }

    $cargoArguments = @('build', '--workspace', '--locked', '--target-dir', $cargoTarget)
    if ($Configuration -eq 'Release') { $cargoArguments += '--release' }
    if ($Offline) { $cargoArguments += '--offline' }
    if ($Configuration -eq 'Release') {
        . (Join-Path $PSScriptRoot 'release-paths.ps1')
        $originalFlags = $env:CARGO_ENCODED_RUSTFLAGS
        try {
            $env:CARGO_ENCODED_RUSTFLAGS = Get-RiffdenReleaseRustFlags
            Invoke-Checked 'cargo' $cargoArguments
        } finally { $env:CARGO_ENCODED_RUSTFLAGS = $originalFlags }
    } else { Invoke-Checked 'cargo' $cargoArguments }
    $rustOutput = Join-Path $cargoTarget $Configuration.ToLowerInvariant()
    $coreDll = Join-Path $rustOutput 'music_tag_core.dll'
    $cli = Join-Path $rustOutput 'music-tag-cli.exe'
    foreach ($file in @($coreDll, $cli)) {
        if (-not (Test-Path -LiteralPath $file)) { throw "Rust build did not produce $file" }
    }

    New-Item -ItemType Directory -Force -Path $destination | Out-Null
    if (-not $SkipUI) {
        $publish = @('publish', 'apps/MusicTag.WinUI/MusicTag.WinUI.csproj', '-c', $Configuration,
            '-r', 'win-x64', '--self-contained', 'true', '-p:Platform=x64',
            '-p:WindowsAppSDKSelfContained=true', '-p:PublishSingleFile=false', '-p:DebugType=None', '-p:DebugSymbols=false', '-o', $destination)
        if ($Offline) { $publish += '--no-restore' }
        else { $publish += '-p:RestoreLockedMode=true' }
        Invoke-Checked 'dotnet' $publish
        if (-not (Test-Path -LiteralPath (Join-Path $destination 'MusicTag.WinUI.exe'))) {
            throw 'WinUI publish did not produce MusicTag.WinUI.exe.'
        }
        foreach ($resource in @('App.xbf', 'MainWindow.xbf', 'MatchReviewWindow.xbf', 'MusicTag.WinUI.pri')) {
            $resourcePath = Join-Path $destination $resource
            if (-not (Test-Path -LiteralPath $resourcePath -PathType Leaf) -or (Get-Item -LiteralPath $resourcePath).Length -eq 0) {
                throw "WinUI publish is incomplete: missing $resource. The executable cannot start without its compiled XAML resources."
            }
        }
        foreach ($asset in @('Assets/Riffden.png', 'Assets/Riffden.ico')) {
            $assetPath = Join-Path $destination $asset
            if (-not (Test-Path -LiteralPath $assetPath -PathType Leaf) -or (Get-Item -LiteralPath $assetPath).Length -eq 0) {
                throw "WinUI publish is incomplete: missing brand asset $asset."
            }
        }
    }
    Copy-Item -LiteralPath $coreDll, $cli, $nativeDll -Destination $destination -Force
    $skillDestination = Join-Path $destination 'skills/riffden'
    $null = New-Item -ItemType Directory -Force -Path (Join-Path $skillDestination 'references')
    foreach ($relative in @('SKILL.md', 'references/usage.md')) {
        $source = Join-Path $repoRoot "skills/riffden/$relative"
        Copy-Item -LiteralPath $source -Destination (Join-Path $skillDestination $relative) -Force
    }

    # The native bridge/TagLib and the MSVC Rust target use the dynamic VC CRT.
    # Ship the VS redistributable CRT DLLs app-locally so a portable folder can run.
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $vsPath = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        $redistRoot = Join-Path $vsPath 'VC/Redist/MSVC'
        $crt = Get-ChildItem -LiteralPath $redistRoot -Directory -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending | ForEach-Object {
                $x64 = Join-Path $_.FullName 'x64'
                if (Test-Path -LiteralPath $x64) { Get-ChildItem -LiteralPath $x64 -Directory -Filter 'Microsoft.VC*.CRT' }
            } | Select-Object -First 1
        if ($crt) { Get-ChildItem -LiteralPath $crt.FullName -Filter '*.dll' -File | Copy-Item -Destination $destination -Force }
        else { Write-Warning 'VC redistributable CRT folder was not found. Install the Microsoft Visual C++ x64 Redistributable on the target PC.' }
    }

    $utfcppLicenses = Join-Path $destination 'licenses/utfcpp'
    $null = New-Item -ItemType Directory -Force -Path $utfcppLicenses
    Copy-Item -LiteralPath (Join-Path $repoRoot '.build/deps/taglib-2.3.2/3rdparty/utfcpp/LICENSE') -Destination $utfcppLicenses
    $taglibLicenses = Join-Path $destination 'licenses/TagLib'
    $zlibLicenses = Join-Path $destination 'licenses/zlib'
    $openccLicenses = Join-Path $destination 'licenses/OpenCC'
    New-Item -ItemType Directory -Force -Path $taglibLicenses, $zlibLicenses, $openccLicenses | Out-Null
    foreach ($name in @('COPYING.LGPL', 'COPYING.MPL', 'AUTHORS')) {
        Copy-Item -LiteralPath (Join-Path $repoRoot ".build/deps/taglib-2.3.2/$name") -Destination $taglibLicenses -Force
    }
    Copy-Item -LiteralPath (Join-Path $repoRoot '.build/deps/zlib-1.3.2/LICENSE') -Destination $zlibLicenses -Force
    Get-ChildItem -LiteralPath (Join-Path $repoRoot 'crates/music-tag-core/licenses/opencc-fmmseg') -File |
        Copy-Item -Destination $openccLicenses -Force
    foreach ($document in 'LICENSE','COPYRIGHT.md','COPYRIGHT.en.md','PRIVACY.md') {
        Copy-Item -LiteralPath (Join-Path $repoRoot $document) -Destination $destination
    }
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'THIRD-PARTY-NOTICES.txt') -Destination $destination
    if (-not $SkipUI) {
        $info = (Get-Item -LiteralPath (Join-Path $destination 'MusicTag.WinUI.exe')).VersionInfo
        if ($info.FileVersion -ne "$version.0" -or ($info.ProductVersion -split '\+')[0] -ne $version) {
            throw "Unexpected WinUI version: $($info.FileVersion) $($info.ProductVersion), expected $version"
        }
    }
    # Include resolved dependency names, versions and upstream license expressions.
    # Exclude local crate paths and any environment-specific registry paths.
    $tree = & cargo tree --workspace --locked --offline --edges normal --prefix none --format '{p} | {l}'
    if ($LASTEXITCODE -ne 0) { throw 'Failed to generate the dependency inventory' }
    $inventory = @('Rust dependencies (including proc macros)')
    $inventory += @($tree | Where-Object { $_ -notmatch '^music-tag-' } |
        ForEach-Object { $_ -replace ' \(\*\)$','' } | Sort-Object -Unique)
    if (-not $SkipUI) {
        $inventory += '', 'Windows desktop packages (NuGet)', '.NET 10 self-contained win-x64', 'Microsoft Visual C++ x64 CRT'
        $nugetLock = (Get-Content -LiteralPath 'apps/MusicTag.WinUI/packages.lock.json' -Raw | ConvertFrom-Json).dependencies
        $inventory += @($nugetLock.PSObject.Properties | ForEach-Object {
            $_.Value.PSObject.Properties | ForEach-Object { "$($_.Name) $($_.Value.resolved)" }
        } | Sort-Object -Unique)
    }
    if ($inventory -match '[A-Za-z]:[\\/]') { throw 'Local path in dependency inventory' }
    [IO.File]::WriteAllLines((Join-Path $destination 'DEPENDENCIES.txt'),[string[]]$inventory,[Text.UTF8Encoding]::new($false))
    & (Join-Path $PSScriptRoot 'package-windows.ps1') -PackageDirectory $destination -Configuration $Configuration
    Write-Host "Portable build ready: $destination"
} finally {
    Pop-Location
}
