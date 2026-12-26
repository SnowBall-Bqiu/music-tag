# Run the production C# request path against only the native libraries from an extracted release.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$PackageDirectory)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$package = (Get-Item -LiteralPath $PackageDirectory).FullName
$project = Join-Path $root 'tests/MusicTag.InteropRegression/MusicTag.InteropRegression.csproj'
$work = Join-Path $root ('.build/interop-' + [guid]::NewGuid().ToString('N'))
$output = Join-Path $work 'host'
$null = New-Item -Path $output -ItemType Directory
$previous = $env:MUSIC_TAG_NATIVE_PATH
try {
    $env:MUSIC_TAG_NATIVE_PATH = $null
    dotnet build $project -c Release --no-restore -o $output -v:q
    if ($LASTEXITCODE) { throw 'Interop test build failed.' }
    foreach ($name in 'music_tag_core.dll','music_tag_native.dll') {
        Copy-Item -LiteralPath (Join-Path $package $name) -Destination $output
    }
    foreach ($runtime in Get-ChildItem -LiteralPath $package -File -Filter '*.dll' |
        Where-Object { $_.Name -match '^(msvcp|vcruntime|concrt)140(_\w+)?\.dll$' }) {
        Copy-Item -LiteralPath $runtime.FullName -Destination $output
    }
    $null = New-Item -Path (Join-Path $output '.riffden-interop-test') -ItemType File
    & (Join-Path $output 'MusicTag.InteropRegression.exe')
    if ($LASTEXITCODE) { throw "Interop test failed in $work" }
} finally {
    $env:MUSIC_TAG_NATIVE_PATH = $previous
}
