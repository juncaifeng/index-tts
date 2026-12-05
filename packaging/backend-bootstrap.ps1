#Requires -Version 5.1
# First-run bootstrap: use bundled uv to install CUDA torch + backend deps.
$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
$ready = Join-Path $root ".ready"
if (Test-Path $ready) { exit 0 }

# Keep the multi-GB uv cache on the install drive, not on a small C:.
$cache = Join-Path (Split-Path $root -Parent) "uv-cache"
New-Item -ItemType Directory -Force $cache | Out-Null
$env:UV_CACHE_DIR = $cache

$uv = Join-Path $root "uv.exe"
$python = Join-Path $root "python-runtime\python.exe"
if (-not (Test-Path $python)) { $python = Join-Path $root "python-runtime\bin\python3" }
$venv = Join-Path $root ".venv"

$venvPython = Join-Path $venv "Scripts\python.exe"
if (-not (Test-Path $venvPython)) { $venvPython = Join-Path $venv "bin\python" }
if (-not (Test-Path $venvPython)) {
    Write-Host "[bootstrap] creating venv"
    & $uv venv $venv --python $python --relocatable --clear
    if ($LASTEXITCODE -ne 0) { throw "uv venv failed" }
    $venvPython = Join-Path $venv "Scripts\python.exe"
    if (-not (Test-Path $venvPython)) { $venvPython = Join-Path $venv "bin\python" }
}

Write-Host "[bootstrap] cache=$cache"
Write-Host "[bootstrap] installing torch (CUDA) + indextts (first run, may take a while)"
& $uv pip install --python $venvPython (Join-Path $root "src")
if ($LASTEXITCODE -ne 0) { throw "uv pip install failed" }

New-Item -ItemType File -Force $ready | Out-Null
Write-Host "[bootstrap] ready"
