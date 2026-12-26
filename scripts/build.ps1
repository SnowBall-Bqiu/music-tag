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
$destination = if ($PackageDirectory) { [IO.Path]::GetFullPath($PackageDirectory) } else { Join-Path $repoRoot 'dist/MusicTag' }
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
    Invoke-Checked 'cargo' $cargoArguments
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
            '-p:WindowsAppSDKSelfContained=true', '-p:PublishSingleFile=false', '-o', $destination)
        if ($Offline) { $publish += '--no-restore' }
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
    @'
Third-party components

TagLib 2.3.2: https://taglib.org/releases/taglib-2.3.2.tar.gz
Dual licensed under LGPL 2.1 and Mozilla Public License 1.1; both license texts are in licenses/TagLib.
zlib 1.3.2: https://zlib.net/zlib-1.3.2.tar.gz
zlib license text is in licenses/zlib/LICENSE.
The application links these libraries through music_tag_native.dll.
The corresponding bridge source and reproducible build scripts are in native/taglib-bridge and scripts.
OpenCC dictionaries, opencc-fmmseg and related notices are in licenses/OpenCC.
'@ | Set-Content -LiteralPath (Join-Path $destination 'THIRD-PARTY-NOTICES.txt') -Encoding utf8
    Write-Host "Portable build ready: $destination"
} finally {
    Pop-Location
}
