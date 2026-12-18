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
$hostProc = Start-Process "$bin\zenview-host.exe" -ArgumentList "--pair", "Tester", "--port", "48990" -RedirectStandardOutput "$root\host.out" -RedirectStandardError "$root\host.err" -PassThru -NoNewWindow
try {
    $pin = $null
    for ($i = 0; $i -lt 50 -and -not $pin; $i++) {
        Start-Sleep -Milliseconds 200
        if ((Test-Path "$root\host.out") -and ((Get-Content "$root\host.out" -Raw) -match "PIN (\d{6})")) { $pin = $Matches[1] }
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

# --- Gesamte Anwendung (zenview.exe): Oberfläche + Host + Einladung + Bestätigung am Host
$env:ZENVIEW_DIR = "$root\app"
New-Item -ItemType Directory -Force "$root\app", "$root\friend" | Out-Null
$app = Start-Process "$bin\zenview.exe" -ArgumentList "--no-window" -PassThru
try {
    $info = $null
    for ($i = 0; $i -lt 50 -and -not $info; $i++) {
        Start-Sleep -Milliseconds 200
        if (Test-Path "$root\app\ui.json") { $info = Get-Content "$root\app\ui.json" -Raw | ConvertFrom-Json }
    }
    if (-not $info) { Fail "zenview.exe schreibt keine ui.json (Log: $(Get-Content "$root\app\zenview.log" -Raw -ErrorAction SilentlyContinue))" }
    $base = "http://127.0.0.1:$($info.port)"
    $h = @{ "X-Zenview-Token" = $info.token }
    $r = Invoke-WebRequest "$base/api/state" -SkipHttpErrorCheck
    if ($r.StatusCode -ne 401) { Fail "API ohne Token muss 401 liefern, war $($r.StatusCode)" }
    $st = Invoke-RestMethod "$base/api/state" -Headers $h
    if (-not $st.host_available) { Fail "Host nicht verfügbar:`n$(Get-Content "$root\app\zenview.log" -Raw)" }
    Write-Host "Oberfläche läuft, device_bound=$($st.host.device_bound)"
    if (-not $st.host.device_bound) { Fail "Schlüssel ist nicht per DPAPI gebunden" }
    # Die Oberfläche muss die Windows-Funktionen wirklich kennen (nicht nur die Standard-Antworten ohne Windows-Anbindung)
    if (-not $st.vdisplay -or -not $st.vdisplay.state) { Fail "state.vdisplay fehlt: die Anwendung liefert keine Auskunft zu virtuellen Monitoren" }
    if (-not $st.camera -or -not $st.camera.state) { Fail "state.camera fehlt" }
    if ($null -eq $st.audio -or $null -eq $st.audio.inputs -and $null -eq $st.audio.outputs) { Fail "state.audio fehlt" }
    if ($st.accent -notmatch '^#[0-9a-f]{6}$') { Fail "state.accent ungültig: $($st.accent)" }
    Write-Host "Windows-Anbindung: vdisplay=$($st.vdisplay.state), camera=$($st.camera.state), accent=$($st.accent)"
    foreach ($a in "/css/app.css", "/js/core.js", "/js/theme.js") {
        $ar = Invoke-WebRequest "$base$a" -SkipHttpErrorCheck
        if ($ar.StatusCode -ne 200) { Fail "Datei $a nicht erreichbar ($($ar.StatusCode))" }
    }
    $csp = (Invoke-WebRequest "$base/" -SkipHttpErrorCheck).Headers["Content-Security-Policy"]
    if ("$csp" -notmatch "script-src 'self'" -or "$csp" -notmatch "style-src 'self'") { Fail "CSP erlaubt die eigenen Dateien nicht: $csp" }
    Invoke-RestMethod -Method Post "$base/api/invite" -Headers $h -ContentType "application/json" -Body '{"friend":"Tester"}' | Out-Null
    $pin = (Invoke-RestMethod "$base/api/state" -Headers $h).host.invite.pin
    $env:ZENVIEW_DIR = "$root\friend"
    $pair = Start-Process "$bin\zenview-client.exe" -ArgumentList "pair", "127.0.0.1:$($st.host_port)", $pin -PassThru -NoNewWindow -RedirectStandardOutput "$root\pair.out" -RedirectStandardError "$root\pair.err"
    $pending = $null
    for ($i = 0; $i -lt 60 -and -not $pending; $i++) {
        Start-Sleep -Milliseconds 250
        $p = (Invoke-RestMethod "$base/api/state" -Headers $h).host.pending
        if ($p -and $p.Count -gt 0) { $pending = $p[0] }
    }
    if (-not $pending) { Fail "Host fragt nicht nach Bestätigung für das neue Gerät" }
    Invoke-RestMethod -Method Post "$base/api/decide" -Headers $h -ContentType "application/json" -Body (@{ number = $pending.id; allow = $true } | ConvertTo-Json) | Out-Null
    if (-not $pair.WaitForExit(20000)) { Fail "Koppeln hängt" }
    if ($pair.ExitCode -ne 0) { Fail "Koppeln mit Bestätigung fehlgeschlagen:`n$(Get-Content "$root\pair.err" -Raw)" }
    $st = Invoke-RestMethod "$base/api/state" -Headers $h
    if ($st.host.friends.Count -ne 1 -or $st.host.friends[0].devices.Count -ne 1) { Fail "Gerät wurde nicht dem Freund zugeordnet" }
    Write-Host "Freund '$($st.host.friends[0].name)' mit Gerät '$($st.host.friends[0].devices[0].name)' gekoppelt (nach Bestätigung am Host)"
    Invoke-RestMethod -Method Post "$base/api/quit" -Headers $h -ContentType "application/json" -Body "{}" | Out-Null
    if (-not $app.WaitForExit(5000)) { Fail "zenview.exe beendet sich nicht" }
}
finally {
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id -Force }
}
Write-Host "Smoke-Test bestanden"
