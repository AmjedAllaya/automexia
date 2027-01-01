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

clang -fobjc-arc -framework Cocoa -framework CoreGraphics scratch-e2e/click.m -o /tmp/click || exit 1
answer() { pgrep -fl "CoreServicesUIAgent|lsd" || echo "no agent"; limit 90 /tmp/click "$(echo "$1" | tr 'A-Z' 'a-z')"; sleep 4; }

echo "=== before"; limit 60 /tmp/probe show before
echo "=== choose Automexia"; limit 60 /tmp/probe set-all "$ours"; shot asked
answer Use; shot clicked; limit 60 /tmp/probe show confirmed; prefs; shot confirmed
echo "=== choose it again while chosen"; limit 60 /tmp/probe set-all "$ours"; shot asked-again
echo "=== put Terminal back"; limit 60 /tmp/probe set-all com.apple.Terminal; shot asked-back
answer Use; limit 60 /tmp/probe show restored; prefs
echo "=== choose Automexia, then keep Terminal"; limit 60 /tmp/probe set-all "$ours"
answer Keep; limit 60 /tmp/probe show kept; prefs

echo "=== open a command script while chosen"
limit 60 /tmp/probe set-all "$ours"
answer Use
limit 60 /tmp/probe show chosen
printf '#!/bin/sh\ntouch /tmp/ran-by-command\n' >/tmp/hello.command
chmod +x /tmp/hello.command
printf '#!/bin/sh\ntouch /tmp/ran-by-program\n' >/tmp/program
chmod +x /tmp/program
rm -f /tmp/started-with /tmp/ran-by-command /tmp/ran-by-program
limit 40 open /tmp/hello.command; echo "open ended with $?"
sleep 8
echo "started with: $(cat /tmp/started-with 2>/dev/null)"
test -e /tmp/ran-by-command && echo "the script ran" || echo "the script did not run"
shot after-open
pkill -f "Automexia Terminal.app/Contents/MacOS/automexia"
rm -f /tmp/started-with
limit 40 open /tmp/program; echo "open ended with $?"
sleep 8
echo "started with: $(cat /tmp/started-with 2>/dev/null)"
shot after-open-program
