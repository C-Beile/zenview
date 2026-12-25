#!/bin/bash
# Durchlauf auf einem echten Mac: Programm starten, koppeln, Stream-Fenster öffnen, Dashboard, neu verbinden, beenden.
# Bilder landen in $OUT; kleine Fassungen stehen zusätzlich als Text im Protokoll (zwischen den BILD-Zeilen).
set -uo pipefail
bin=$1
OUT=${OUT:-e2e-out}; mkdir -p "$OUT"
W=$(mktemp -d); mkdir -p "$W/host" "$W/client"
fail() { echo "FEHLER: $*"; echo "--- Host-Log"; tail -60 "$W/host/zenview.log"; echo "--- Client-Log"; tail -60 "$W/client/zenview.log"; shot fehler; kill $(jobs -p) 2>/dev/null; pkill -f "$bin" ; exit 1; }
shot() {
  screencapture -x "$OUT/$1.png" && sips -s format jpeg -s formatOptions 45 -Z 900 "$OUT/$1.png" --out "$OUT/$1.jpg" >/dev/null
  echo "BILD-ANFANG $1"; base64 -i "$OUT/$1.jpg" | fold -w 2000; echo "BILD-ENDE $1"
}
api() { curl -s -m 20 -H "X-Zenview-Token: $token" -H "Content-Type: application/json" ${2:+-d "$2"} "http://127.0.0.1:$port/api/$1"; }
start_host() {
  rm -f "$W/host/ui.json"
  ZENVIEW_DIR="$W/host" "$bin" --no-window > "$W/host.out" 2>&1 &
  for _ in $(seq 60); do [ -s "$W/host/ui.json" ] && break; sleep 0.25; done
  [ -s "$W/host/ui.json" ] || fail "Programm startet nicht"
  port=$(plutil -extract port raw "$W/host/ui.json"); token=$(plutil -extract token raw "$W/host/ui.json")
  api state > "$W/state.json"
}
get() { plutil -extract "$1" raw "$W/state.json" 2>/dev/null; }
wait_log() { for _ in $(seq "$3"); do grep -q "$2" "$1" && return 0; sleep 0.5; done; return 1; }

start_host
echo "Plattform $(get platform), Hosten möglich: $(get host_available), Bildschirm: $(get permissions.screen), Steuern: $(get permissions.control)"
[ "$(get platform)" = mac ] && [ "$(get host_available)" = true ] || fail "Zustand unerwartet: $(head -c 600 "$W/state.json")"
[ "$(stat -f %Lp "$W/host/host.json")" = 600 ] || fail "Schlüsseldatei ist für andere lesbar"

# Programmfenster (WKWebView) zeigen
api show '{}' >/dev/null; sleep 4; shot 1-fenster

# Koppeln wie ein zweiter Computer
api invite '{}' >/dev/null; api state > "$W/state.json"; pin=$(get host.invite.pin); hp=$(get host_port); name=$(get host.host_name)
ZENVIEW_DIR="$W/client" "$bin" pair "127.0.0.1:$hp" 000000 2>/dev/null && [ "$pin" != 000000 ] && fail "falsche PIN angenommen"
ZENVIEW_DIR="$W/client" "$bin" pair "127.0.0.1:$hp" "$pin" || fail "Koppeln"
echo "gekoppelt mit '$name'"

# Stream-Fenster
ZENVIEW_DIR="$W/client" "$bin" connect "$name" > "$W/client.out" 2>&1 &
wait_log "$W/host/zenview.log" "Host: .* fps" 40 || fail "kein Bild vom Host"
sleep 2; api state > "$W/state.json"
[ "$(get host.session.windows)" = 1 ] || fail "Host meldet keine Sitzung"
shot 2-stream
osascript -e 'tell application "System Events" to key code 2 using {control down, option down}' || echo "(Tastendruck per AppleScript nicht möglich)"
sleep 1.5; shot 3-dashboard
grep -E "Host: |VideoToolbox|Audio" "$W/host/zenview.log" | tail -5
grep -iE "error|warn|ABSTURZ" "$W/client/zenview.log" | grep -v iroh | tail -10

# Host stürzt ab und kommt wieder → das Stream-Fenster verbindet sich selbst neu
hostpid=$(plutil -extract pid raw "$W/host/ui.json"); kill -9 "$hostpid"; sleep 1; start_host
for i in $(seq 40); do api state > "$W/state.json"; [ "$(get host.session.windows)" = 1 ] && break; sleep 0.5; done
[ "$(get host.session.windows)" = 1 ] || fail "keine automatische Wiederverbindung"
echo "nach Neustart des Hosts selbst wieder verbunden"
sleep 3; shot 4-wieder-verbunden

api kick '{}' >/dev/null; sleep 2; api state > "$W/state.json"
[ -z "$(get host.session.windows)" ] || fail "Trennen wirkt nicht"
hostpid=$(plutil -extract pid raw "$W/host/ui.json"); api quit '{}' >/dev/null
for _ in $(seq 40); do kill -0 "$hostpid" 2>/dev/null || break; sleep 0.25; done
kill -0 "$hostpid" 2>/dev/null && fail "Programm beendet sich nicht"
[ -e "$W/host/ui.json" ] && fail "nicht aufgeräumt"
grep -q "ABSTURZ" "$W/host/zenview.log" "$W/client/zenview.log" && fail "Absturz im Protokoll"
pkill -f "$bin"; echo "Mac-Durchlauf bestanden"
