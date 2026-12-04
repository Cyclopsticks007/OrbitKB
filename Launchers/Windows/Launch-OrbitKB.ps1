# PowerShell launcher for Orbit KB on Windows

$OrbitBin = Join-Path $env:LOCALAPPDATA "OrbitKB\bin\orbit-kb.exe"
if (-not (Test-Path $OrbitBin)) {
    $Cmd = Get-Command orbit-kb.exe -ErrorAction SilentlyContinue
    if ($Cmd) { $OrbitBin = $Cmd.Source }
}

if (-not (Test-Path $OrbitBin)) {
    Write-Host "Orbit KB is not installed yet. Run Install\Windows\Install-OrbitKB.bat first!" -ForegroundColor Yellow
    exit 1
}

& $OrbitBin @args
