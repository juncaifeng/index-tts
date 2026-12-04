#Requires -Version 5.1
<#
.SYNOPSIS
  构建「前端包」：Rune(Rust) 桌面应用 + daemon 页面 + 系统托盘。仅在 CI (GitHub Actions) 运行，禁止本地 CI。
  产出: <OutDir>/frontend/... 和 <OutDir>/indextts-frontend-windows-x64.zip
  另: <OutDir>/frontend/daemon-page.png / tree.txt（debug 构建自带 headless CLI --snap / --tree，无需显示器）
  (Windows 需 MSVC; x86_64-pc-windows-msvc。Rune 未内置 installer，先出 zip。)
#>
param(
    [string]$OutDir = "artifacts",
    [string]$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
)
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$appDir = Join-Path $RepoRoot "apps\frontend"
$frontend = Join-Path $OutDir "frontend"
New-Item -ItemType Directory -Force $frontend | Out-Null

Push-Location $appDir
try {
    # debug 构建自动包含 Rune headless CLI（--snap / --tree / ...）。release 构建不含（除非开 tooling feature）。
    $snap = Join-Path $frontend "daemon-page.png"
    Write-Host ">> headless snapshot: $snap"
    cargo run -- --snap $snap 2>&1 | Tee-Object -FilePath (Join-Path $frontend "snap.log")
    if ($LASTEXITCODE -ne 0) { Write-Warning "headless --snap failed (exit $LASTEXITCODE); see snap.log" }

    $tree = Join-Path $frontend "tree.txt"
    cargo run -- --tree 2>&1 | Tee-Object -FilePath $tree
    if ($LASTEXITCODE -ne 0) { Write-Warning "headless --tree failed (exit $LASTEXITCODE)" }

    # release 构建用于分发（不出 headless）
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }
} finally {
    Pop-Location
}

$exe = Join-Path $appDir "target\release\indextts-frontend.exe"
Copy-Item -Force $exe (Join-Path $frontend "indextts-frontend.exe")

# 运行时约定：backend/ 与 model/ 放在本 exe 同级（见 main.rs 默认值 + INDEXTTS_* 环境变量）。
$readme = @"
IndexTTS frontend package
=========================
1) 解压后端包到同一目录，得到 backend\python\Scripts\python.exe（或设置 INDEXTTS_BACKEND_PYTHON）。
2) 解压模型包到同一目录的 model\（或设置 INDEXTTS_MODEL_DIR）。
3) 运行 indextts-frontend.exe；daemon 默认监听 http://127.0.0.1:17860。
   - 或先手动开 daemon: backend\python\Scripts\python.exe -m indextts.daemon --model-dir model
"@
Set-Content -Encoding UTF8 (Join-Path $frontend "README.txt") $readme

$zip = Join-Path $OutDir "indextts-frontend-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
tar -a -c -f $zip -C $frontend .
Write-Host "frontend package: $zip"
