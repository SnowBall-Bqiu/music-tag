[CmdletBinding()]
param([ValidateRange(1, 64)][int]$Jobs = 8, [string]$OutputDirectory)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$output = if ($OutputDirectory) { [IO.Path]::GetFullPath($OutputDirectory) } else { Join-Path $root 'dist' }
Push-Location -LiteralPath $root
try {
    $null = Get-Command docker -ErrorAction Stop
    $downloads = Join-Path $root '.build/downloads'
    $null = New-Item -ItemType Directory -Force -Path $downloads
    # Share the Windows source cache. Docker verifies both checksums before extraction.
    foreach ($url in @('https://zlib.net/zlib-1.3.2.tar.gz', 'https://taglib.org/releases/taglib-2.3.2.tar.gz')) {
        $archive = Join-Path $downloads ([IO.Path]::GetFileName($url))
        if (!(Test-Path -LiteralPath $archive -PathType Leaf)) {
            $partial = "$archive.linux-partial"
            Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $partial -TimeoutSec 180
            Move-Item -LiteralPath $partial -Destination $archive
        }
    }
    $name = 'MusicTag-Linux-x64'
    $stage = Join-Path $root '.build/publish-linux-x64'
    docker build --platform linux/amd64 --progress=plain --build-arg "JOBS=$Jobs" --file scripts/linux.Dockerfile --output "type=local,dest=$stage" .
    if ($LASTEXITCODE -ne 0) { throw "Linux build or tests failed (exit $LASTEXITCODE)" }

    $expected = ((Get-Content -LiteralPath "$stage/$name.tar.gz.sha256" -Raw) -split '\s+')[0]
    if ((Get-FileHash -LiteralPath "$stage/$name.tar.gz" -Algorithm SHA256).Hash -ne $expected) {
        throw 'Linux package checksum mismatch'
    }
    $package = Join-Path $output $name
    $null = New-Item -ItemType Directory -Force -Path $package
    # Publish only the files produced by this build. Never package an existing data directory.
    foreach ($item in @('music-tag-cli','libmusic_tag_native.so','README.md','licenses','skills')) {
        Copy-Item -LiteralPath "$stage/$name/$item" -Destination $package -Recurse -Force
    }
    Copy-Item -LiteralPath "$stage/$name.tar.gz","$stage/$name.tar.gz.sha256" -Destination $output -Force
    Write-Host "Linux x64 CLI ready: $output/$name.tar.gz (SHA256 $expected)"
} finally {
    Pop-Location
}
