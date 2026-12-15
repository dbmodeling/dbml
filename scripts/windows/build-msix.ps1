param(
    [Parameter(Mandatory = $true)]
    [string]$Version,

    [string]$AppBinary = "target/release/app.exe",
    [string]$OutputDir = "dist"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# Microsoft Store exige versão em 4 partes com o 4º segmento obrigatoriamente igual a 0
# (ex: "0.2.3" ou "0.2.3-rc.1" -> "0.2.3.0").
$cleanVersion = ($Version -replace '^v', '') -replace '[-+].*$', ''
if ($cleanVersion -notmatch '^\d+\.\d+\.\d+$') {
    throw "Versão inválida para MSIX: '$Version' (esperado MAJOR.MINOR.PATCH)."
}
$msixVersion = "$cleanVersion.0"

if (-not (Test-Path -LiteralPath $AppBinary)) {
    throw "Executável não encontrado: $AppBinary"
}

$makeAppx = Get-ChildItem -Path "${env:ProgramFiles(x86)}\Windows Kits\10\bin" `
    -Filter "makeappx.exe" -Recurse -ErrorAction SilentlyContinue |
    Where-Object { $_.DirectoryName -like "*\x64" } |
    Sort-Object FullName -Descending |
    Select-Object -First 1

if (-not $makeAppx) {
    throw "makeappx.exe (Windows 10/11 SDK) não encontrado em '${env:ProgramFiles(x86)}\Windows Kits\10\bin'."
}

$stagingDir = Join-Path $env:TEMP ("db-modeling-msix-" + [Guid]::NewGuid().ToString("N"))
$assetsDst = Join-Path $stagingDir "Assets"
New-Item -ItemType Directory -Path $assetsDst -Force | Out-Null
New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null

try {
    Copy-Item -LiteralPath $AppBinary -Destination (Join-Path $stagingDir "db-modeling.exe") -Force

    $manifestAssets = @(
        "StoreLogo.png",
        "Square44x44Logo.png",
        "Square150x150Logo.png",
        "Wide310x150Logo.png"
    )
    foreach ($asset in $manifestAssets) {
        $src = Join-Path "scripts/windows/msix/Assets" $asset
        if (-not (Test-Path -LiteralPath $src)) {
            throw "Ativo MSIX ausente: $src"
        }
        Copy-Item -LiteralPath $src -Destination (Join-Path $assetsDst $asset) -Force
    }

    $templatePath = "scripts/windows/msix/AppxManifest.xml.template"
    $manifestContent = (Get-Content -LiteralPath $templatePath -Raw -Encoding UTF8).Replace(
        "__MSIX_VERSION__", $msixVersion
    )
    $manifestOut = Join-Path $stagingDir "AppxManifest.xml"
    [System.IO.File]::WriteAllText($manifestOut, $manifestContent, [System.Text.UTF8Encoding]::new($false))

    $versionedMsix = Join-Path $OutputDir "db-modeling-v$cleanVersion-windows-x86_64.msix"
    $canonicalMsix = Join-Path $OutputDir "db-modeling-windows-x86_64.msix"

    Write-Host "Empacotando MSIX ($msixVersion) com $($makeAppx.FullName)..."
    & $makeAppx.FullName pack /v /o /d $stagingDir /p $versionedMsix
    if ($LASTEXITCODE -ne 0) {
        throw "makeappx.exe falhou com código $LASTEXITCODE."
    }

    Copy-Item -LiteralPath $versionedMsix -Destination $canonicalMsix -Force
    Write-Host "✓ MSIX gerado:"
    Write-Host "  - $versionedMsix"
    Write-Host "  - $canonicalMsix"
}
finally {
    if (Test-Path -LiteralPath $stagingDir) {
        Remove-Item -LiteralPath $stagingDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
