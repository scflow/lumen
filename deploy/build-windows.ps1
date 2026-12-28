#Requires -Version 7.0
[CmdletBinding()]
param(
    [switch]$Sign,
    [switch]$NoBundle,
    [switch]$ExistingBundle
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$desktop = Join-Path $root 'crates/desktop'
$version = (Get-Content -Raw -LiteralPath "$desktop/tauri.conf.json" | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "Expected a stable desktop version, got $version" }
if ($Sign -and $NoBundle) { throw 'Signing requires both installers.' }
$web = Get-Content -Raw -LiteralPath "$root/web/package.json" | ConvertFrom-Json
$metadata = cargo metadata --manifest-path "$root/Cargo.toml" --format-version 1 --locked --no-deps | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $web.version -ne $version -or ($metadata.packages.version | Where-Object { $_ -ne $version })) {
    throw 'Match the workspace, desktop and web versions before building.'
}
$notes = "$root/docs/releases/v$version.md"
if ($Sign -and !(Test-Path -LiteralPath $notes -PathType Leaf)) { throw "Missing release notes $notes" }

# Keep the exact tested installers when the desktop executable is already running.
if ($ExistingBundle) {
    if (!$Sign) { throw 'Use -ExistingBundle with -Sign.' }
    $bundle = "$root/target/v$version/release/bundle"
    $checksums = Get-Content -LiteralPath "$bundle/SHA256SUMS.txt"
    foreach ($path in "nsis/Lumen_${version}_x64-setup.exe", "msi/Lumen_${version}_x64_zh-CN.msi") {
        $file = Get-Item -LiteralPath "$bundle/$path"
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
        if ($checksums -notcontains "$hash  $($file.Name)") { throw "Unexpected checksum for $path" }
    }
    & "$PSScriptRoot/sign-windows-release.ps1" -NotesFile $notes
    return
}

# Version the deliverables while sharing Cargo intermediates across builds.
$oldTarget = $env:CARGO_TARGET_DIR
$oldBuild = $env:CARGO_BUILD_BUILD_DIR
$env:CARGO_TARGET_DIR = Join-Path $root "target/v$version"
$env:CARGO_BUILD_BUILD_DIR = Join-Path $root 'target'
Push-Location -LiteralPath $desktop
try {
    # Preserve a single option as one argument when splatting it into tauri.cmd.
    [string[]]$options = if ($NoBundle) { '--no-bundle' } else { '--bundles','nsis,msi' }
    & "$root/web/node_modules/.bin/tauri.cmd" build --ci @options -- --locked
    if ($LASTEXITCODE -ne 0) { throw 'Tauri build failed.' }
    if ($Sign) { & "$PSScriptRoot/sign-windows-release.ps1" -NotesFile $notes }
    Write-Output "Lumen v$version built in $env:CARGO_TARGET_DIR/release"
} finally {
    Pop-Location
    $env:CARGO_TARGET_DIR = $oldTarget
    $env:CARGO_BUILD_BUILD_DIR = $oldBuild
}
