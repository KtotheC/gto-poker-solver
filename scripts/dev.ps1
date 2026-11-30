# Start the solver API server (release build) and the Vite dev server.
# Usage:  powershell -ExecutionPolicy Bypass -File scripts\dev.ps1
# Ctrl+C stops both.

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

Push-Location $root
try {
    Write-Host "Building server (release)..." -ForegroundColor Cyan
    cargo build --release -p ps-server
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    if (-not (Test-Path "$root\web\node_modules")) {
        Write-Host "Installing web dependencies..." -ForegroundColor Cyan
        Push-Location "$root\web"
        npm install
        Pop-Location
    }

    $server = Start-Process -PassThru -NoNewWindow -FilePath "$root\target\release\poker-solver-server.exe" -WorkingDirectory $root
    Write-Host "API server pid $($server.Id) on http://127.0.0.1:7878" -ForegroundColor Green
    Write-Host "UI (Vite) on http://localhost:5173" -ForegroundColor Green

    Push-Location "$root\web"
    try {
        npm run dev
    } finally {
        Pop-Location
    }
} finally {
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force }
    Pop-Location
}
