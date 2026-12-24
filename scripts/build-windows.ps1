# Builds dist\plane-ship-tracker-windows-x64.zip. Run on Windows with Rust installed.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$target = "x86_64-pc-windows-msvc"
# Include the C runtime, so that nothing else has to be installed.
$env:RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --release --target $target
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$folder = "dist\Plane and Ship Tracker"
if (Test-Path $folder) { Remove-Item -Recurse -Force $folder }
New-Item -ItemType Directory -Force $folder | Out-Null
Copy-Item "target\$target\release\plane-ship-tracker.exe" $folder
Copy-Item LICENSE, THIRD-PARTY-LICENSES.txt, "docs\user-guide\*.pdf", "docs\Antenna lengths.txt" $folder
$zip = "dist\plane-ship-tracker-windows-x64.zip"
Compress-Archive -Path $folder -DestinationPath $zip -Force
Write-Output "Built $zip"
