#!/bin/bash
# Tries each way of choosing a default terminal, on a disposable runner.
set -uo pipefail
out="$RUNNER_TEMP/handoff"
mkdir -p "$out"
ours=io.github.AmjedAllaya.AutomexiaTerminal
app="/Applications/Automexia Terminal.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
printf '#include <unistd.h>\n#include <stdio.h>\nint main(int c, char **v) { FILE *f = fopen("/tmp/started-with", "a"); for (int i = 0; i < c; i++) fprintf(f, "%%s ", v[i]); fprintf(f, "\\n"); fclose(f); sleep(20); return 0; }\n' >/tmp/dummy.c
cc /tmp/dummy.c -o "$app/Contents/MacOS/automexia"
python3 tools/ci/release_identity.py plist 0.0.7-alpha \
    --template packaging/macos/Info.plist --output "$app/Contents/Info.plist"
codesign --force --deep --sign - "$app"
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
"$lsregister" -f "$app"
sw_vers
clang -fobjc-arc -framework Cocoa -framework CoreServices -framework UniformTypeIdentifiers \
    scratch-e2e/probe.m -o /tmp/probe || exit 1

limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
prefs() { defaults read com.apple.LaunchServices/com.apple.launchservices.secure LSHandlers 2>&1 | grep -v '^$' | tr '\n' ' '; echo; }
shot() {
    limit 30 screencapture -x "$out/$1.png" || { echo "no picture $1"; return; }
    sips -Z 900 "$out/$1.png" --out /tmp/small.png >/dev/null
    base64 -i /tmp/small.png | fold -w 2000 | sed "s/^/SHOT $1.png /"
}

echo "=== before"; limit 60 /tmp/probe show before; prefs
echo "=== set all roles"; limit 60 /tmp/probe set-all "$ours"; prefs; shot after-set-all
echo "=== put Terminal back"; limit 60 /tmp/probe set-all com.apple.Terminal; prefs
echo "=== set shell role"; limit 60 /tmp/probe set-shell "$ours"; prefs; shot after-set-shell
echo "=== put Terminal back"; limit 60 /tmp/probe set-shell com.apple.Terminal; prefs
echo "=== workspace call"; limit 90 /tmp/probe workspace "$app"; prefs; shot after-workspace
echo "=== put Terminal back"; limit 90 /tmp/probe workspace /System/Applications/Utilities/Terminal.app; prefs

echo "=== open a command script while chosen"
limit 60 /tmp/probe set-shell "$ours"
limit 60 /tmp/probe set-all "$ours"
printf '#!/bin/sh\ntouch /tmp/ran-by-command\n' >/tmp/hello.command
chmod +x /tmp/hello.command
xattr -w com.apple.quarantine "0081;00000000;Safari;" /tmp/hello.command
rm -f /tmp/started-with /tmp/ran-by-command
(limit 40 open /tmp/hello.command; echo "open ended with $?") &
sleep 20
echo "started with: $(cat /tmp/started-with 2>/dev/null)"
test -e /tmp/ran-by-command && echo "the script ran" || echo "the script did not run"
shot after-open
wait
