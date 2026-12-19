# ==============================================================================
# Prepara uma máquina Windows para compilar o DB Modeling.
#
# Verifica e, quando falta, instala (via winget):
#   1. Visual Studio Build Tools com o workload "C++" (linker MSVC `link.exe`
#      + Windows SDK), exigido pelo alvo `x86_64-pc-windows-msvc` do Rust;
#   2. rustup (o toolchain fixado em rust-toolchain.toml é baixado sozinho);
#   3. Node.js LTS (packages/canvas-web e vscode-extension);
#   4. alvo `wasm32-unknown-unknown` e `wasm-bindgen-cli` na versão do Cargo.lock.
#
# Uso:
#   powershell -ExecutionPolicy Bypass -File scripts\setup-windows.ps1 [-CheckOnly]
#   -CheckOnly  só verifica; sai com código 1 se faltar algo, sem instalar nada.
#
# É idempotente: com tudo instalado, só confere e sai. Chamado por
# scripts/sync-build.sh quando roda no Windows (Git Bash/MSYS).
# ==============================================================================
[CmdletBinding()]
param([switch]$CheckOnly)

$ErrorActionPreference = 'Stop'

$RootDir = Split-Path -Parent $PSScriptRoot

$VsInstallerDir = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer'
$VsWhere = Join-Path $VsInstallerDir 'vswhere.exe'
$VsSetup = Join-Path $VsInstallerDir 'setup.exe'
$VcToolsComponent = 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'
$VcToolsWorkload = 'Microsoft.VisualStudio.Workload.VCTools'
$WindowsSdkLibDir = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Lib'
$VsInstallerArgs = "--add $VcToolsWorkload --includeRecommended --passive --wait --norestart"

$WingetBuildTools = 'Microsoft.VisualStudio.2022.BuildTools'
$WingetRustup = 'Rustlang.Rustup'
$WingetNode = 'OpenJS.NodeJS.LTS'

$WasmTarget = 'wasm32-unknown-unknown'
$CargoLock = Join-Path $RootDir 'Cargo.lock'

$script:Missing = @()

function Write-Step([string]$Message) { Write-Host "==> $Message" }
function Write-Ok([string]$Message) { Write-Host "    ok: $Message" -ForegroundColor Green }
function Write-Missing([string]$Message) {
    Write-Host "    faltando: $Message" -ForegroundColor Yellow
    $script:Missing += $Message
}

function Test-Command([string]$Name) {
    return [bool](Get-Command $Name -ErrorAction SilentlyContinue)
}

# Instaladores mudam o PATH no registro; recarrega para esta sessão enxergar.
function Update-SessionPath {
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user = [Environment]::GetEnvironmentVariable('Path', 'User')
    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    $env:Path = "$machine;$user;$cargoBin"
}

function Install-WithWinget([string]$Id, [string]$Override) {
    if (-not (Test-Command 'winget')) {
        throw "winget não encontrado. Instale o 'App Installer' pela Microsoft Store e rode de novo."
    }
    $wingetArgs = @('install', '--id', $Id, '--exact', '--silent',
        '--accept-package-agreements', '--accept-source-agreements')
    if ($Override) { $wingetArgs += @('--override', $Override) }
    & winget @wingetArgs
    if ($LASTEXITCODE -ne 0) { throw "winget falhou ao instalar $Id (código $LASTEXITCODE)." }
    Update-SessionPath
}

function Get-VsInstance([string]$RequiredComponent) {
    if (-not (Test-Path $VsWhere)) { return $null }
    $whereArgs = @('-latest', '-products', '*', '-property', 'installationPath')
    if ($RequiredComponent) { $whereArgs = @('-requires', $RequiredComponent) + $whereArgs }
    $path = & $VsWhere @whereArgs
    if ($path) { return $path.Trim() }
    return $null
}

# --- 1. Linker MSVC + Windows SDK ---------------------------------------------
Write-Step 'Build Tools do Visual Studio (link.exe + Windows SDK)'
$hasVcTools = [bool](Get-VsInstance $VcToolsComponent)
$hasSdk = Test-Path $WindowsSdkLibDir
if ($hasVcTools -and $hasSdk) {
    Write-Ok 'ferramentas C++ do MSVC e Windows SDK encontradas'
} elseif ($CheckOnly) {
    Write-Missing "Build Tools do Visual Studio com o workload C++ (rode scripts\setup-windows.ps1)"
} else {
    $existing = Get-VsInstance $null
    if ($existing) {
        Write-Host "    adicionando o workload C++ à instalação em $existing (pode pedir permissão de administrador)..."
        $proc = Start-Process -FilePath $VsSetup -Verb RunAs -Wait -PassThru `
            -ArgumentList "modify --installPath `"$existing`" $VsInstallerArgs"
        if ($proc.ExitCode -ne 0) { throw "O Visual Studio Installer falhou (código $($proc.ExitCode))." }
    } else {
        Write-Host '    instalando Build Tools 2022 (alguns GB; pode pedir permissão de administrador)...'
        Install-WithWinget $WingetBuildTools $VsInstallerArgs
    }
    if (-not (Get-VsInstance $VcToolsComponent)) {
        throw 'A instalação terminou, mas as ferramentas C++ do MSVC continuam ausentes.'
    }
    Write-Ok 'Build Tools instaladas'
}

# --- 2. Rust ------------------------------------------------------------------
Write-Step 'Rust (rustup)'
if (Test-Command 'rustup') {
    Write-Ok (& rustup --version 2>$null | Select-Object -First 1)
} elseif ($CheckOnly) {
    Write-Missing 'rustup'
} else {
    Install-WithWinget $WingetRustup $null
    Write-Ok 'rustup instalado'
}

# --- 3. Node.js ---------------------------------------------------------------
Write-Step 'Node.js e npm'
if ((Test-Command 'node') -and (Test-Command 'npm')) {
    Write-Ok "node $(& node --version)"
} elseif ($CheckOnly) {
    Write-Missing 'Node.js LTS'
} else {
    Install-WithWinget $WingetNode $null
    Write-Ok 'Node.js instalado'
}

# --- 4. Wasm ------------------------------------------------------------------
# Rodado na raiz para valer o toolchain de rust-toolchain.toml.
Push-Location $RootDir
try {
    Write-Step "Alvo $WasmTarget"
    if (-not (Test-Command 'rustup')) {
        Write-Missing "alvo $WasmTarget (requer rustup)"
    } elseif ((& rustup target list --installed) -contains $WasmTarget) {
        Write-Ok 'instalado'
    } elseif ($CheckOnly) {
        Write-Missing "alvo $WasmTarget"
    } else {
        & rustup target add $WasmTarget
        if ($LASTEXITCODE -ne 0) { throw "rustup falhou ao adicionar $WasmTarget." }
        Write-Ok 'instalado'
    }

    $lockText = Get-Content $CargoLock -Raw
    $bindgenMatch = [regex]::Match($lockText, '(?m)^name = "wasm-bindgen"\r?\nversion = "([^"]+)"')
    if (-not $bindgenMatch.Success) { throw "Versão do wasm-bindgen não encontrada em $CargoLock." }
    $bindgenVersion = $bindgenMatch.Groups[1].Value

    Write-Step "wasm-bindgen-cli $bindgenVersion"
    $current = $null
    if (Test-Command 'wasm-bindgen') { $current = ((& wasm-bindgen --version) -split ' ')[1] }
    if ($current -eq $bindgenVersion) {
        Write-Ok 'versão igual à do Cargo.lock'
    } elseif ($CheckOnly) {
        Write-Missing "wasm-bindgen-cli $bindgenVersion (atual: $(if ($current) { $current } else { 'nenhum' }))"
    } elseif (-not (Test-Command 'cargo')) {
        Write-Missing "wasm-bindgen-cli $bindgenVersion (requer cargo)"
    } else {
        & cargo install wasm-bindgen-cli --version $bindgenVersion --locked --force
        if ($LASTEXITCODE -ne 0) { throw 'cargo install wasm-bindgen-cli falhou.' }
        Write-Ok 'instalado'
    }
} finally {
    Pop-Location
}

if ($script:Missing.Count -gt 0) {
    Write-Host ''
    Write-Host 'Pré-requisitos ausentes:' -ForegroundColor Red
    $script:Missing | ForEach-Object { Write-Host "  - $_" -ForegroundColor Red }
    exit 1
}

Write-Host ''
Write-Host 'Ambiente Windows pronto. Se algo foi instalado agora, abra um terminal novo antes de compilar.' -ForegroundColor Green
