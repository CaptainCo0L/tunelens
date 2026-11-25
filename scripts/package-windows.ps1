# Build the portable Windows zip: dist\TuneLens-<version>-windows-x64.zip
# Holds tunelens-gui.exe, the tunelens CLI and a README. FFmpeg is not bundled; TuneLens finds
# an installed copy (beside the exe, PATH, winget, Scoop or Chocolatey).
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$name = "TuneLens-$version-windows-x64"

cargo build --release -p tunelens-gui -p tunelens-cli
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$stage = Join-Path dist $name
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item target\release\tunelens-gui.exe, target\release\tunelens.exe $stage

@"
TuneLens $version

  tunelens-gui.exe   the desktop app. Drop a folder or file on its window, or press Ctrl+O.
  tunelens.exe       the command line: tunelens inspect FILE, tunelens audit FOLDER

TuneLens needs FFmpeg to measure audio (without it, it shows tags only).
Install it once with:

  winget install Gyan.FFmpeg

or put ffmpeg.exe and ffprobe.exe next to tunelens-gui.exe.
TuneLens never changes your files.
"@ | Set-Content -Encoding utf8 (Join-Path $stage 'README.txt')

$zip = "dist\$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $stage -DestinationPath $zip
Get-Item $zip | Select-Object Name, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 1) } }
