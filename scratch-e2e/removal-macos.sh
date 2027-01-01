#!/bin/bash
# Does Terminal run a script on this runner at all, and still after an app that
# was chosen for scripts has been removed?
set -uo pipefail
out="$RUNNER_TEMP/handoff"
mkdir -p "$out"
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
shot() {
    limit 30 screencapture -x "$out/$1.png" || { echo "no picture $1"; return; }
    sips -Z 900 "$out/$1.png" --out /tmp/small.png >/dev/null
    base64 -i /tmp/small.png | fold -w 2000 | sed "s/^/SHOT $1.png /"
}
clang -fobjc-arc -framework Cocoa -framework CoreServices -framework UniformTypeIdentifiers \
    scratch-e2e/probe.m -o /tmp/probe || exit 1
clang -fobjc-arc -framework Cocoa -framework CoreGraphics scratch-e2e/click.m -o /tmp/click || exit 1
try_script() {
    rm -f /tmp/ran-by-command
    printf '#!/bin/sh\ntouch /tmp/ran-by-command\n' >/tmp/hello.command
    chmod +x /tmp/hello.command
    limit 60 open /tmp/hello.command; echo "open ended with $?"
    for i in $(seq 90); do test -e /tmp/ran-by-command && break; sleep 2; done
    if test -e /tmp/ran-by-command; then echo "$1: the script ran after $((i * 2)) s or less"; else echo "$1: the script did not run in 180 s"; fi
    pgrep -x Terminal >/dev/null && echo "$1: Terminal is running"
    shot "$1"
    pkill -x Terminal; sleep 5
}
echo "=== control: nothing was ever changed"
limit 30 /tmp/probe show control
try_script control

ours=io.github.AmjedAllaya.AutomexiaTerminal
app="/Applications/Automexia Terminal.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
printf 'int main(void) { return 0; }\n' >/tmp/dummy.c
cc /tmp/dummy.c -o "$app/Contents/MacOS/automexia"
python3 tools/ci/release_identity.py plist 0.0.7-alpha \
    --template packaging/macos/Info.plist --output "$app/Contents/Info.plist"
codesign --force --deep --sign - "$app"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app"
echo "=== chosen, then removed"
limit 60 /tmp/probe set-all "$ours" >/dev/null
limit 450 /tmp/click use 2
limit 30 /tmp/probe show chosen
rm -rf "$app"
sleep 10
limit 30 /tmp/probe show removed
try_script removed
