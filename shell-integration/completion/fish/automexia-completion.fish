# Automexia CP1 Fish completion adapter. `complete -c` inventories names only;
# it does not execute completion bodies. Existing Fish definitions win.
# Keep early returns inside a function for Fish 3.3 (Ubuntu 22.04).
function __automexia_completion_initialize
    set -q AUTOMEXIA_COMPLETION_ADAPTER_FISH_LOADED; and return 0
    set -g AUTOMEXIA_COMPLETION_ADAPTER_FISH_LOADED 1
    set -g __automexia_completion_root ''
    if set -q AUTOMEXIA_CONFIG_HOME; and test -n "$AUTOMEXIA_CONFIG_HOME"
        set __automexia_completion_root "$AUTOMEXIA_CONFIG_HOME"
    else
        # The integration names the kernel without a process; asked on its own,
        # the adapter starts `uname` as before.
        set -l kernel "$__automexia_fish_kernel"
        test -n "$kernel"; or set kernel (command uname -s)
        if test "$kernel" = Darwin
            set __automexia_completion_root "$HOME/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal"
        else if set -q XDG_CONFIG_HOME; and test -n "$XDG_CONFIG_HOME"
            set __automexia_completion_root "$XDG_CONFIG_HOME/automexia"
        else
            set __automexia_completion_root "$HOME/.config/automexia"
        end
    end
    set -g __automexia_completion_config_root "$__automexia_completion_root"
    set __automexia_completion_root "$__automexia_completion_root/generated/completion"
    set -g __automexia_completion_collisions
    set -g __automexia_completion_loaded

    function __automexia_completion_directory_safe
        string match -qr '^/' -- "$__automexia_completion_root"; or return 1
        test (string length -- "$__automexia_completion_config_root") -le 4096; or return 1
        set -l generated_dir (string replace -r '/[^/]*$' '' -- "$__automexia_completion_root")
        set -l config_dir (string replace -r '/[^/]*$' '' -- "$generated_dir")
        set -l shell_dir "$__automexia_completion_root/fish"
        for directory in "$config_dir" "$generated_dir" "$__automexia_completion_root" "$shell_dir"
            test -L "$directory"; and return 1
            if test -e "$directory"; and not test -d "$directory"
                return 1
            end
        end
        return 0
    end

    set -g __automexia_completion_path_safe 0
    __automexia_completion_directory_safe; and set __automexia_completion_path_safe 1

    function __automexia_completion_hash --argument-names file
        set -l output
        # Hash tools run externally; their lookup must not autoload functions.
        if command --query sha256sum
            set output (command sha256sum -- "$file"); or return 1
            string match -rg '^([0-9a-f]{64})[ \t]' -- "$output"
        else if command --query shasum
            set output (command shasum -a 256 -- "$file"); or return 1
            string match -rg '^([0-9a-f]{64})[ \t]' -- "$output"
        else if command --query openssl
            set output (command openssl dgst -sha256 "$file"); or return 1
            string match -rg ' ([0-9a-f]{64})$' -- "$output"
        else
            return 127
        end
    end

    function __automexia_load_completion --argument-names target
        set -l file "$__automexia_completion_root/fish/$target.fish"
        test -f "$file"; and not test -L "$file"; or return 0
        test -f "$file.sha256"; and not test -L "$file.sha256"; or return 0
        set -l existing (complete -c "$target")
        if test (count $existing) -gt 0
            set -ga __automexia_completion_collisions $target
            return 0
        end
        set -l sizes (command stat -c '%s' -- "$file" "$file.sha256" 2>/dev/null)
        or set sizes (command stat -f '%z' "$file" "$file.sha256" 2>/dev/null)
        or return 0
        test (count $sizes) -eq 2; and \
            string match -qr '^[0-9]{1,7}$' -- "$sizes[1]"; and \
            string match -qr '^[0-9]{1,3}$' -- "$sizes[2]"; and \
            test "$sizes[1]" -le 1114112; and test "$sizes[2]" -le 192; or return 0
        set -l expected_digests
        while read -l expected
            string match -qr '^[0-9a-f]{64}$' -- "$expected"; or return 0
            set -a expected_digests "$expected"
            test (count $expected_digests) -le 2; or return 0
        end <"$file.sha256"
        test (count $expected_digests) -ge 1; or return 0
        set -l actual (__automexia_completion_hash "$file"); or return 0
        contains -- "$actual" $expected_digests; or return 0
        source "$file"
        set -ga __automexia_completion_loaded $target
    end

    # Tab after `amx connect`: names, lists, tags and options, as `amx` itself
    # knows them, with the server used last first. Files come after a key option.
    function __automexia_completes_connect
        set -l words (commandline -opc)
        test (count $words) -ge 2; and test "$words[2]" = connect; or return 1
        not contains -- "$words[-1]" -i --key
    end

    function __automexia_complete_connect
        set -l words (commandline -opc) (commandline -ct)
        set -e words[1..2]
        amx connect list --complete =$words </dev/null 2>/dev/null
    end

    function automexia_completion_health
        set -l state enabled
        if test $__automexia_completion_path_safe -ne 1
            set state unsafe-path/native-fallback
        else if set -q AUTOMEXIA_COMPLETION_DISABLED; and test "$AUTOMEXIA_COMPLETION_DISABLED" = 1
            set state disabled
        else if test -f "$__automexia_completion_root/.disabled"
            set state disabled
        end
        set -l loaded (string join , $__automexia_completion_loaded)
        set -l collisions (string join , $__automexia_completion_collisions)
        test -n "$loaded"; or set loaded none
        test -n "$collisions"; or set collisions none
        printf 'shell=fish\nversion=%s\nstate=%s\nloaded=%s\ncollisions=%s\n' \
            "$version" "$state" "$loaded" "$collisions"
    end

    set -l completion_disabled 0
    if set -q AUTOMEXIA_COMPLETION_DISABLED; and test "$AUTOMEXIA_COMPLETION_DISABLED" = 1
        set completion_disabled 1
    end
    if test $__automexia_completion_path_safe -eq 1; and test $completion_disabled -eq 0; and not test -f "$__automexia_completion_root/.disabled"
        for target in docker kubectl oc helm
            __automexia_load_completion $target
        end
        if test (count (complete -c amx)) -eq 0
            complete -c amx -n __automexia_completes_connect -f -k -a '(__automexia_complete_connect)'
        end
    end
end

__automexia_completion_initialize
functions --erase __automexia_completion_initialize
