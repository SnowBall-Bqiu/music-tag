[CmdletBinding()]
param(
    [ValidateSet('Release', 'Debug')][string]$Configuration = 'Release',
    [ValidateRange(1, 64)][int]$Jobs = 8,
    [switch]$Offline
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$repoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if ($env:OS -ne 'Windows_NT') { throw 'The native TagLib bridge requires Windows and the Visual C++ x64 tools.' }

function Invoke-Checked {
    param([string]$File, [string[]]$Arguments)
    & $File @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$File failed with exit code $LASTEXITCODE" }
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
if (-not (Test-Path -LiteralPath $vswhere)) { throw 'Install Visual Studio with Desktop development with C++, the Windows SDK and CMake tools.' }
$installation = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -format json | ConvertFrom-Json
if (-not $installation) { throw 'Visual C++ x64 build tools were not found.' }
$visualStudio = $installation | Select-Object -First 1
$major = ([version]$visualStudio.installationVersion).Major
$generator = switch ($major) {
    18 { 'Visual Studio 18 2026' }
    17 { 'Visual Studio 17 2022' }
    16 { 'Visual Studio 16 2019' }
    default { throw "Unsupported Visual Studio major version $major. Update the CMake generator mapping in this script." }
}
$cmakeCommand = Get-Command cmake.exe -ErrorAction SilentlyContinue
$cmake = if ($cmakeCommand) { $cmakeCommand.Source } else {
    Join-Path $visualStudio.installationPath 'Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin/cmake.exe'
}
if (-not (Test-Path -LiteralPath $cmake)) { throw 'CMake was not found in PATH or in the Visual Studio installation.' }
$tar = (Get-Command tar.exe -ErrorAction Stop).Source
$downloads = Join-Path $repoRoot '.build/downloads'
$deps = Join-Path $repoRoot '.build/deps'
New-Item -ItemType Directory -Force -Path $downloads, $deps | Out-Null

function Restore-Source {
    param([string]$Name, [string]$Url, [string]$Sha256)
    $archive = Join-Path $downloads "$Name.tar.gz"
    if (-not (Test-Path -LiteralPath $archive)) {
        if ($Offline) { throw "Missing $archive. Run once without -Offline to restore pinned dependencies." }
        Write-Host "Downloading $Name from $Url"
        # Never rename a partial response into the verified cache entry.
        $partial = "$archive.partial"
        Invoke-WebRequest -Uri $Url -OutFile $partial -TimeoutSec 180
        if ((Get-FileHash -LiteralPath $partial -Algorithm SHA256).Hash -ne $Sha256) {
            throw "SHA256 mismatch for $Name; the response was left at $partial for inspection."
        }
        Move-Item -LiteralPath $partial -Destination $archive -Force
    }
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $Sha256) {
        throw "SHA256 mismatch for cached $archive. Restore the official release archive before building."
    }
    $source = Join-Path $deps $Name
    if (-not (Test-Path -LiteralPath (Join-Path $source 'CMakeLists.txt'))) {
        Invoke-Checked $tar @('-xzf', $archive, '-C', $deps)
    }
    return $source
}

$zlibSource = Restore-Source 'zlib-1.3.2' 'https://zlib.net/zlib-1.3.2.tar.gz' 'BB329A0A2CD0274D05519D61C667C062E06990D72E125EE2DFA8DE64F0119D16'
$taglibSource = Restore-Source 'taglib-2.3.2' 'https://taglib.org/releases/taglib-2.3.2.tar.gz' '3CA2D8AFAA7F1CF7F6ED10E511EBC368BFACD6DCAA3DBFA690B89E502E8963DC'
$zlibBuild = Join-Path $deps 'zlib-build'
$zlibInstall = Join-Path $deps 'zlib'
$taglibBuild = Join-Path $deps 'taglib-build'
$taglibInstall = Join-Path $deps 'taglib'
$nativeBuild = Join-Path $repoRoot '.build/native'

Invoke-Checked $cmake @('-S', $zlibSource, '-B', $zlibBuild, '-G', $generator, '-A', 'x64',
    '-DZLIB_BUILD_SHARED=OFF', '-DZLIB_BUILD_STATIC=ON', '-DZLIB_BUILD_TESTING=OFF', "-DCMAKE_INSTALL_PREFIX=$zlibInstall")
Invoke-Checked $cmake @('--build', $zlibBuild, '--config', $Configuration, '--parallel', "$Jobs")
Invoke-Checked $cmake @('--install', $zlibBuild, '--config', $Configuration)

Invoke-Checked $cmake @('-S', $taglibSource, '-B', $taglibBuild, '-G', $generator, '-A', 'x64',
    '-DBUILD_SHARED_LIBS=OFF', '-DBUILD_TESTING=OFF', '-DBUILD_EXAMPLES=OFF', '-DBUILD_BINDINGS=OFF',
    '-DWITH_ZLIB=ON', '-DZLIB_USE_STATIC_LIBS=ON', "-DZLIB_ROOT=$zlibInstall", "-DCMAKE_INSTALL_PREFIX=$taglibInstall")
# Upstream TagLib sources contain UTF-8 comments. Keep the flags from the user
# and the VS generator, and restore the compiler environment after this build.
$oldCl = $env:CL
try {
    $env:CL = "$oldCl /source-charset:utf-8"
    Invoke-Checked $cmake @('--build', $taglibBuild, '--config', $Configuration, '--parallel', "$Jobs")
} finally {
    $env:CL = $oldCl
}
Invoke-Checked $cmake @('--install', $taglibBuild, '--config', $Configuration)

Invoke-Checked $cmake @('-S', (Join-Path $repoRoot 'native/taglib-bridge'), '-B', $nativeBuild,
    '-G', $generator, '-A', 'x64', "-DTAGLIB_ROOT=$taglibInstall", "-DZLIB_ROOT=$zlibInstall",
    "-DCMAKE_INSTALL_PREFIX=$(Join-Path $repoRoot '.build/bin')")
Invoke-Checked $cmake @('--build', $nativeBuild, '--config', $Configuration, '--parallel', "$Jobs")
Invoke-Checked $cmake @('--install', $nativeBuild, '--config', $Configuration)
$nativeDll = Join-Path $nativeBuild "$Configuration/music_tag_native.dll"
if (-not (Test-Path -LiteralPath $nativeDll)) { throw "Native build did not produce $nativeDll" }
Write-Host "Native bridge ready: $nativeDll"
