#!/bin/sh
# Fixed WSL startup probe for `automexia shell-integration doctor --wsl
# --startup`, sent on stdin. It changes nothing. It runs the person's login
# shell three times, as opening a terminal would, to time it. Stdout is a
# bounded tab-separated protocol: every field is sanitized here and validated
# again by the host.
# This script's tools run in the C locale; the person's shell keeps theirs.
if [ "${LC_ALL+set}" = set ]; then
  person_lc_all=$LC_ALL
  person_has_lc_all=yes
else
  person_lc_all=''
  person_has_lc_all=no
fi
export LC_ALL=C

# Nanoseconds since the epoch, from GNU or BusyBox date.
now() {
  value=$(command -p date +%s%N 2>/dev/null) || return 1
  case $value in '' | *[!0-9]*) return 1 ;; esac
  printf '%s\n' "$value"
}

# Milliseconds from $1 to $2, both in microseconds since boot, or '-'.
span() {
  for value in "$1" "$2"; do
    case $value in '' | *[!0-9]*) printf '%s\n' -; return ;; esac
    if [ "${#value}" -gt 15 ]; then printf '%s\n' -; return; fi
  done
  if [ "$1" -eq 0 ] || [ "$2" -le "$1" ] || [ $(( ($2 - $1) / 1000 )) -gt 3600000 ]; then
    printf '%s\n' -
  else
    printf '%s\n' $(( ($2 - $1) / 1000 ))
  fi
}

# The last value of one key in one /etc/wsl.conf section, read as data.
wsl_conf() {
  [ -f /etc/wsl.conf ] && [ -r /etc/wsl.conf ] || return 0
  command -p dd if=/etc/wsl.conf bs=65537 count=1 2>/dev/null |
    command -p awk -v want_section="$1" -v want_key="$2" '
      { bytes += length($0) + 1; if (bytes > 65536) exit }
      { line = $0; sub(/\r$/, "", line); sub(/^[ \t]+/, "", line) }
      line ~ /^[#;]/ { next }
      line ~ /^\[/ {
        section = line; sub(/^\[[ \t]*/, "", section); sub(/[ \t]*\].*$/, "", section)
        section = tolower(section)
        next
      }
      section == want_section && index(line, "=") > 1 {
        key = substr(line, 1, index(line, "=") - 1); sub(/[ \t]+$/, "", key)
        if (tolower(key) != want_key) next
        value = substr(line, index(line, "=") + 1)
        sub(/^[ \t]+/, "", value); sub(/[ \t]*[#;].*$/, "", value); sub(/[ \t]+$/, "", value)
        if (value ~ /^".*"$/) value = substr(value, 2, length(value) - 2)
        found = value
      }
      END { if (length(found) <= 256) print found }
    ' 2>/dev/null
}

distro=${WSL_DISTRO_NAME:-}
case $distro in
  [!A-Za-z0-9]* | *[!A-Za-z0-9._-]*) distro='' ;;
esac
if [ "${#distro}" -gt 96 ]; then distro=''; fi

init_timeout=$(wsl_conf boot inittimeout)
case $init_timeout in '' | *[!0-9]*) init_timeout=10000 ;; esac
if [ "${#init_timeout}" -gt 7 ]; then init_timeout=10000; fi

append=$(wsl_conf interop appendwindowspath)
case $append in [Ff][Aa][Ll][Ss][Ee] | 0) append=no ;; *) append=yes ;; esac

# WSL appends Windows PATH folders under the automount root, /mnt/ by default.
root=$(wsl_conf automount root)
case $root in /*) ;; *) root=/mnt/ ;; esac
case $root in */) ;; *) root=$root/ ;; esac

path_total=0
path_windows=0
rest=${PATH:-}:
while [ -n "$rest" ] && [ "$path_total" -lt 9999 ]; do
  entry=${rest%%:*}
  rest=${rest#*:}
  [ -n "$entry" ] || continue
  path_total=$((path_total + 1))
  case $entry in
    "$root"[A-Za-z] | "$root"[A-Za-z]/*) path_windows=$((path_windows + 1)) ;;
  esac
done

# A missing command is looked up in every PATH folder. Subtract one clock read.
path_miss=-
best=''
for _ in 1 2 3; do
  a=$(now) || break
  command -v amx-startup-probe-missing-command >/dev/null 2>&1
  b=$(now) || break
  c=$(now) || break
  cost=$(( (b - a) - (c - b) ))
  if [ "$cost" -lt 0 ]; then cost=0; fi
  if [ -z "$best" ] || [ "$cost" -lt "$best" ]; then best=$cost; fi
done
if [ -n "$best" ]; then path_miss=$((best / 1000000)); fi

# With systemd, WSL waits up to [boot] initTimeout for the login session of
# the user it starts before it runs their shell on a cold start.
systemd=no
boot=-
session=-
init_name=''
if [ -r /proc/1/comm ]; then read -r init_name </proc/1/comm 2>/dev/null || init_name=''; fi
if [ "$init_name" = systemd ]; then
  systemd=yes
  start=$(command -p systemctl show -p UserspaceTimestampMonotonic --value 2>/dev/null)
  finish=$(command -p systemctl show -p FinishTimestampMonotonic --value 2>/dev/null)
  boot=$(span "$start" "$finish")
  uid=$(command -p id -u 2>/dev/null) || uid=''
  case $uid in
    '' | *[!0-9]*) ;;
    *)
      ready=$(command -p systemctl show "user@$uid.service" -p ActiveEnterTimestampMonotonic --value 2>/dev/null)
      session=$(span "$start" "$ready")
      ;;
  esac
fi

shell_path=${SHELL:-}
shell=${shell_path##*/}
case $shell in bash | zsh | fish) ;; *) shell=other ;; esac
case $shell_path in /*) ;; *) shell=other ;; esac
if [ ! -x "$shell_path" ]; then shell=other; fi

# The same environment Automexia gives a new session, so its integration loads.
# Arguments are extra options for the shell.
run_shell() (
  if [ "$person_has_lc_all" = yes ]; then LC_ALL=$person_lc_all; else unset LC_ALL; fi
  command -p env TERM=xterm-256color TERM_PROGRAM=Automexia AUTOMEXIA_SHELL_INTEGRATION=1 \
    timeout 20 "$shell_path" "$@" -l -i -c exit </dev/null
)

shell_time=-
if [ "$shell" != other ] && command -v timeout >/dev/null 2>&1 && now >/dev/null; then
  best=''
  for _ in 1 2; do
    a=$(now) || { best=''; break; }
    run_shell >/dev/null 2>&1
    status=$?
    b=$(now) || { best=''; break; }
    case $status in
      124) best=timeout; break ;;
      125 | 126 | 127) best=''; break ;;
    esac
    cost=$(( (b - a) / 1000000 ))
    if [ -z "$best" ] || [ "$cost" -lt "$best" ]; then best=$cost; fi
  done
  if [ -n "$best" ]; then shell_time=$best; fi
fi

printf 'amx-wsl-startup-v1\n'
printf 'distro\t%s\n' "$distro"
printf 'systemd\t%s\n' "$systemd"
printf 'boot-ms\t%s\n' "$boot"
printf 'session-ms\t%s\n' "$session"
printf 'init-timeout-ms\t%s\n' "$init_timeout"
if [ "$systemd" = yes ] && [ "$boot" != - ]; then
  # Boot durations such as "1min 2.345s" become whole milliseconds. Device
  # units are left out: nobody can change how long a disk takes to appear.
  command -p systemd-analyze blame --no-pager 2>/dev/null | command -p awk '
    NR > 400 { exit }
    {
      unit = $NF; ms = 0; valid = NF >= 2
      for (i = 1; i < NF; i++) {
        t = $i
        if (t ~ /^[0-9.]+h$/) ms += t * 3600000
        else if (t ~ /^[0-9.]+min$/) ms += t * 60000
        else if (t ~ /^[0-9.]+ms$/) ms += t
        else if (t ~ /^[0-9.]+us$/) ms += t / 1000
        else if (t ~ /^[0-9.]+s$/) ms += t * 1000
        else valid = 0
      }
      if (valid && length(unit) <= 128 && ms <= 3600000 && shown < 5 &&
          unit ~ /^[A-Za-z0-9@._:-]+[.](service|socket|mount|swap|timer|path)$/) {
        printf "unit\t%d\t%s\n", ms + 0.5, unit
        shown++
      }
    }
  '
fi
printf 'path\t%s\t%s\n' "$path_total" "$path_windows"
printf 'path-miss-ms\t%s\n' "$path_miss"
printf 'append-windows-path\t%s\n' "$append"
printf 'shell\t%s\n' "$shell"
printf 'shell-ms\t%s\n' "$shell_time"
case $shell_time in
  '' | *[!0-9]*) ;;
  *)
    if [ "$shell" = bash ]; then
      # Bash 5 stamps each traced command. The gap before the next stamp is the
      # cost of the command, including any program it ran. Only a location and
      # the command's first word leave the guest, never its arguments, and
      # never what follows an "=", such as the value in "TOKEN=value command".
      # Only this shell traces: -x isn't passed on to programs it runs.
      (
        PS4='+${EPOCHREALTIME:-} ${BASH_SOURCE[0]:-?}:${LINENO} '
        export PS4
        run_shell -x
      ) 2>&1 >/dev/null |
        command -p sed 's/^\([+][+]*\)\([0-9][0-9]*\)[.,]\([0-9][0-9]*\) /\1\2.\3 /' |
        command -p awk -v home="${HOME:-}" '
          function clean(text, limit) {
            sub(/=.*/, "=", text)
            gsub(/[^A-Za-z0-9._\/+:=@~-]/, "", text)
            return substr(text, 1, limit)
          }
          NR > 1000000 { exit }
          /^[+]+[0-9]+[.][0-9]+ [^ ]/ {
            stamp = $1; sub(/^[+]+/, "", stamp); t = stamp + 0
            if (seen) cost[key] += t - last
            seen = 1; last = t
            location = $2
            if (home ~ /^\/./ && index(location, home "/") == 1) {
              location = "~" substr(location, length(home) + 1)
            }
            word = clean($3, 32)
            if ((word == "command" || word == "builtin" || word == "exec" ||
                 word == "eval" || word == "sudo") && NF >= 4) {
              argument = clean($4, 32)
              if (argument != "") word = word " " argument
            }
            key = clean(location, 160) "\t" word
          }
          END {
            for (key in cost) {
              ms = int(cost[key] * 1000 + 0.5)
              if (ms >= 5 && ms <= 3600000 && key !~ /^[\t:]/ && key !~ /\t$/) {
                printf "line\t%d\t%s\n", ms, key
              }
            }
          }
        ' | command -p sort -t "$(printf '\t')" -k2,2nr | command -p head -n 5
    fi
    ;;
esac
printf 'end\n'
