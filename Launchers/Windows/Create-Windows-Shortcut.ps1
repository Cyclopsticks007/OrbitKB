# Create Start Menu AND Desktop shortcuts for Orbit KB on Windows
$ErrorActionPreference = "Stop"

$OrbitBin = Join-Path $env:LOCALAPPDATA "OrbitKB\bin\orbit-kb.exe"
if (-not (Test-Path $OrbitBin)) {
    $Cmd = Get-Command orbit-kb.exe -ErrorAction SilentlyContinue
    if ($Cmd) { $OrbitBin = $Cmd.Source }
}
if (-not (Test-Path $OrbitBin)) {
    throw "orbit-kb.exe not found. Run Install\Windows\Install-OrbitKB.bat first."
}

$Ws = New-Object -ComObject WScript.Shell
$Targets = @(
    (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Orbit KB.lnk"),
    (Join-Path ([Environment]::GetFolderPath("Desktop")) "Orbit KB.lnk")
)

$UseWt = [bool](Get-Command wt.exe -ErrorAction SilentlyContinue)

foreach ($Lnk in $Targets) {
    $Parent = Split-Path -Parent $Lnk
    if (-not (Test-Path $Parent)) { New-Item -ItemType Directory -Path $Parent -Force | Out-Null }
    $Sc = $Ws.CreateShortcut($Lnk)
    if ($UseWt) {
        $Sc.TargetPath = "wt.exe"
        $Sc.Arguments = "--title `"Orbit KB`" `"$OrbitBin`""
    } else {
        $Sc.TargetPath = $OrbitBin
    }
    $Sc.WorkingDirectory = $env:USERPROFILE
    $Sc.Description = "Orbit Knowledge Base — Terminal Second Brain"
    $Sc.Save()
    Write-Host "[OK] Created shortcut: $Lnk" -ForegroundColor Green
}
