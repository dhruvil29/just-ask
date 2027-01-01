# Just Ask — 1-Time Setup Installer for Windows 10/11 (x64 & ARM64)
$ErrorActionPreference = "Stop"

Write-Host "=== Just Ask 1-Time Setup (Windows) ==="
$RootDir = Split-Path -Parent $PSScriptRoot

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "Please install rustup from https://rustup.rs or run: winget install Rustlang.Rustup"
    exit 1
}

Write-Host "Building optimized Just Ask single binary..."
cargo build --manifest-path "$RootDir\Cargo.toml" --release --bin just-ask

$InstallDir = "$env:LOCALAPPDATA\JustAsk\bin"
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item "$RootDir\target\release\just-ask.exe" "$InstallDir\just-ask.exe" -Force

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath -notlike "*$InstallDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$UserPath;$InstallDir", "User")
}

Write-Host "Installed to: $InstallDir\just-ask.exe"
& "$InstallDir\just-ask.exe" setup
