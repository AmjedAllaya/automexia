#!/bin/bash
# Installs a test bundle, answers the question, switches and restores the
# default terminal, and opens a command script, on a disposable runner.
set -uo pipefail
out="$RUNNER_TEMP/handoff"
mkdir -p "$out"
failed=0
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; failed=1; fi; }

app="/Applications/Automexia Terminal.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/debug/automexia "$app/Contents/MacOS/automexia"
python3 tools/ci/release_identity.py plist 0.0.7-alpha \
    --template packaging/macos/Info.plist --output "$app/Contents/Info.plist"
codesign --force --deep --sign - "$app"
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
"$lsregister" -f "$app"
sw_vers

cat >/tmp/handlers.swift <<'SWIFT'
import CoreServices
for type in ["public.unix-executable", "com.apple.terminal.shell-script"] {
    let handler = LSCopyDefaultRoleHandlerForContentType(type as CFString, .all)?
        .takeRetainedValue() as String?
    print("\(type) \(handler ?? "none")")
}
SWIFT
handlers() { swift /tmp/handlers.swift; }
bin="$app/Contents/MacOS/automexia"
config="$HOME/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal"
mkdir -p "$config"
: >"$config/config.toml"
answer="$config/default-terminal/question.json"

handlers | tee "$out/before.txt"
"$bin" default-terminal status | tee "$out/status-before.txt"
check "not chosen at first" 'grep -q "is not your default" "$out/status-before.txt"'

echo "--- the question"
open -a "$app"
sleep 30
screencapture -x "$out/1-question.png"
check "the question was noted" 'test -f "$answer"'
cat "$answer" 2>/dev/null; echo
pkill -f "Automexia Terminal.app/Contents/MacOS/automexia"
sleep 3

echo "--- switch and restore"
"$bin" default-terminal enable | tee "$out/enable.txt"
check "enable succeeded" 'grep -q "now your default" "$out/enable.txt"'
handlers | tee "$out/chosen.txt"
check "both types are Automexia" '[ "$(grep -ci AutomexiaTerminal "$out/chosen.txt")" = 2 ]'
"$bin" default-terminal status | tee "$out/status-chosen.txt"
check "status says chosen" 'grep -q "is your default" "$out/status-chosen.txt"'
"$bin" default-terminal disable | tee "$out/disable.txt"
handlers | tee "$out/after.txt"
check "the earlier handlers are back" '[ "$(grep -ci AutomexiaTerminal "$out/after.txt")" = 0 ]'

echo "--- an opened file asks before it runs"
"$bin" default-terminal enable
rm -f /tmp/ran-by-command
printf '#!/bin/sh\ntouch /tmp/ran-by-command\n' >/tmp/hello.command
chmod +x /tmp/hello.command
xattr -w com.apple.quarantine "0081;00000000;Safari;" /tmp/hello.command
open /tmp/hello.command
sleep 30
screencapture -x "$out/2-run-question.png"
pgrep -fl "Automexia Terminal.app" || echo "the app is not running"
check "macOS opened it with Automexia" 'pgrep -f "Automexia Terminal.app/Contents/MacOS/automexia" >/dev/null'
check "not run without an answer" 'test ! -e /tmp/ran-by-command'
pkill -f "Automexia Terminal.app/Contents/MacOS/automexia"
"$bin" default-terminal disable
handlers

log="$config/logs/automexia.log"
[ -f "$log" ] && cp "$log" "$out/automexia.log"
# Small copies go into this log, where the results are read from.
for shot in "$out"/*.png; do
    sips -Z 1100 "$shot" --out /tmp/small.png >/dev/null
    base64 -i /tmp/small.png | fold -w 2000 | sed "s/^/SHOT $(basename "$shot") /"
done
exit $failed
