$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
$root = (Get-Location).Path
$version = (Get-Content -Raw package.json | ConvertFrom-Json).version
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'src-tauri/target' }
$bin = Join-Path $target 'release'
cargo build --release --locked --manifest-path src-tauri/Cargo.toml
if ($LASTEXITCODE -ne 0) { throw 'Release build failed' }

$files = [ordered]@{
    'yo-monitor.exe' = Join-Path $bin 'yo-monitor.exe'
    'resources/yo-monitor-collector.exe' = Join-Path $bin 'resources/yo-monitor-collector.exe'
    'README.md' = 'README.md'
    'README.zh-CN.md' = 'README.zh-CN.md'
    'docs/images/overview-en.png' = 'docs/images/overview-en.png'
    'docs/images/overview-zh.png' = 'docs/images/overview-zh.png'
    'yo-monitor.mp4' = 'yo-monitor.mp4'
}
foreach ($item in $files.Values) {
    if (!(Test-Path -LiteralPath $item -PathType Leaf)) { throw "Missing $item" }
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
New-Item -ItemType Directory -Force -Path release | Out-Null
$out = Join-Path $root "release/yo-monitor-$version-win-x64.zip"
$tmp = "$out.$([guid]::NewGuid()).tmp"
$zip = [IO.Compression.ZipFile]::Open($tmp, 'Create')
try {
    foreach ($entry in $files.GetEnumerator()) {
        $path = (Resolve-Path -LiteralPath $entry.Value).Path
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $path, "yo-monitor/$($entry.Key)") | Out-Null
    }
} finally { $zip.Dispose() }
Move-Item -LiteralPath $tmp -Destination $out -Force
$hash = [Security.Cryptography.SHA256]::Create()
$stream = [IO.File]::OpenRead($out)
try {
    $digest = [BitConverter]::ToString($hash.ComputeHash($stream)).Replace('-', '').ToLowerInvariant()
    Write-Output "$digest  $out"
} finally {
    $stream.Dispose()
    $hash.Dispose()
}
