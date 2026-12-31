# Builds the zip for a GitHub release, without the folder names of this PC in the app.
# GitHub runs this for a pushed tag like v1.0.4 and makes a draft release with the files (.github/workflows/release.yml).
# To try it here: powershell -ExecutionPolicy Bypass -File release.ps1
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$HOME\.cargo" }
$hide = "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$PSScriptRoot=crust" | ForEach-Object { "'$_'" }
cargo build --release --locked --config "target.x86_64-pc-windows-gnullvm.rustflags=[$($hide -join ',')]"
if ($LASTEXITCODE) { throw 'The build failed' }
$folder = "$PSScriptRoot\dist\Crust"
New-Item -ItemType Directory -Force $folder | Out-Null
Copy-Item target\x86_64-pc-windows-gnullvm\release\crust.exe "$folder\Crust.exe"
Copy-Item LICENSE, THIRD-PARTY.md $folder
Compress-Archive $folder "dist\Crust-$version.zip" -Force
# The release needs both. The Update button in the settings downloads the app itself.
# Then add the version to the Older versions box in README.md.
Copy-Item "$folder\Crust.exe" dist\Crust.exe
Get-FileHash "dist\Crust-$version.zip", dist\Crust.exe | Select-Object Hash, Path
