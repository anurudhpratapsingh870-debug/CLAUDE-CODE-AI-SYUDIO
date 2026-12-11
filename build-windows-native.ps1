# Castforge v3 — 100% Pure Rust Autonomous Coding Agent Engine
# Prerequisites: Rustup (https://rustup.rs) + Visual Studio C++ Build Tools (Desktop development with C++)
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "Castforge"),
    [switch]$SyncInstall,
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"

$cargoVersion = (Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
if (-not $cargoVersion) { $cargoVersion = "unknown" }
$gitCommit = "unknown"
try {
    $rev = (git rev-parse --short HEAD 2>$null)
    if ($rev) { $gitCommit = $rev.Trim() }
} catch {}

Write-Host "Castforge Windows Native Build — v$cargoVersion (commit $gitCommit)" -ForegroundColor Cyan

if (-not $SkipTests) {
    Write-Host "1/4 Running Castforge v3 Rust unit & security test suite..." -ForegroundColor Cyan
    cargo test --all-targets -- --nocapture
} else {
    Write-Host "1/4 Skipping cargo test (-SkipTests specified)." -ForegroundColor Yellow
}

Write-Host "2/4 Compiling Desktop Mission Control (castforge-native.exe) & CLI (castforge.exe)..." -ForegroundColor Cyan
cargo build --release --bins --target x86_64-pc-windows-msvc

$desktopExe = Resolve-Path "target\x86_64-pc-windows-msvc\release\castforge-native.exe"
$cliExe = Resolve-Path "target\x86_64-pc-windows-msvc\release\castforge.exe"

$desktopHash = (Get-FileHash -LiteralPath $desktopExe -Algorithm SHA256).Hash
$cliHash = (Get-FileHash -LiteralPath $cliExe -Algorithm SHA256).Hash

Write-Host "3/4 Build complete (Zero WebView2 / Zero Electron):" -ForegroundColor Green
Write-Host "    Version / Commit       : v$cargoVersion ($gitCommit)" -ForegroundColor Green
Write-Host "    Desktop Command Center : $desktopExe" -ForegroundColor Green
Write-Host "    Desktop SHA-256        : $desktopHash" -ForegroundColor Green
Write-Host "    Headless Agent CLI     : $cliExe" -ForegroundColor Green
Write-Host "    CLI SHA-256            : $cliHash" -ForegroundColor Green

Write-Host "4/4 Checking installed copies & shortcuts for stale binaries..." -ForegroundColor Cyan
$candidateInstallDirs = @(
    $InstallDir,
    (Join-Path $env:LOCALAPPDATA "Castforge"),
    (Join-Path $env:LOCALAPPDATA "Programs\Castforge"),
    "C:\Program Files\Castforge"
) | Select-Object -Unique

$staleFound = $false
foreach ($dir in $candidateInstallDirs) {
    if (-not $dir) { continue }
    $installedDesktop = Join-Path $dir "castforge-native.exe"
    if (Test-Path -LiteralPath $installedDesktop) {
        $instHash = (Get-FileHash -LiteralPath $installedDesktop -Algorithm SHA256).Hash
        if ($instHash -ne $desktopHash) {
            $staleFound = $true
            Write-Warning "STALE INSTALL DETECTED at $installedDesktop"
            Write-Warning "  Installed SHA-256 : $instHash"
            Write-Warning "  Fresh Build SHA-256: $desktopHash"
        } else {
            Write-Host "    Installed copy matches build SHA-256: $installedDesktop" -ForegroundColor Green
        }
    }
}

# Inspect Desktop & Start Menu shortcuts pointing to castforge-native.exe
$shortcutDirs = @(
    [Environment]::GetFolderPath("Desktop"),
    (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs")
)
try {
    $wsh = New-Object -ComObject WScript.Shell
    foreach ($sdir in $shortcutDirs) {
        if (-not (Test-Path -LiteralPath $sdir)) { continue }
        Get-ChildItem -Path $sdir -Filter "*Castforge*.lnk" -Recurse -ErrorAction SilentlyContinue | ForEach-Object {
            $lnk = $wsh.CreateShortcut($_.FullName)
            if ($lnk.TargetPath -and (Test-Path -LiteralPath $lnk.TargetPath)) {
                $targetHash = (Get-FileHash -LiteralPath $lnk.TargetPath -Algorithm SHA256).Hash
                if ($targetHash -ne $desktopHash) {
                    $staleFound = $true
                    Write-Warning "STALE SHORTCUT: $($_.FullName) -> $($lnk.TargetPath) (SHA-256 $targetHash != $desktopHash)"
                } else {
                    Write-Host "    Shortcut up to date: $($_.FullName) -> $($lnk.TargetPath)" -ForegroundColor Green
                }
            }
        }
    }
} catch {}

if ($SyncInstall) {
    Write-Host "Syncing fresh binaries to $InstallDir ..." -ForegroundColor Cyan
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Item -LiteralPath $desktopExe -Destination (Join-Path $InstallDir "castforge-native.exe") -Force
    Copy-Item -LiteralPath $cliExe -Destination (Join-Path $InstallDir "castforge.exe") -Force
    $syncedDesktopHash = (Get-FileHash -LiteralPath (Join-Path $InstallDir "castforge-native.exe") -Algorithm SHA256).Hash
    $syncedCliHash = (Get-FileHash -LiteralPath (Join-Path $InstallDir "castforge.exe") -Algorithm SHA256).Hash
    if ($syncedDesktopHash -ne $desktopHash -or $syncedCliHash -ne $cliHash) {
        throw "Install sync verification failed: copied SHA-256 does not match freshly built executable."
    }
    Write-Host "Synced & verified SHA-256 in $InstallDir" -ForegroundColor Green
} elseif ($staleFound) {
    Write-Host "Tip: Re-run with '.\build-windows-native.ps1 -SyncInstall' (or specify -InstallDir) to update installed executables and verify matching SHA-256 hashes." -ForegroundColor Yellow
}

if (Get-Command cargo-wix -ErrorAction SilentlyContinue) {
    Write-Host "Building optional Windows .msi installer via cargo-wix..." -ForegroundColor Cyan
    cargo wix --target x86_64-pc-windows-msvc
}
