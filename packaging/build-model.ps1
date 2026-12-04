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
tar -a -c -f $zip -C $model .
Write-Host "model package: $zip"

# GitHub Release 单个 asset 上限 2 GiB；模型包通常 >2GiB，拆分为 <1.5GiB 分片。
# 重组： type indextts-model-2.5.zip.* > indextts-model-2.5.zip  （或 cat part.* > model.zip）
$partPrefix = $zip
$chunk = 1500000000
$in = [System.IO.File]::OpenRead($zip)
$buf = New-Object byte[] $chunk
$i = 0
while (($read = $in.Read($buf, 0, $chunk)) -gt 0) {
    $part = "{0}.{1:D3}" -f $partPrefix, $i
    $out = [System.IO.File]::Create($part)
    $out.Write($buf, 0, $read)
    $out.Close()
    $i++
}
$in.Close()
Remove-Item $zip -Force
# 分片说明
@{ artifact = "indextts-model-2.5"; parts = $i; part_prefix = "indextts-model-2.5.zip"; chunk_bytes = $chunk; reassemble = "cat indextts-model-2.5.zip.* > indextts-model-2.5.zip (Windows: type indextts-model-2.5.zip.000+indextts-model-2.5.zip.001+... > indextts-model-2.5.zip)" } |
    ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $OutDir "indextts-model-2.5-package.json")
Write-Host "model package split into $i parts: $zip.NNN"
