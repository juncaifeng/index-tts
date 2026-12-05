#Requires -Version 5.1
$ErrorActionPreference = "Stop"
# Line-buffered so the desktop log viewer sees model/inference output live.
$env:PYTHONUNBUFFERED = "1"
$root = $PSScriptRoot
& (Join-Path $root "bootstrap.ps1")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
# Run the packaged source, not the stale copy installed into site-packages,
# so installer/update changes to backend\src take effect immediately.
$src = Join-Path $root "src"
if (Test-Path $src) { $env:PYTHONPATH = $src }

$python = Join-Path $root ".venv\Scripts\python.exe"
if (-not (Test-Path $python)) { $python = Join-Path $root ".venv\bin\python" }
& $python -m indextts.daemon @args
exit $LASTEXITCODE
