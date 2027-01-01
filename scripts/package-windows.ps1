param(
    [switch]$SkipBuild,
    [string]$Target = "x86_64-pc-windows-msvc"
)

$ErrorActionPreference = "Stop"

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RootDir

# Extract workspace version from Cargo.toml
$CargoToml = Get-Content (Join-Path $RootDir "Cargo.toml") -Raw
if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "Cannot determine the workspace version from Cargo.toml"
}

$Arch = if ($Target -like "aarch64*") { "arm64" } else { "x64" }
$DistDir = Join-Path $RootDir "dist"
$StageDir = Join-Path $DistDir "NullShot-$Version-windows-$Arch"
$ZipPath = Join-Path $DistDir "NullShot-$Version-windows-$Arch.zip"
$ShaPath = "$ZipPath.sha256"

if (-not $SkipBuild) {
    Write-Host "[NullShot] Building Windows release binary ($Target)..."
    cargo build --release --target $Target -p nullshot-app
}

$BinPath = Join-Path $RootDir "target\$Target\release\nullshot.exe"
if (-not (Test-Path $BinPath)) {
    $BinPath = Join-Path $RootDir "target\release\nullshot.exe"
}
if (-not (Test-Path $BinPath)) {
    throw "Release binary not found at $BinPath"
}

Write-Host "[NullShot] Staging Windows portable package at $StageDir..."
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

Copy-Item -Force $BinPath (Join-Path $StageDir "NullShot.exe")
if (Test-Path (Join-Path $RootDir "LICENSE")) {
    Copy-Item -Force (Join-Path $RootDir "LICENSE") (Join-Path $StageDir "LICENSE.txt")
}
if (Test-Path (Join-Path $RootDir "README.md")) {
    Copy-Item -Force (Join-Path $RootDir "README.md") (Join-Path $StageDir "README.md")
}

if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Write-Host "[NullShot] Compressing $ZipPath..."
Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal

$Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
$ZipName = Split-Path -Leaf $ZipPath
"$Hash  $ZipName" | Out-File -FilePath $ShaPath -Encoding ascii -NoNewline

Write-Host "[NullShot] Windows package ready:"
Get-Item $ZipPath, $ShaPath | Format-Table Name, Length, LastWriteTime
