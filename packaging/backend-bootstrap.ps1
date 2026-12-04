#Requires -Version 5.1
# 首次启动引导：用随包 uv 安装 torch(CUDA) + 后端依赖。只需联网一次。
$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
$ready = Join-Path $root ".ready"
if (Test-Path $ready) { exit 0 }

$uv = Join-Path $root "uv.exe"
$python = Join-Path $root "python-runtime\python.exe"
if (-not (Test-Path $python)) { $python = Join-Path $root "python-runtime\bin\python3" }
$venv = Join-Path $root ".venv"
$venvPython = Join-Path $venv "Scripts\python.exe"
if (-not (Test-Path $venvPython)) { $venvPython = Join-Path $venv "bin\python" }

Write-Host "[bootstrap] creating venv"
& $uv venv $venv --python $python --relocatable
if ($LASTEXITCODE -ne 0) { throw "uv venv failed" }

Write-Host "[bootstrap] installing torch (CUDA) + indextts (first run, may take a while)"
& $uv pip install --python $venvPython (Join-Path $root "src")
if ($LASTEXITCODE -ne 0) { throw "uv pip install failed" }

New-Item -ItemType File -Force $ready | Out-Null
Write-Host "[bootstrap] ready"
