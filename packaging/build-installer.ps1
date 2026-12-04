#Requires -Version 5.1
<#
.SYNOPSIS
  组装 app/（前端 + 后端服务）并用 NSIS 生成 Windows 安装器。仅在 CI (GitHub Actions) 运行，禁止本地 CI。
  模型不打包：首次运行由后端自动下载（%LOCALAPPDATA%\IndexTTS\models\IndexTTS-2.5）。
#>
param(
    [string]$OutDir = "artifacts",
    [string]$RepoRoot = (Resolve-Path "$PSScriptRoot\..").Path
)
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$app = Join-Path $OutDir "app"
Remove-Item $app -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $app | Out-Null

# 前端
$frontendDir = Join-Path $OutDir "frontend"
Copy-Item -Force (Join-Path $frontendDir "indextts-frontend.exe") $app
foreach ($f in @("update.ps1", "README.txt", "daemon-page.png")) {
    $src = Join-Path $frontendDir $f
    if (Test-Path $src) { Copy-Item -Force $src $app }
}

# 后端服务（python-build-standalone 运行时 + relocatable venv + indextts）
$backendDir = Join-Path $OutDir "backend"
Copy-Item -Recurse -Force $backendDir (Join-Path $app "backend")

$setup = Join-Path $OutDir "indextts-setup-windows-x64.exe"
if (Test-Path $setup) { Remove-Item $setup -Force }

$makensis = (Get-Command makensis -ErrorAction SilentlyContinue).Source
if (-not $makensis) {
    $candidates = @(
        (Join-Path ${env:ProgramFiles(x86)} "NSIS\makensis.exe"),
        (Join-Path $env:ProgramFiles "NSIS\makensis.exe"),
        "C:\ProgramData\chocolatey\bin\makensis.exe",
        (Join-Path $env:ChocolateyInstall "bin\makensis.exe")
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path $c)) { $makensis = $c; break }
    }
}
if (-not $makensis) { throw ("makensis not found. Checked: " + ($candidates -join ", ")) }
Write-Host "makensis: $makensis"

& $makensis "/DAPPDIR=$app" "/DOUTFILE=$setup" (Join-Path $RepoRoot "packaging\indextts.nsi")
if ($LASTEXITCODE -ne 0) { throw "makensis failed" }
Write-Host "installer: $setup"
