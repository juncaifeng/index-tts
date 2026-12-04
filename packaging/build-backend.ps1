#Requires -Version 5.1
<#
.SYNOPSIS
  构建「后端服务包」：python-build-standalone + uv + indextts 源码 + 首次启动引导。
  **不打包 torch**（CUDA torch ~3.2GB，会超过 GitHub Release 2GiB/asset）；首次启动由 uv 安装。
  仅在 CI (GitHub Actions) 运行，禁止本地 CI。
  产出: <OutDir>/backend/... 和 <OutDir>/indextts-backend-windows-x64.zip
#>
param(
    [string]$OutDir = "artifacts",
    [string]$PythonVersion = "3.11.13",
    [string]$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$backend = Join-Path $OutDir "backend"
Remove-Item $backend -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $backend | Out-Null

# 1) python-build-standalone（uv 自身就从 python-build-standalone 获取解释器）
uv python install $PythonVersion
$basePython = (uv python find $PythonVersion).Trim()
Write-Host "base python-build-standalone: $basePython"
$baseRoot = Split-Path (Split-Path $basePython -Parent) -Parent
Copy-Item -Recurse -Force $baseRoot (Join-Path $backend "python-runtime")

# 2) 随包 uv（首次启动用它安装 torch/依赖；用户机器无需装 uv）
$uvExe = (Get-Command uv).Source
Copy-Item -Force $uvExe (Join-Path $backend "uv.exe")

# 3) 后端源码（首次启动 uv pip install 这个目录）
$src = Join-Path $backend "src"
New-Item -ItemType Directory -Force $src | Out-Null
Copy-Item -Recurse -Force (Join-Path $RepoRoot "indextts") (Join-Path $src "indextts")
foreach ($f in @("pyproject.toml", "uv.lock", "README.md", "LICENSE", "LICENSE_ZH.txt", "MANIFEST.in")) {
    $s = Join-Path $RepoRoot $f
    if (Test-Path $s) { Copy-Item -Force $s (Join-Path $src $f) }
}

# 4) 首次启动引导 + 运行脚本
Copy-Item -Force (Join-Path $RepoRoot "packaging\backend-bootstrap.ps1") (Join-Path $backend "bootstrap.ps1")
Copy-Item -Force (Join-Path $RepoRoot "packaging\backend-run.ps1") (Join-Path $backend "run.ps1")

@{ runner = "run.ps1"; python = "python-runtime\\python.exe"; module = "indextts.daemon"; auto_download = $true } |
    ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $backend "backend.json")

# 5) 用系统 bsdtar 打包（避免 Compress-Archive 2GB 流限制）
$zip = Join-Path $OutDir "indextts-backend-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
tar -a -c -f $zip -C $backend .
Write-Host "backend package: $zip"
