# ==============================================================================
# Experienced LLMs: Slim Windows PowerShell Installer
# Usage:
#   irm https://github.com/developer88/experienced-llms/releases/latest/download/install.ps1 | iex
# ==============================================================================
param(
  [string]$Tag = "latest",
  [string]$InstallDir = "$env:LOCALAPPDATA\Programs\experienced-llms\bin",
  [switch]$Yes,
  [switch]$NoAnsi
)

$ErrorActionPreference = "Stop"

$Repo = "developer88/experienced-llms"
$VersionTag = $Tag
$AssetName = "experienced-llms-windows-x86_64.exe"

function Write-StepOk {
  param([string]$Message, [string]$Detail = "")
  $suffix = if ($Detail) { " ($Detail)" } else { "" }
  if ($NoAnsi) {
    Write-Output "[+] $Message$suffix"
  } else {
    Write-Host "  [+] $Message$suffix" -ForegroundColor Green
  }
}

function Write-StepWarn {
  param([string]$Message)
  if ($NoAnsi) {
    Write-Output "[!] $Message"
  } else {
    Write-Host "  [!] $Message" -ForegroundColor Yellow
  }
}

function Write-StepErr {
  param([string]$Message)
  if ($NoAnsi) {
    Write-Output "[-] Error: $Message"
  } else {
    Write-Host "  [-] Error: $Message" -ForegroundColor Red
  }
}

function Add-UserPathEntry {
  param([string]$Directory)
  $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
  $entries = @($userPath -split ';' | Where-Object { $_ -and $_.Trim() -ne "" })
  if (-not ($entries | Where-Object { $_.TrimEnd('\') -ieq $Directory.TrimEnd('\') })) {
    $newUserPath = if ($userPath) { "$Directory;$userPath".TrimEnd(';') } else { $Directory }
    [Environment]::SetEnvironmentVariable("Path", $newUserPath, "User")
    Write-StepOk "Added to user PATH" $Directory
  }
  if ($env:Path -notlike "*$Directory*") {
    $env:Path = "$Directory;$env:Path"
  }
}

$DestExe = Join-Path $InstallDir "experienced-llms.exe"
$ExperiencedHome = if ($env:EXPERIENCED_LLMS_HOME) { $env:EXPERIENCED_LLMS_HOME } else { "$env:USERPROFILE\.experienced-llms" }

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
New-Item -ItemType Directory -Force -Path $ExperiencedHome | Out-Null

if ($NoAnsi) {
  Write-Output ""
  Write-Output "Experienced LLMs — Autonomous global learning for AI coding agents"
  Write-Output ""
} else {
  Write-Host ""
  Write-Host "Experienced LLMs" -ForegroundColor Cyan -NoNewline
  Write-Host "  Autonomous global learning for AI coding agents" -ForegroundColor DarkGray
  Write-Host ""
}

# 1. Local repo install (dist / target\release / Cargo source)
$InstalledLocal = $false
$CurrentScriptDir = $PSScriptRoot
if ($CurrentScriptDir) {
  $LocalDist = Join-Path $CurrentScriptDir "dist\$AssetName"
  $LocalRelease = Join-Path $CurrentScriptDir "target\release\experienced-llms.exe"

  if (Test-Path $LocalDist) {
    Copy-Item -Path $LocalDist -Destination $DestExe -Force
    Write-StepOk "Installed from local dist" $LocalDist
    $InstalledLocal = $true
  } elseif (Test-Path $LocalRelease) {
    Copy-Item -Path $LocalRelease -Destination $DestExe -Force
    Write-StepOk "Installed from local release build" $LocalRelease
    $InstalledLocal = $true
  } elseif ((Test-Path (Join-Path $CurrentScriptDir "Cargo.toml")) -and (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-StepOk "Building from local Cargo source"
    Push-Location $CurrentScriptDir
    try { cargo build --release } finally { Pop-Location }
    if (Test-Path $LocalRelease) {
      Copy-Item -Path $LocalRelease -Destination $DestExe -Force
      $InstalledLocal = $true
    }
  }
}

# 2. Remote GitHub Release download + SHA-256 verification
if (-not $InstalledLocal) {
  $DownloadUrl = "https://github.com/$Repo/releases/$VersionTag/download/$AssetName"
  $SumsUrl = "https://github.com/$Repo/releases/$VersionTag/download/SHA256SUMS.txt"
  $TempTarget = "$DestExe.download"
  $DownloadSuccess = $false

  try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri $DownloadUrl -OutFile $TempTarget -UseBasicParsing
    if (Test-Path $TempTarget) { $DownloadSuccess = $true }
  } catch {
    Write-StepWarn "Prebuilt binary download failed: $_"
    if (Test-Path $TempTarget) { Remove-Item $TempTarget -Force -ErrorAction SilentlyContinue }
  }

  if ($DownloadSuccess) {
    try {
      $sumsResp = Invoke-WebRequest -Uri $SumsUrl -UseBasicParsing
      $sumsContent = if ($sumsResp.Content -is [byte[]]) {
        [System.Text.Encoding]::UTF8.GetString($sumsResp.Content)
      } else {
        [string]$sumsResp.Content
      }

      $expectedHash = $null
      foreach ($line in ($sumsContent -split "`r?`n")) {
        $trimmed = $line.Trim()
        if (-not $trimmed -or $trimmed.StartsWith("#")) { continue }
        $parts = $trimmed -split '\s+', 2
        if ($parts.Length -eq 2) {
          $hashCandidate = $parts[0].Trim().ToLowerInvariant()
          $fileCandidate = $parts[1].Trim().TrimStart('*') -replace '^\./', ''
          if ($fileCandidate -eq $AssetName -and $hashCandidate -match '^[0-9a-f]{64}$') {
            $expectedHash = $hashCandidate
            break
          }
        }
      }

      if (-not $expectedHash) {
        throw "Checksum entry for '$AssetName' not found in SHA256SUMS.txt"
      }

      $actualHash = (Get-FileHash -Path $TempTarget -Algorithm SHA256).Hash.ToLowerInvariant()
      if ($actualHash -ne $expectedHash) {
        throw "SHA-256 mismatch for '$AssetName' (expected $expectedHash, got $actualHash)"
      }

      Write-StepOk "Verified SHA-256 checksum" $AssetName
      Move-Item -Path $TempTarget -Destination $DestExe -Force
    } catch {
      if (Test-Path $TempTarget) { Remove-Item $TempTarget -Force -ErrorAction SilentlyContinue }
      Write-StepErr "Checksum verification failed: $_"
      exit 1
    }
  } else {
    if (Get-Command cargo -ErrorAction SilentlyContinue) {
      $pinnedTag = $null
      if ($VersionTag -and $VersionTag -ne "latest") {
        $pinnedTag = $VersionTag
      } else {
        try {
          $relInfo = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -UseBasicParsing -ErrorAction Stop
          $pinnedTag = $relInfo.tag_name
        } catch {
          $pinnedTag = $null
        }
      }
      if ($pinnedTag) {
        Write-StepOk "Building via Cargo from tag $pinnedTag"
        cargo install --git "https://github.com/$Repo" --tag "$pinnedTag" --bin experienced-llms --root "$env:LOCALAPPDATA\Programs\experienced-llms"
      } elseif ($env:EXPERIENCED_LLMS_ALLOW_UNPINNED -eq "1") {
        Write-StepWarn "EXPERIENCED_LLMS_ALLOW_UNPINNED=1 set; building from unpinned main branch"
        cargo install --git "https://github.com/$Repo" --bin experienced-llms --root "$env:LOCALAPPDATA\Programs\experienced-llms"
      } else {
        Write-StepErr "Could not resolve a release tag for pinned Cargo build. Set EXPERIENCED_LLMS_ALLOW_UNPINNED=1 to build from main."
        exit 1
      }
      if (-not (Test-Path $DestExe)) {
        Write-StepErr "Cargo build completed but $DestExe was not found."
        exit 1
      }
    } else {
      Write-StepErr "Failed to download prebuilt Windows binary and Cargo is not installed."
      Write-Output "To install from source: install Rust via https://rustup.rs and run:"
      Write-Output "  cargo install --git https://github.com/$Repo"
      exit 1
    }
  }
}

Write-StepOk "Binary installed" $DestExe

# 3. Persistent user PATH setup
Add-UserPathEntry -Directory $InstallDir

# 4. Initialize storage, skill, and agent hooks
$initHelp = & "$DestExe" init --help 2>&1
if ($initHelp -match "--yes") {
  & "$DestExe" init --yes 2>&1 | Out-Null
} else {
  & "$DestExe" init 2>&1 | Out-Null
}
Write-StepOk "Memory engine initialized" $ExperiencedHome

# 5. Summary
$installedVersion = "2.0.0"
try {
  $verStr = & "$DestExe" --version 2>&1
  if ($verStr -match "experienced-llms ([\w\.\-]+)") {
    $installedVersion = $matches[1]
  }
} catch {}

Write-Output ""
Write-Output "Installed Experienced LLMs v$installedVersion"
Write-Output "  Binary:   $DestExe"
Write-Output "  Storage:  $ExperiencedHome"
Write-Output ""
Write-Output "Next steps:"
Write-Output "  experienced-llms config --llm `"agy -p --disable-slash-commands --model gemini-helium-low`""
Write-Output "  experienced-llms doctor"
Write-Output "  experienced-llms status"
Write-Output ""
