#Requires -Version 5.1
# 启动后端服务：先确保依赖已安装，再运行 indextts.daemon。
$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
& (Join-Path $root "bootstrap.ps1")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$python = Join-Path $root ".venv\Scripts\python.exe"
if (-not (Test-Path $python)) { $python = Join-Path $root ".venv\bin\python" }
& $python -m indextts.daemon @args
exit $LASTEXITCODE
