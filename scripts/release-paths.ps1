# Use the same local roots for rustc path remapping and the archive guard.
function Get-RiffdenBuildRoots {
    $source = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
    $profilePath = [Environment]::GetFolderPath('UserProfile')
    $cargoHome = $env:CARGO_HOME
    if (!$cargoHome) { $cargoHome = Join-Path $profilePath '.cargo' }
    elseif (![IO.Path]::IsPathRooted($cargoHome)) { $cargoHome = Join-Path $source $cargoHome }
    [ordered]@{profile=$profilePath; source=$source; cargo=[IO.Path]::GetFullPath($cargoHome)}
}

function Get-RiffdenReleaseRustFlags {
    # Cargo separates encoded arguments with ASCII US, keeping spaces intact.
    $flags = @()
    if ($null -ne $env:CARGO_ENCODED_RUSTFLAGS) {
        if ($env:CARGO_ENCODED_RUSTFLAGS) { $flags += $env:CARGO_ENCODED_RUSTFLAGS }
    } elseif ($env:RUSTFLAGS) {
        $flags += @($env:RUSTFLAGS -split '\s+' | Where-Object { $_ })
    }
    foreach ($root in (Get-RiffdenBuildRoots).GetEnumerator()) {
        $flags += "--remap-path-prefix=$($root.Value.TrimEnd('\','/'))=/riffden/$($root.Key)"
    }
    $flags -join [char]31
}

function Assert-RiffdenReleasePaths([string]$File) {
    # Latin-1 maps each byte one-to-one so unaligned UTF-16 strings also match.
    $bytes = [Text.Encoding]::GetEncoding(28591)
    $binary = $bytes.GetString([IO.File]::ReadAllBytes($File))
    foreach ($root in (Get-RiffdenBuildRoots).Values) {
        if (!$root -or $root.Length -le 3) { continue }
        $path = $root.TrimEnd('\','/') + '\'
        foreach ($variant in $path,$path.Replace('\','/')) {
            foreach ($encoding in [Text.Encoding]::UTF8,[Text.Encoding]::Unicode) {
                $needle = $bytes.GetString($encoding.GetBytes($variant))
                if ($binary.IndexOf($needle,[StringComparison]::OrdinalIgnoreCase) -ge 0) {
                    throw "Local build path in release binary $([IO.Path]::GetFileName($File))"
                }
            }
        }
    }
}
