#Requires -Version 5.1
<#
.SYNOPSIS
  构建「模型包」：下载 IndexTTS-2.5 + 附属权重。仅在 CI 运行，禁止本地 CI。
  产出: <OutDir>/model/... 和 <OutDir>/indextts-model-2.5.zip
#>
param(
    [string]$OutDir = "artifacts",
    [string]$Repo = "IndexTeam/IndexTTS-2.5",
    [string]$LocalDir = "model"
)
$ErrorActionPreference = "Stop"
$model = Join-Path $OutDir $LocalDir
New-Item -ItemType Directory -Force $model | Out-Null

uv tool install huggingface-hub 2>$null
hf download $Repo --local-dir $model

$zip = Join-Path $OutDir "indextts-model-2.5.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $model "*") -DestinationPath $zip
Write-Host "model package: $zip"
