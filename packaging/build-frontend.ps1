#Requires -Version 5.1
<#
.SYNOPSIS
  构建「前端包」：Rune(Rust) 桌面应用 + daemon 页面 + 系统托盘。仅在 CI 运行，禁止本地 CI。
  产出: <OutDir>/frontend/... 和 <OutDir>/indextts-frontend-windows-x64.zip
  (Windows 需 MSVC; x86_64-pc-windows-msvc。Rune 未内置 installer，先出 zip；见 packaging/nsis 可选。)
#>
param(
    [string]$OutDir = "artifacts",
    [string]$RepoRoot = (Resolve-Path "$PSScriptRoot\..\..").Path
)
$ErrorActionPreference = "Stop"
$appDir = Join-Path $RepoRoot "apps\frontend"
$frontend = Join-Path $OutDir "frontend"
New-Item -ItemType Directory -Force $frontend | Out-Null

cargo build --release --manifest-path (Join-Path $appDir "Cargo.toml")

$exe = Join-Path $appDir "target\release\indextts-frontend.exe"
Copy-Item -Force $exe (Join-Path $frontend "indextts-frontend.exe")
# 运行时约定：backend/ 与 model/ 与可执行文件同级（见 main.rs 默认值 + INDEXTTS_* 环境变量）

$zip = Join-Path $OutDir "indextts-frontend-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $frontend "*") -DestinationPath $zip
Write-Host "frontend package: $zip"
