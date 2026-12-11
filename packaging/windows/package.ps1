# A zip of a release build, with ffmpeg beside it (BtbN's GPL build, which
# has NVENC, x264 and libass). Run on Windows after cargo build --release:
#   powershell -File packaging\windows\package.ps1
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
$out = "target\package"
$name = "Medipulator-windows"  # fixed, so the latest release has it at the same address
$dir = Join-Path $out $name
if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item target\release\medipulator.exe (Join-Path $dir "Medipulator.exe")
$zip = Join-Path $env:TEMP "ffmpeg.zip"
Invoke-WebRequest "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip" -OutFile $zip
$unz = Join-Path $env:TEMP "ffmpeg"
if (Test-Path $unz) { Remove-Item -Recurse -Force $unz }
Expand-Archive $zip $unz
$bin = Get-ChildItem $unz -Recurse -Filter ffmpeg.exe | Select-Object -First 1
Copy-Item (Join-Path $bin.DirectoryName "ffmpeg.exe") $dir
Copy-Item (Join-Path $bin.DirectoryName "ffprobe.exe") $dir
Copy-Item (Join-Path $bin.Directory.Parent.FullName "LICENSE.txt") (Join-Path $dir "ffmpeg-LICENSE.txt") -ErrorAction SilentlyContinue
Compress-Archive -Force $dir (Join-Path $out "$name.zip")
Write-Output (Join-Path $out "$name.zip")
