param([switch]$NoRestore)

$ErrorActionPreference = 'Stop'
$repository = Split-Path -Parent $PSScriptRoot
$project = Join-Path $repository 'tests/MusicTag.ImportRegression/MusicTag.ImportRegression.csproj'
$cachedPackages = Join-Path $repository 'apps/MusicTag.WinUI/.build/nuget'
$previousPackages = $env:NUGET_PACKAGES
$previousCliHome = $env:DOTNET_CLI_HOME

try {
    if (Test-Path -LiteralPath $cachedPackages) { $env:NUGET_PACKAGES = $cachedPackages }
    $env:DOTNET_CLI_HOME = Join-Path $repository '.build/dotnet-import-regression'
    if (-not $NoRestore) {
        # Reuse the application's already approved MVVM package. The harness
        # introduces no test framework and needs no WinUI runtime or native DLL.
        $localSource = Join-Path $cachedPackages 'communitytoolkit.mvvm/8.4.0'
        $restoreArguments = @('restore', $project, '--locked-mode')
        if (Test-Path -LiteralPath $localSource) { $restoreArguments += @('--source', $localSource) }
        & dotnet @restoreArguments
        if ($LASTEXITCODE -ne 0) { throw "Import regression restore failed ($LASTEXITCODE)." }
    }

    & dotnet run --project $project -c Release --no-restore
    if ($LASTEXITCODE -ne 0) { throw "Import call-layer regression failed ($LASTEXITCODE)." }

}
finally {
    $env:NUGET_PACKAGES = $previousPackages
    $env:DOTNET_CLI_HOME = $previousCliHome
}
