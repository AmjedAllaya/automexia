#!/usr/bin/env fish

set root (path resolve (path dirname (status filename))/../..)
set fixture (mktemp -d)
function cleanup --on-event fish_exit
    rm -rf -- "$fixture"
end
set -gx TERM_PROGRAM Automexia
set -gx AUTOMEXIA_CONFIG_HOME "$fixture/config"
set -e AUTOMEXIA_COMPLETION_ADAPTER_FISH_LOADED AUTOMEXIA_FISH_INTEGRATION_LOADED
mkdir -p "$AUTOMEXIA_CONFIG_HOME/generated/completion/fish"

set artifact "$AUTOMEXIA_CONFIG_HOME/generated/completion/fish/kubectl.fish"
printf '%s\n' 'complete -c kubectl -a managed-candidate' >"$artifact"
command sha256sum "$artifact" | read -l digest remainder; or exit 1
# Simulate an interrupted refresh: the candidate digest may be the second entry.
printf '%064d\n%s\n' 0 "$digest" >"$artifact.sha256"
set alias_generation (python3 "$root/tools/ci/create_cp31_alias_fixture.py" \
    --config-root "$AUTOMEXIA_CONFIG_HOME" --alias axt --value first); or exit 1
string match -qr '^[0-9a-f]{64}$' -- "$alias_generation"; or exit 1
source "$root/shell-integration/fish/automexia.fish" >/dev/null; or exit 1
set health (automexia_completion_health)
string match -q '*shell=fish*' -- "$health"; or exit 1
string match -q '*loaded=kubectl*' -- "$health"; or exit 1
string match -q '*managed-candidate*' -- (complete -c kubectl); or exit 1

string match -q '*state=ready*' -- (automexia_aliases_health); or exit 1
test (axt) = first; or exit 1

# Tab after `amx connect` asks amx for the answers, and only there.
functions -c amx __automexia_saved_amx
functions -e amx
function amx --inherit-variable fixture
    printf '%s\n' $argv >"$fixture/amx-words"
    printf '%s\n' web-01 'Front $(door)'
end
string match -q '*__automexia_complete_connect*' -- (complete -c amx); or exit 1
set -l answers (complete -C 'amx connect we')
contains -- web-01 $answers; or exit 1
test (string join ' ' <"$fixture/amx-words") = 'connect list --complete =we'; or exit 1
rm -f -- "$fixture/amx-words"
set answers (complete -C 'amx cd we')
not test -e "$fixture/amx-words"; or exit 1
functions -e amx
functions -c __automexia_saved_amx amx
functions -e __automexia_saved_amx

# Time the operation inside Fish, excluding interpreter startup. Keep 20
# post-warmup samples of three reloads each.
set performance_failed 0
set fish_alias_benchmark (python3 "$root/tools/ci/measure_completion_adapter.py" \
    --shell fish --alias-config-root "$AUTOMEXIA_CONFIG_HOME"); or set performance_failed 1
string match -qr '^shell=fish alias-reload-p95=[0-9]+\.[0-9]+ms budget=50ms$' -- $fish_alias_benchmark; or set performance_failed 1
set second_alias_generation (python3 "$root/tools/ci/create_cp31_alias_fixture.py" \
    --config-root "$AUTOMEXIA_CONFIG_HOME" --alias ayt --value second); or exit 1
test "$second_alias_generation" != "$alias_generation"; or exit 1
function ayt
    printf '%s' native
end
if automexia_aliases_reload
    exit 1
end
test (axt) = first; or exit 1
test (ayt) = native; or exit 1
string match -q '*state=collision*' -- (automexia_aliases_health); or exit 1
functions --erase ayt
automexia_aliases_reload; or exit 1
not functions --query axt; or exit 1
test (ayt) = second; or exit 1
set current_alias_generation (string trim <"$AUTOMEXIA_CONFIG_HOME/generated/aliases/current")
printf '%s\n' '# tampered' >>"$AUTOMEXIA_CONFIG_HOME/generated/aliases/generations/$current_alias_generation/fish/automexia-aliases.fish"
if automexia_aliases_reload
    exit 1
end
test (ayt) = second; or exit 1
string match -q '*state=tampered*' -- (automexia_aliases_health); or exit 1
printf '%s\n' disabled >"$AUTOMEXIA_CONFIG_HOME/generated/aliases/current"
chmod 600 "$AUTOMEXIA_CONFIG_HOME/generated/aliases/current"
env AUTOMEXIA_TEST_ROOT="$root" fish --no-config -c '
    source "$AUTOMEXIA_TEST_ROOT/shell-integration/fish/automexia.fish" >/dev/null
    not functions --query ayt
    string match -q "*state=disabled*" -- (automexia_aliases_health)
'; or exit 1

set prompt_marker (__automexia_fish_prompt | string escape)
string match -q '*133\;A\;aid=*' -- "$prompt_marker"; or exit 1
string match -q '*133\;B*' -- "$prompt_marker"; or exit 1
set preexec_marker (__automexia_fish_preexec | string escape)
string match -q '*133\;C*' -- "$preexec_marker"; or exit 1

# fish_postexec exposes the completed process status through $status; its event
# argument is the command line. A failing command must not be reported as a
# successful semantic prompt generation.
set failed_marker (begin; false; __automexia_fish_postexec; end | string escape)
string match -q '*133\\;D\\;1*' -- "$failed_marker"; or exit 1

# A native definition must prevent managed replacement in a clean adapter
# generation, and disabled mode must leave all native state untouched.
set -e AUTOMEXIA_COMPLETION_ADAPTER_FISH_LOADED
set -e __automexia_completion_loaded
set -e __automexia_completion_collisions
complete -e -c kubectl
complete -c kubectl -a native-candidate
source "$root/shell-integration/completion/fish/automexia-completion.fish"; or exit 1
string match -q '*native-candidate*' -- (complete -c kubectl); or exit 1
not string match -q '*managed-candidate*' -- (complete -c kubectl); or exit 1
string match -q '*collisions=kubectl*' -- (automexia_completion_health); or exit 1

set -gx AUTOMEXIA_COMPLETION_DISABLED 1
set -e AUTOMEXIA_COMPLETION_ADAPTER_FISH_LOADED
source "$root/shell-integration/completion/fish/automexia-completion.fish"; or exit 1
string match -q '*state=disabled*' -- (automexia_completion_health); or exit 1

set fish_adapter_benchmark (python3 "$root/tools/ci/measure_completion_adapter.py" --shell fish); or set performance_failed 1
# Command substitution returns a list of lines. Preserve each receipt as its
# own line so the matrix can parse both operations even when a budget fails.
printf '%s\n' $fish_alias_benchmark $fish_adapter_benchmark

set -e AUTOMEXIA_COMPLETION_ADAPTER_FISH_LOADED AUTOMEXIA_COMPLETION_DISABLED
complete -e -c kubectl
set unsafe_completion "$fixture/unsafe-fish"
mkdir -p "$unsafe_completion"
printf '%s\n' 'complete -c kubectl -a linked-candidate' >"$unsafe_completion/kubectl.fish"
command sha256sum "$unsafe_completion/kubectl.fish" | read -l unsafe_digest remainder; or exit 1
printf '%s\n' "$unsafe_digest" >"$unsafe_completion/kubectl.fish.sha256"
rm -rf -- "$AUTOMEXIA_CONFIG_HOME/generated/completion/fish"
ln -s "$unsafe_completion" "$AUTOMEXIA_CONFIG_HOME/generated/completion/fish"
source "$root/shell-integration/completion/fish/automexia-completion.fish"; or exit 1
not string match -q '*linked-candidate*' -- (complete -c kubectl); or exit 1
string match -q '*state=unsafe-path/native-fallback*' -- (automexia_completion_health); or exit 1

set -e AUTOMEXIA_COMPLETION_ADAPTER_FISH_LOADED
set -gx AUTOMEXIA_CONFIG_HOME relative-config-root
source "$root/shell-integration/completion/fish/automexia-completion.fish"; or exit 1
string match -q '*state=unsafe-path/native-fallback*' -- (automexia_completion_health); or exit 1

# The declared path ceiling must fail before any filesystem probe.
set -e AUTOMEXIA_COMPLETION_ADAPTER_FISH_LOADED
set -gx AUTOMEXIA_CONFIG_HOME "/"(string repeat -n 4097 x)
source "$root/shell-integration/completion/fish/automexia-completion.fish"; or exit 1
string match -q '*state=unsafe-path/native-fallback*' -- (automexia_completion_health); or exit 1

python3 "$root/tools/ci/test_shell_artifact_validation.py" --shell fish; or exit 1
echo 'PASS: Fish behavioral assertions completed'
if test $performance_failed -ne 0
    echo 'FAIL: Fish benchmark validation failed' >&2
    exit 1
end
echo "PASS: Fish integration is syntax-valid, editor-owned, digest-verified, linked-parent-safe, native-first, disable-safe, $fish_adapter_benchmark, $fish_alias_benchmark, and health-reporting"
