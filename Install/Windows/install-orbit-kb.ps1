# Orbit KB — Windows 10 / 11 Installer (x64 & ARM64)
# Usage:
#   powershell -ExecutionPolicy Bypass -File Install\Windows\install-orbit-kb.ps1
# Or once repo is public:
#   irm https://raw.githubusercontent.com/Cyclopsticks007/OrbitKB/main/Install/Windows/install-orbit-kb.ps1 | iex

$ErrorActionPreference = "Stop"

$Repo = if ($env:ORBIT_REPO) { $env:ORBIT_REPO } else { "Cyclopsticks007/OrbitKB" }
$InstallDir = if ($env:ORBIT_INSTALL_DIR) { $env:ORBIT_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "OrbitKB\bin" }
$Token = $env:GITHUB_TOKEN
if (-not $Token -and (Get-Command gh -ErrorAction SilentlyContinue)) {
    try { $Token = (gh auth token 2>$null).Trim() } catch { $Token = $null }
}

$Arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
$CandidateAssets = if ($Arch -eq "Arm64") {
    @("orbit-kb-aarch64-pc-windows-msvc.zip", "orbit-kb-x86_64-pc-windows-msvc.zip")
} else {
    @("orbit-kb-x86_64-pc-windows-msvc.zip")
}

Write-Host "[Orbit KB] Installing for Windows ($Arch)..." -ForegroundColor Cyan

$Headers = @{
    "User-Agent" = "orbit-kb-installer"
    "Accept"     = "application/vnd.github+json"
}
if ($Token) {
    $Headers["Authorization"] = "Bearer $Token"
}

$ApiUrl = "https://api.github.com/repos/$Repo/releases/latest"
$Release = Invoke-RestMethod -Uri $ApiUrl -Headers $Headers

$Asset = $null
foreach ($Name in $CandidateAssets) {
    $Asset = $Release.assets | Where-Object { $_.name -eq $Name } | Select-Object -First 1
    if ($Asset) { break }
}

if (-not $Asset) {
    throw "No Windows release asset found in $($Release.tag_name) at https://github.com/$Repo/releases"
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("orbit-kb-install-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Asset.name
    Write-Host "[Orbit KB] Downloading $($Asset.name)..." -ForegroundColor Cyan

    if ($Token) {
        $DlHeaders = @{
            "User-Agent"    = "orbit-kb-installer"
            "Accept"        = "application/octet-stream"
            "Authorization" = "Bearer $Token"
        }
        Invoke-WebRequest -Uri $Asset.url -Headers $DlHeaders -OutFile $ZipPath
    } else {
        Invoke-WebRequest -Uri $Asset.browser_download_url -OutFile $ZipPath
    }

    # Verify SHA-256 checksum against checksums.txt if published
    $SumAsset = $Release.assets | Where-Object { $_.name -eq "checksums.txt" } | Select-Object -First 1
    if ($SumAsset) {
        $SumPath = Join-Path $TmpDir "checksums.txt"
        if ($Token) {
            Invoke-WebRequest -Uri $SumAsset.url -Headers $DlHeaders -OutFile $SumPath
        } else {
            Invoke-WebRequest -Uri $SumAsset.browser_download_url -OutFile $SumPath
        }
        $Match = Get-Content $SumPath | Where-Object { $_ -match "\s+\*?\.?/?$([regex]::Escape($Asset.name))$" } | Select-Object -First 1
        if ($Match) {
            $Expected = ($Match.Trim() -split "\s+")[0].ToLowerInvariant()
            $Actual = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($Actual -ne $Expected) {
                throw "SHA-256 verification FAILED! Expected $Expected, got $Actual"
            }
            Write-Host "[OK] Verified SHA-256 checksum ($($Actual.Substring(0, 16))...)" -ForegroundColor Green
        }
    }

    $ExtractDir = Join-Path $TmpDir "extracted"
    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    $ExeSrc = Get-ChildItem -Path $ExtractDir -Filter "orbit-kb.exe" -Recurse | Select-Object -First 1
    if (-not $ExeSrc) {
        throw "Archive did not contain orbit-kb.exe"
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $DestExe = Join-Path $InstallDir "orbit-kb.exe"
    Copy-Item -Path $ExeSrc.FullName -Destination $DestExe -Force

    # Run built-in Windows installer (sets up orbit.cmd alias, HKCU User PATH, and Start Menu shortcut)
    $env:ORBIT_INSTALL_DIR = $InstallDir
    & $DestExe install --skip-binary-copy

    Write-Host ""
    Write-Host "[OK] Orbit KB installed! Open a new Terminal / PowerShell and run 'orbit', or launch 'Orbit KB' from the Start Menu." -ForegroundColor Green
}
finally {
    Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
