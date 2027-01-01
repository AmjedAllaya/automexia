#!/bin/bash
# The whole macOS path with the real app, on a disposable runner: the question,
# macOS's own confirmation, opened files, restoring, and removing the app.
set -uo pipefail
out="$RUNNER_TEMP/handoff"
mkdir -p "$out"
failed=0
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; failed=1; fi; }
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
shot() {
    limit 30 screencapture -x "$out/$1.png" || { echo "no picture $1"; return; }
    sips -Z 900 "$out/$1.png" --out /tmp/small.png >/dev/null
    base64 -i /tmp/small.png | fold -w 2000 | sed "s/^/SHOT $1.png /"
}
clang -fobjc-arc -framework Cocoa -framework CoreServices -framework UniformTypeIdentifiers \
    scratch-e2e/probe.m -o /tmp/probe || exit 1
clang -fobjc-arc -framework Cocoa -framework CoreGraphics scratch-e2e/click.m -o /tmp/click || exit 1
clang -framework Cocoa -framework CoreGraphics scratch-e2e/key.m -o /tmp/key || exit 1
answer() { limit 450 /tmp/click "$1" 2; sleep 5; }
handlers() { limit 30 /tmp/probe show "$1" | sed 's/ shell=.*//'; }
press() { for code in "$@"; do /tmp/key "$code"; sleep 1; done; }
right=124; enter=36; escape=53

app="/Applications/Automexia Terminal.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/debug/automexia "$app/Contents/MacOS/automexia"
python3 tools/ci/release_identity.py plist 0.0.7-alpha \
    --template packaging/macos/Info.plist --output "$app/Contents/Info.plist"
codesign --force --deep --sign - "$app"
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
"$lsregister" -f "$app"
bin="$app/Contents/MacOS/automexia"
config="$HOME/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal"
mkdir -p "$config"
: >"$config/config.toml"
quit() { pkill -f "Automexia Terminal.app/Contents/MacOS/automexia"; sleep 3; }
status() { limit 30 "$bin" default-terminal status; }

handlers before
echo "status: $(status)"
check "not chosen at first" 'status | grep -q "is not your default"'

echo "=== the question, answered with Set as default"
open -a "$app"
sleep 30
shot 1-question
press $right $enter
sleep 8
shot 2-pressed-set
answer use
shot 3-confirmed
handlers confirmed
check "macOS uses Automexia for both" '[ "$(handlers now | grep -c io.github.AmjedAllaya.AutomexiaTerminal)" = 2 ]'
check "status says chosen" 'status | grep -q "is your default"'
quit

echo "=== a command script is opened"
rm -f /tmp/ran-by-command /tmp/ran-by-program
printf '#!/bin/sh\ntouch /tmp/ran-by-command\necho it ran\n' >/tmp/hello.command
printf '#!/bin/sh\ntouch /tmp/ran-by-program\n' >/tmp/program
chmod +x /tmp/hello.command /tmp/program
open /tmp/hello.command
sleep 15
shot 4-run-question
check "not run before an answer" 'test ! -e /tmp/ran-by-command'
press $enter
sleep 3
check "Enter on Cancel runs nothing" 'test ! -e /tmp/ran-by-command'
open /tmp/hello.command
sleep 8
press $right $enter
sleep 8
shot 5-after-run
check "Run runs it" 'test -e /tmp/ran-by-command'
echo "=== a program is opened, and Escape says no"
open /tmp/program
sleep 8
shot 6-program-question
press $escape
sleep 3
check "Escape runs nothing" 'test ! -e /tmp/ran-by-program'
quit

echo "=== restore"
echo "said: $(limit 60 "$bin" default-terminal disable)"
sleep 8
shot 7-restore-asked
answer use
handlers restored
check "Terminal is back" '[ "$(handlers now | grep -c com.apple.Terminal)" = 2 ]'
echo "said: $(limit 60 "$bin" default-terminal disable)"

echo "=== choose again, then keep Terminal in macOS's window"
echo "said: $(limit 60 "$bin" default-terminal enable)"
sleep 5
answer keep
handlers kept
check "keeping Terminal changes nothing" 'status | grep -q "is not your default"'

echo "=== choose, then remove the app"
echo "said: $(limit 60 "$bin" default-terminal enable)"
sleep 5
answer use
handlers chosen
rm -rf "$app"
sleep 10
handlers removed
rm -f /tmp/ran-by-command
limit 40 open /tmp/hello.command; echo "open ended with $?"
for _ in $(seq 60); do test -e /tmp/ran-by-command && break; sleep 2; done
pgrep -x Terminal >/dev/null && echo "Terminal is running"
shot 8-after-removal
check "a script still runs in Terminal once Automexia is gone" 'test -e /tmp/ran-by-command'

log="$config/logs/automexia.log"
[ -f "$log" ] && cp "$log" "$out/automexia.log"
exit $failed
