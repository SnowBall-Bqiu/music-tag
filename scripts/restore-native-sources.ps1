# Shared by clean Windows and Linux builds. A failed download must never
# replace a verified cache entry or become input to tar or Docker.
function Get-RiffdenNativeArchive {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)][ValidateSet('zlib-1.3.2','taglib-2.3.2')][string]$Name,
        [Parameter(Mandatory)][string]$Directory,
        [switch]$Offline
    )
    if ($Name -eq 'zlib-1.3.2') {
        $urls = @('https://github.com/madler/zlib/releases/download/v1.3.2/zlib-1.3.2.tar.gz',
                  'https://zlib.net/fossils/zlib-1.3.2.tar.gz')
        $sha256 = 'BB329A0A2CD0274D05519D61C667C062E06990D72E125EE2DFA8DE64F0119D16'
    } else {
        $urls = @('https://taglib.org/releases/taglib-2.3.2.tar.gz')
        $sha256 = '3CA2D8AFAA7F1CF7F6ED10E511EBC368BFACD6DCAA3DBFA690B89E502E8963DC'
    }
    $archive = Join-Path $Directory "$Name.tar.gz"
    if (!(Test-Path -LiteralPath $archive -PathType Leaf)) {
        if ($Offline) { throw "Missing $archive. Run once without -Offline to restore pinned dependencies." }
        foreach ($url in $urls) {
            $partial = "$archive.$([guid]::NewGuid().ToString('N')).partial"
            try {
                Write-Host "Downloading $Name from $url"
                try {
                    Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $partial -TimeoutSec 120 -ErrorAction Stop
                } catch {
                    if ($url -eq $urls[-1]) { throw }
                    Write-Warning "Download of $Name failed. Trying the next official source."
                    continue
                }
                if ((Get-FileHash -LiteralPath $partial -Algorithm SHA256).Hash -ne $sha256) {
                    throw "SHA256 mismatch for $Name. Refusing the download."
                }
                if (!(Test-Path -LiteralPath $archive)) {
                    Move-Item -LiteralPath $partial -Destination $archive -ErrorAction Stop
                }
                break
            } finally {
                if (Test-Path -LiteralPath $partial -PathType Leaf) { Remove-Item -LiteralPath $partial -Force }
            }
        }
    }
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $sha256) {
        throw "SHA256 mismatch for cached $archive. Restore the official release archive before building."
    }
    return $archive
}
