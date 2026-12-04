#Requires -Version 5.1
<#
.SYNOPSIS
  构建「后端包」：python-build-standalone + uv + indextts + daemon。仅在 CI (GitHub Actions) 运行，禁止本地 CI。
  产出: <OutDir>/backend/... 和 <OutDir>/backend-windows-x64.zip
#>
param(
    [string]$OutDir = "artifacts",
    [string]$PythonVersion = "3.11.13",
    [string]$RepoRoot = (Resolve-Path "$PSScriptRoot\..\..").Path
)

$ErrorActionPreference = "Stop"
$backend = Join-Path $OutDir "backend"
New-Item -ItemType Directory -Force $backend | Out-Null

# 1) python-build-standalone：uv 本身就从 python-build-standalone 获取解释器
uv python install $PythonVersion
$basePython = (uv python find $PythonVersion).Trim()
Write-Host "base python-build-standalone: $basePython"

# 随包携带 standalone 运行时（可重定位）
$runtimeDir = Join-Path $backend "python-runtime"
$baseRoot = Split-Path (Split-Path $basePython -Parent) -Parent
Copy-Item -Recurse -Force $baseRoot $runtimeDir

# 2) uv 创建 relocatable venv 并安装 indextts + daemon
$venv = Join-Path $backend "python"
uv venv $venv --python $basePython --relocatable
uv pip install --python (Join-Path $venv "Scripts\python.exe") "$RepoRoot"

# 入口信息
@{ python = "python\Scripts\python.exe"; module = "indextts.daemon"; port = 17860 } |
    ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $backend "backend.json")

$zip = Join-Path $OutDir "indextts-backend-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $backend "*") -DestinationPath $zip
Write-Host "backend package: $zip"
