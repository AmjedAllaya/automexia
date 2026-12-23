#!/bin/sh
# Start the installed terminal on the X display mounted from the host and require
# it to stay open. A missing library or graphics driver ends it within seconds.
set -eu
status=0
SHELL=/bin/sh timeout 20 automexia </dev/null >/tmp/automexia.log 2>&1 || status=$?
if [ "$status" != 124 ]; then
    cat /tmp/automexia.log >&2
    echo "automexia exited with status $status instead of staying open" >&2
    exit 1
fi
echo "automexia opened its window and stayed open"
