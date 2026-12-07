# Castforge v3 — 100% Pure Rust Autonomous Coding Agent Engine (Claude Code & Codex Upgrade)
# Prerequisites: Rustup (https://rustup.rs) + Visual Studio C++ Build Tools (Desktop development with C++)

$ErrorActionPreference = "Stop"

Write-Host "1/3 Running Castforge v3 Rust unit & security test suite..." -ForegroundColor Cyan
cargo test --all-targets -- --nocapture

Write-Host "2/3 Compiling Desktop Mission Control (castforge-native.exe) & CLI (castforge.exe)..." -ForegroundColor Cyan
cargo build --release --bins --target x86_64-pc-windows-msvc

$desktopExe = "target\x86_64-pc-windows-msvc\release\castforge-native.exe"
$cliExe = "target\x86_64-pc-windows-msvc\release\castforge.exe"
Write-Host "3/3 Build complete (Zero WebView2 / Zero Electron):" -ForegroundColor Green
Write-Host "    Desktop Command Center : .\$desktopExe" -ForegroundColor Green
Write-Host "    Headless Agent CLI     : .\$cliExe" -ForegroundColor Green

if (Get-Command cargo-wix -ErrorAction SilentlyContinue) {
    Write-Host "Building optional Windows .msi installer via cargo-wix..." -ForegroundColor Cyan
    cargo wix --target x86_64-pc-windows-msvc
}
