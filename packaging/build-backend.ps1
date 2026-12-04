#Requires -Version 5.1
<#
.SYNOPSIS
  构建「后端包」：python-build-standalone + uv + indextts + daemon。仅在 CI (GitHub Actions) 运行，禁止本地 CI。
  产出: <OutDir>/backend/... 和 <OutDir>/indextts-backend-windows-x64.zip
#>
param(
    [string]$OutDir = "artifacts",
    [string]$PythonVersion = "3.11.13",
    [string]$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
)

$ErrorActionPreference = "Stop"
$backend = Join-Path $OutDir "backend"
New-Item -ItemType Directory -Force $backend | Out-Null

# 1) python-build-standalone：uv 本身就从 python-build-standalone 获取解释器
uv python install $PythonVersion
$basePython = (uv python find $PythonVersion).Trim()
Write-Host "base python-build-standalone: $basePython"

# 随包携带 standalone 运行时（可重定位）。先落到包内，再以它为 base 建 venv。
$runtimeDir = Join-Path $backend "python-runtime"
$baseRoot = Split-Path (Split-Path $basePython -Parent) -Parent
if (Test-Path $runtimeDir) { Remove-Item $runtimeDir -Recurse -Force }
Copy-Item -Recurse -Force $baseRoot $runtimeDir
$runtimePython = Join-Path $runtimeDir "python.exe"
if (-not (Test-Path $runtimePython)) { $runtimePython = Join-Path $runtimeDir "bin\python3" }

# 2) uv 创建 relocatable venv 并安装 indextts + daemon
$venv = Join-Path $backend "python"
uv venv $venv --python $runtimePython --relocatable
$venvPython = Join-Path $venv "Scripts\python.exe"
if (-not (Test-Path $venvPython)) { $venvPython = Join-Path $venv "bin\python" }
uv pip install --python $venvPython "$RepoRoot"

# 入口信息
@{ python = "python\Scripts\python.exe"; module = "indextts.daemon"; port = 17860; runtime = "python-runtime" } |
    ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $backend "backend.json")

# 3) 用系统 bsdtar（Windows 10+/GitHub runner 自带 tar.exe），避免 Compress-Archive 2GB 流限制。
$zip = Join-Path $OutDir "indextts-backend-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
tar -a -c -f $zip -C $backend .
Write-Host "backend package: $zip"
