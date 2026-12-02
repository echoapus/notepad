#Requires -Version 5.1
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Get-ApplicationPath {
    param([string] $Name)
    $application = Get-Command $Name -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($null -eq $application) {
        throw "Cannot find $Name on PATH. Open a Visual Studio Developer PowerShell with rustup and cargo available."
    }
    $application.Source
}

function Invoke-Checked {
    param([string] $Program, [string[]] $Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Command failed (exit ${LASTEXITCODE}): $Program $($Arguments -join ' ')"
    }
}

$coreDir = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..\core')).Path
$appDir = (Resolve-Path (Join-Path $PSScriptRoot '..\Notepad')).Path
$targetDir = Join-Path $coreDir 'target'
$generatedDir = Join-Path $appDir 'Generated'
$bindgenTag = 'v0.12.0+v0.32.0'
$bindgenRoot = Join-Path $targetDir "uniffi-bindgen-cs-$bindgenTag"
$bindgen = Join-Path $bindgenRoot 'bin\uniffi-bindgen-cs.exe'
$targets = [ordered]@{
    'x64' = 'x86_64-pc-windows-msvc'
    'arm64' = 'aarch64-pc-windows-msvc'
}

$rustup = Get-ApplicationPath 'rustup.exe'
$cargo = Get-ApplicationPath 'cargo.exe'

Push-Location $coreDir
try {
    $dlls = @{}
    foreach ($architecture in $targets.Keys) {
        $target = $targets[$architecture]
        Write-Host "Building Notepad Core for $architecture ($target)..."
        Invoke-Checked $rustup @('target', 'add', $target)
        Invoke-Checked $cargo @('build', '-p', 'notepad-ffi', '--release', '--target', $target, '--target-dir', $targetDir)
        $dll = Join-Path $targetDir "$target\release\notepad_ffi.dll"
        if (-not (Test-Path -LiteralPath $dll -PathType Leaf)) {
            throw "Cargo did not produce the expected DLL: $dll"
        }
        $dlls[$architecture] = $dll
    }

    if (-not (Test-Path -LiteralPath $bindgen -PathType Leaf)) {
        Write-Host "Installing uniffi-bindgen-cs $bindgenTag..."
        Invoke-Checked $cargo @(
            'install', 'uniffi-bindgen-cs', '--locked', '--git',
            'https://github.com/NordSecurity/uniffi-bindgen-cs',
            '--tag', $bindgenTag, '--root', $bindgenRoot
        )
    }

    # Stage generation so a failure leaves the last successful bindings in place.
    $staging = Join-Path $targetDir ("notepad-csharp-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $staging | Out-Null
    try {
        Invoke-Checked $bindgen @(
            '--library', $dlls['x64'], '--config', (Join-Path $coreDir 'ffi\uniffi.toml'),
            '--out-dir', $staging
        )
        $bindings = Join-Path $staging 'notepad_ffi.cs'
        if (-not (Test-Path -LiteralPath $bindings -PathType Leaf)) {
            throw "The generator did not produce the expected C# file: $bindings"
        }

        foreach ($architecture in $targets.Keys) {
            $nativeDir = Join-Path $appDir "Native\$architecture"
            New-Item -ItemType Directory -Force -Path $nativeDir | Out-Null
            Copy-Item -LiteralPath $dlls[$architecture] -Destination $nativeDir -Force
        }
        New-Item -ItemType Directory -Force -Path $generatedDir | Out-Null
        Copy-Item -LiteralPath $bindings -Destination $generatedDir -Force
        Write-Host "Bindings and both native DLLs are ready in $appDir."
    }
    finally {
        Remove-Item -LiteralPath $staging -Recurse -Force
    }
}
finally {
    Pop-Location
}
