# Smoke-Test auf Windows: Koppeln (falsche/richtige PIN), Einstellungen, ohne GPU/Anzeige.
$ErrorActionPreference = "Stop"
$bin = Join-Path $PWD "target\release"
$root = Join-Path $PWD "smoke"
New-Item -ItemType Directory -Force "$root\host", "$root\client" | Out-Null
function Fail($m) { Write-Host "FEHLER: $m"; exit 1 }

# Einstellungen
$env:ZENVIEW_DIR = "$root\client"
& "$bin\zenview-client.exe" settings set fps 90; if ($LASTEXITCODE -ne 0) { Fail "settings set fps 90" }
$out = & "$bin\zenview-client.exe" settings | Out-String
if ($out -notmatch "fps\s+= 90") { Fail "fps=90 nicht gespeichert:`n$out" }
& "$bin\zenview-client.exe" settings set fps 999 2>$null; if ($LASTEXITCODE -eq 0) { Fail "fps=999 wurde akzeptiert" }

# Koppeln
$env:ZENVIEW_DIR = "$root\host"
$hostProc = Start-Process "$bin\zenview-host.exe" -ArgumentList "--pair", "--port", "48990" -RedirectStandardOutput "$root\host.out" -RedirectStandardError "$root\host.err" -PassThru -NoNewWindow
try {
    $pin = $null
    for ($i = 0; $i -lt 50 -and -not $pin; $i++) {
        Start-Sleep -Milliseconds 200
        if ((Test-Path "$root\host.out") -and ((Get-Content "$root\host.out" -Raw) -match "PIN: (\d{6})")) { $pin = $Matches[1] }
    }
    if (-not $pin) { Fail "Host zeigt keine PIN:`n$(Get-Content "$root\host.err" -Raw)" }
    Write-Host "PIN erhalten (Länge $($pin.Length))"
    $env:ZENVIEW_DIR = "$root\client"
    $wrong = if ($pin -eq "000000") { "111111" } else { "000000" }
    & "$bin\zenview-client.exe" pair "127.0.0.1:48990" $wrong 2>$null
    if ($LASTEXITCODE -eq 0) { Fail "falsche PIN wurde akzeptiert" }
    Write-Host "falsche PIN korrekt abgelehnt"
    & "$bin\zenview-client.exe" pair "127.0.0.1:48990" $pin
    if ($LASTEXITCODE -ne 0) { Fail "Koppeln mit richtiger PIN fehlgeschlagen:`n$(Get-Content "$root\host.err" -Raw)" }
    $dev = & "$bin\zenview-client.exe" devices | Out-String
    if ($dev -notmatch "127.0.0.1:48990") { Fail "Gerät nicht gespeichert:`n$dev" }
    Write-Host "gekoppelt:`n$dev"
}
finally {
    if ($hostProc -and -not $hostProc.HasExited) { Stop-Process -Id $hostProc.Id -Force }
}
Write-Host "Smoke-Test bestanden"
