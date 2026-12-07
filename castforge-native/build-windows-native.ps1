# Castforge Native v2 — 100% Pure Rust Windows 11 Build & Test Script
# Prerequisites: Rustup (https://rustup.rs) + Visual Studio C++ Build Tools (Desktop development with C++)

$ErrorActionPreference = "Stop"

Write-Host "1/3 Running Castforge Native v2 Rust unit & security tests..." -ForegroundColor Cyan
cargo test -- --nocapture

Write-Host "2/3 Compiling optimized 100% Pure Rust Windows 11 x64 binary (castforge-native.exe)..." -ForegroundColor Cyan
cargo build --release --target x86_64-pc-windows-msvc

$exePath = "target\x86_64-pc-windows-msvc\release\castforge-native.exe"
Write-Host "3/3 Build complete (Zero WebView2 / Zero Electron): $exePath" -ForegroundColor Green

if (Get-Command cargo-wix -ErrorAction SilentlyContinue) {
    Write-Host "Building optional Windows .msi installer via cargo-wix..." -ForegroundColor Cyan
    cargo wix --target x86_64-pc-windows-msvc
} else {
    Write-Host "Tip: Run 'cargo install cargo-wix' to generate a Windows .msi installer." -ForegroundColor Yellow
}

Write-Host "Launch with: .\$exePath" -ForegroundColor Green
