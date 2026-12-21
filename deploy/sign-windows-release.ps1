#Requires -Version 7.0
param(
    [Parameter(Mandatory)] [string]$NotesFile
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$config = Get-Content -Raw -LiteralPath "$root/crates/desktop/tauri.conf.json" | ConvertFrom-Json
$version = $config.version
$baseUrl = "https://github.com/scflow/lumen/releases/download/v$version"
$notes = (Get-Content -Raw -LiteralPath $NotesFile -Encoding utf8).Trim()
$bundle = "$root/target/v$version/release/bundle"
$installers = [ordered]@{
    nsis = Get-Item -LiteralPath "$bundle/nsis/Lumen_${version}_x64-setup.exe"
    msi = Get-Item -LiteralPath "$bundle/msi/Lumen_${version}_x64_zh-CN.msi"
}
$platforms = [ordered]@{}
$checksums = @()
$localKey = -not ($env:TAURI_SIGNING_PRIVATE_KEY -or $env:TAURI_SIGNING_PRIVATE_KEY_PATH)
try {
    if ($localKey) {
        $encrypted = Get-Content -Raw -LiteralPath "$HOME/.tauri/lumen-updater.key.dpapi"
        $env:TAURI_SIGNING_PRIVATE_KEY = ConvertFrom-SecureString (ConvertTo-SecureString $encrypted) -AsPlainText
        $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ''
    }
    foreach ($type in $installers.Keys) {
        $file = $installers[$type]
        & "$root/web/node_modules/.bin/tauri.cmd" signer sign --app-version $version $file.FullName | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Failed to sign $($file.Name)" }
        $signature = (Get-Content -LiteralPath "$($file.FullName).sig" -Raw).Trim()
        $platforms["windows-x86_64-$type"] = @{
            signature = $signature
            url = "$baseUrl/$($file.Name)"
        }
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $checksums += "$hash  $($file.Name)"
    }
} finally {
    if ($localKey) {
        $env:TAURI_SIGNING_PRIVATE_KEY = $null
        $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $null
    }
}
$platforms['windows-x86_64'] = $platforms['windows-x86_64-nsis']
$manifest = [ordered]@{
    version = $version
    notes = $notes
    pub_date = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = $platforms
}
$manifest | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$bundle/latest.json" -Encoding utf8NoBOM
$checksums | Set-Content -LiteralPath "$bundle/SHA256SUMS.txt" -Encoding ascii
Write-Output "Prepared v$version in $bundle"
