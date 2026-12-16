<#
.SYNOPSIS
    Install, update, or remove BitBar on Windows 10/11 (x86_64).
.DESCRIPTION
    Downloads the verified BitBar binary from GitHub Releases (or builds locally
    with -FromSource), installs to %LOCALAPPDATA%\Programs\BitBar\bitbar.exe,
    adds it to the user PATH, and configures the tray host (Alt+M hotkey).
#>
[CmdletBinding()]
param(
    [string]$Repo = $(if ($env:BITBAR_REPO) { $env:BITBAR_REPO } else { "Anujbr00/BitBar" }),
    [string]$FromSource = "",
    [string]$InstallDir = "$env:LOCALAPPDATA\Programs\BitBar",
    [switch]$NoTray,
    [switch]$NoPath,
    [switch]$Uninstall
)

$ErrorActionPreference = "Stop"

function Write-Info([string]$msg) { Write-Host "  $msg" }

$TargetExe = Join-Path $InstallDir "bitbar.exe"
$StartupDir = [Environment]::GetFolderPath("Startup")
$StartMenuDir = Join-Path ([Environment]::GetFolderPath("StartMenu")) "Programs\BitBar"
$TrayShortcut = Join-Path $StartupDir "BitBar Tray.lnk"

if ($Uninstall) {
    Write-Host "Removing BitBar..."
    Get-Process -Name "bitbar" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    if (Test-Path $TrayShortcut) { Remove-Item $TrayShortcut -Force }
    if (Test-Path $StartMenuDir) { Remove-Item $StartMenuDir -Recurse -Force }
    if (Test-Path $TargetExe) { Remove-Item $TargetExe -Force }
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if ($UserPath) {
        $Filtered = ($UserPath -split ';' | Where-Object { $_ -and ($_ -ne $InstallDir) }) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $Filtered, "User")
    }
    Write-Host "BitBar removed (settings and playlists kept)."
    return
}

if ([Environment]::Is64BitOperatingSystem -eq $false) {
    throw "BitBar prebuilt Windows binaries require 64-bit Windows (x86_64)."
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$StagedExe = Join-Path $InstallDir "bitbar.new.exe"

if ($FromSource) {
    Write-Info "Building BitBar from source ($FromSource)..."
    Push-Location $FromSource
    try {
        cargo build --release --locked
        Copy-Item "target\release\bitbar.exe" $StagedExe -Force
    } finally {
        Pop-Location
    }
} else {
    $Asset = "bitbar-windows-x86_64.exe"
    $ReleaseBase = if ($env:BITBAR_RELEASE_URL) {
        $env:BITBAR_RELEASE_URL.TrimEnd('/')
    } else {
        "https://github.com/$Repo/releases/latest/download"
    }
    $SumsPath = Join-Path $env:TEMP "bitbar-SHA256SUMS-$PID.txt"
    try {
        Write-Info "Fetching SHA256SUMS..."
        Invoke-WebRequest -UseBasicParsing -Uri "$ReleaseBase/SHA256SUMS" -OutFile $SumsPath
        $Match = Select-String -Path $SumsPath -Pattern "([0-9a-fA-F]{64})\s+\*?$([Regex]::Escape($Asset))"
        if (-not $Match) {
            throw "SHA256SUMS did not include an entry for $Asset. Build from source with -FromSource instead."
        }
        $ExpectedHash = $Match.Matches[0].Groups[1].Value.ToLowerInvariant()
        Write-Info "Downloading $Asset..."
        Invoke-WebRequest -UseBasicParsing -Uri "$ReleaseBase/$Asset" -OutFile $StagedExe
        $ActualHash = (Get-FileHash -Algorithm SHA256 -Path $StagedExe).Hash.ToLowerInvariant()
        if ($ActualHash -ne $ExpectedHash) {
            Remove-Item $StagedExe -Force -ErrorAction SilentlyContinue
            throw "SHA-256 checksum mismatch for $Asset."
        }
        Write-Info "Verified SHA-256 checksum."
    } finally {
        Remove-Item $SumsPath -Force -ErrorAction SilentlyContinue
    }
}

# Stop running tray/daemon cleanly before replacing exe
Get-Process -Name "bitbar" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 250
Move-Item -Path $StagedExe -Destination $TargetExe -Force

if (-not $NoPath) {
    $CurrentPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $Segments = if ($CurrentPath) { $CurrentPath -split ';' } else { @() }
    if ($Segments -notcontains $InstallDir) {
        $NewPath = (($Segments + $InstallDir) | Where-Object { $_ }) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        $env:Path = "$env:Path;$InstallDir"
        Write-Info "Added $InstallDir to user PATH."
    }
}

# Create Start Menu & Tray shortcuts
$Shell = New-Object -ComObject WScript.Shell
New-Item -ItemType Directory -Force -Path $StartMenuDir | Out-Null

$PopupLnk = $Shell.CreateShortcut((Join-Path $StartMenuDir "BitBar Search.lnk"))
$PopupLnk.TargetPath = $TargetExe
$PopupLnk.Arguments = "popup"
$PopupLnk.WindowStyle = 7
$PopupLnk.Save()

$MiniLnk = $Shell.CreateShortcut((Join-Path $StartMenuDir "BitBar Mini.lnk"))
$MiniLnk.TargetPath = $TargetExe
$MiniLnk.Arguments = "mini"
$MiniLnk.WindowStyle = 7
$MiniLnk.Save()

if (-not $NoTray) {
    $Lnk = $Shell.CreateShortcut($TrayShortcut)
    $Lnk.TargetPath = $TargetExe
    $Lnk.Arguments = "tray"
    $Lnk.WindowStyle = 7
    $Lnk.Save()
    Start-Process -FilePath $TargetExe -ArgumentList "tray" -WindowStyle Hidden
    Write-Info "Started BitBar Tray (press Alt+M to search, left-click tray icon for Mini-player)."
}

Write-Host ""
Write-Host "Installed BitBar to $TargetExe"
& $TargetExe --version
