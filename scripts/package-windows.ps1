# Package only release files. Do not run this script against a used installation.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$PackageDirectory,
      [ValidateSet('Release','Debug')][string]$Configuration = 'Release')
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$folder = Get-Item -Force -LiteralPath $PackageDirectory
if (!$folder.PSIsContainer -or ($folder.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Invalid release directory' }
$base = $folder.FullName.TrimEnd('\')
$archivePath = "$base.zip"
if ((Test-Path -LiteralPath $archivePath) -or (Test-Path -LiteralPath "$archivePath.sha256")) { throw "Archive already exists: $archivePath" }
$names = @(
    'MusicTag.WinUI.exe','MusicTag.WinUI.deps.json','MusicTag.WinUI.runtimeconfig.json','music-tag-cli.exe',
    'createdump.exe','RestartAgent.exe','WindowsAppRuntime.png','Assets/Riffden.ico','Assets/Riffden.png',
    'Microsoft.UI.Xaml/Assets/map.html','Microsoft.UI.Xaml/Assets/NoiseAsset_256x256_PNG.png','NpuDetect/NPUDetect.dll',
    'skills/riffden/SKILL.md','skills/riffden/references/usage.md','LICENSE','COPYRIGHT.md','COPYRIGHT.en.md','PRIVACY.md','THIRD-PARTY-NOTICES.txt','DEPENDENCIES.txt',
    'licenses/TagLib/COPYING.LGPL','licenses/TagLib/COPYING.MPL','licenses/TagLib/AUTHORS',
    'licenses/utfcpp/LICENSE','licenses/zlib/LICENSE'
)
$files = [Collections.Generic.SortedDictionary[string,string]]::new()
function Add-RiffdenPackageFiles([string]$Directory) {
    foreach ($item in Get-ChildItem -Force -LiteralPath $Directory) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Link in package: $($item.Name)" }
        $name = $item.FullName.Substring($base.Length + 1).Replace('\','/')
        if ($item.PSIsContainer) {
            if ($item.Name -in 'cache','backups','logs','move-recovery','release-data','testfile','credentials','tasks') { throw "User directory in package: $name" }
            Add-RiffdenPackageFiles $item.FullName
            continue
        }
        if ($name -notin $names -and
            $name -notmatch '^[^/]+\.(dll|pri|winmd|xbf)$' -and
            $name -notmatch '^workloads(\.[a-z0-9]+)?\.json$' -and
            $name -notmatch '^[a-z]{2,3}(-[a-z0-9]+)+/[^/]+\.(mui|dll)$' -and
            $name -notmatch '^licenses/OpenCC/(LICENSE[-\w.]+|NOTICE[-\w.]+|THIRD_PARTY_NOTICES\.md)$') {
            throw "Unapproved release file: $name"
        }
        $files.Add($name,$item.FullName)
    }
}
Add-RiffdenPackageFiles $base
if ($Configuration -eq 'Release') {
    . (Join-Path $PSScriptRoot 'release-paths.ps1')
    foreach ($binary in 'music-tag-cli.exe','music_tag_core.dll','music_tag_native.dll','MusicTag.WinUI.exe','MusicTag.WinUI.dll') {
        if ($files.ContainsKey($binary)) { Assert-RiffdenReleasePaths $files[$binary] }
    }
}
foreach ($document in 'LICENSE','COPYRIGHT.md','COPYRIGHT.en.md','PRIVACY.md') {
    if (!$files.ContainsKey($document)) { throw "Missing release file $document" }
    $expected = Get-FileHash -LiteralPath (Join-Path $PSScriptRoot "../$document") -Algorithm SHA256
    if ((Get-FileHash -LiteralPath $files[$document] -Algorithm SHA256).Hash -ne $expected.Hash) {
        throw "Release $document differs from the project file"
    }
}
foreach ($required in 'music-tag-cli.exe','music_tag_native.dll','music_tag_core.dll','licenses/utfcpp/LICENSE',
    'skills/riffden/SKILL.md','skills/riffden/references/usage.md','licenses/TagLib/COPYING.LGPL',
    'licenses/TagLib/COPYING.MPL','licenses/zlib/LICENSE','licenses/OpenCC/THIRD_PARTY_NOTICES.md','THIRD-PARTY-NOTICES.txt','DEPENDENCIES.txt') {
    if (!$files.ContainsKey($required)) { throw "Missing release file $required" }
}
$partial = "$archivePath.$([Guid]::NewGuid().ToString('N')).tmp"
$archive = [IO.Compression.ZipFile]::Open($partial, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($name in $files.Keys) {
        $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $files[$name], $name, [IO.Compression.CompressionLevel]::Optimal)
    }
} finally { $archive.Dispose() }
$readback = [IO.Compression.ZipFile]::OpenRead($partial)
try {
    if ($readback.Entries.Count -ne $files.Count) { throw 'Unexpected ZIP entry count' }
    foreach ($entry in $readback.Entries) {
        if (!$files.ContainsKey($entry.FullName)) { throw "Unexpected ZIP entry $($entry.FullName)" }
        $stream = $entry.Open()
        try { $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash } finally { $stream.Dispose() }
        if ($hash -ne (Get-FileHash -LiteralPath $files[$entry.FullName] -Algorithm SHA256).Hash) {
            throw "ZIP verification failed for $($entry.FullName)"
        }
    }
} finally { $readback.Dispose() }
[IO.File]::Move($partial, $archivePath)
$checksum = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$archivePath.sha256", "$checksum  $([IO.Path]::GetFileName($archivePath))`n", [Text.UTF8Encoding]::new($false))
Write-Host "Verified $($files.Count) release files in $archivePath (SHA256 $checksum)"
