param(
    [Parameter(Mandatory)]
    [string]$InnoCompiler,
    [Parameter(Mandatory)]
    [string]$CableZip,
    [ValidateSet('x86_64-pc-windows-gnu', 'x86_64-pc-windows-msvc')]
    [string]$RustTarget = 'x86_64-pc-windows-gnu'
)

$ErrorActionPreference = 'Stop'
$compilerPath = (Resolve-Path -LiteralPath $InnoCompiler).Path
$cablePath = (Resolve-Path -LiteralPath $CableZip).Path
$repoRoot = Split-Path -Parent $PSScriptRoot

Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($cablePath)
try {
    if ($null -eq $archive.GetEntry('VBCABLE_Setup_x64.exe')) {
        throw 'Use the unmodified base VB-CABLE Pack 46 ZIP from VB-Audio.'
    }
}
finally {
    $archive.Dispose()
}

Push-Location -LiteralPath $repoRoot
try {
    $metadataJson = cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed with exit code $LASTEXITCODE" }
    $appVersion = ($metadataJson | ConvertFrom-Json).packages |
        Where-Object { $_.name -eq 'noise-ditch' } | Select-Object -ExpandProperty version

    $targetDir = Join-Path $repoRoot 'target'
    cargo build --locked --release --package noise-ditch --bin noise-ditch --target $RustTarget --target-dir $targetDir
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }

    $appExe = Join-Path $targetDir "$RustTarget\release\noise-ditch.exe"
    & $compilerPath "/DAppVersion=$appVersion" "/DAppExe=$appExe" "/DCableZip=$cablePath" 'installer\NoiseDitch.iss'
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }
}
finally {
    Pop-Location
}
