# IndexTTS 自更新：查询 GitHub 最新 Release，下载并运行安装器。
$ErrorActionPreference = "Stop"
$repo = "juncaifeng/index-tts"
try {
    $rel = Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest" -Headers @{ "User-Agent" = "IndexTTS-Updater" }
    $asset = $rel.assets | Where-Object { $_.name -match 'setup.*\.exe$' } | Select-Object -First 1
    if (-not $asset) { throw "latest release ($($rel.tag_name)) has no *setup*.exe installer" }
    $out = Join-Path $env:TEMP $asset.name
    Write-Host "Downloading $($rel.tag_name): $($asset.name)"
    Invoke-WebRequest $asset.browser_download_url -OutFile $out
    Start-Process $out
} catch {
    Add-Type -AssemblyName PresentationFramework
    [System.Windows.MessageBox]::Show("检查更新失败: $($_.Exception.Message)", "IndexTTS") | Out-Null
}
