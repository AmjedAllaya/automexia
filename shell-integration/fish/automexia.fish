# Automexia Fish integration. Fish retains ownership of its prompt, editor,
# history, autosuggestions, key bindings, and candidate presentation.
# Keep early returns inside a function for Fish 3.3 (Ubuntu 22.04).
function __automexia_initialize
    set -l automexia_term_program ''
    set -l automexia_shell_integration ''
    set -q TERM_PROGRAM; and set automexia_term_program "$TERM_PROGRAM"
    set -q AUTOMEXIA_SHELL_INTEGRATION; and set automexia_shell_integration "$AUTOMEXIA_SHELL_INTEGRATION"
    if test "$automexia_shell_integration" = 0
        return 0
    end
    if test "$automexia_term_program" != Automexia; and test "$automexia_shell_integration" != 1
        return 0
    end
    set -q AUTOMEXIA_FISH_INTEGRATION_LOADED; and return 0
    set -g AUTOMEXIA_FISH_INTEGRATION_LOADED 1
    set -gx AUTOMEXIA_SHELL_INTEGRATION 1
    set -gx TERM_PROGRAM Automexia
    set -gx COLORTERM truecolor
    if not set -q AUTOMEXIA_AMX; or test "$AUTOMEXIA_AMX" != 0
        if not functions -q amx
            function amx --description 'Automexia commands, including google search'
                # Only the shell can change its own directory. `amx cd <place>`
                # asks the helper for the folder, then enters it here; listing,
                # --print and every other shape go to the helper unchanged.
                if test (count $argv) -eq 2; and test "$argv[1]" = cd; and not string match -q -- '-*' "$argv[2]"
                    set -l destination (amx cd --print "$argv[2]")
                    or return $status
                    cd -- "$destination"
                    return $status
                end
                set -l binary (command -s amx)
                if test (count $binary) -gt 0
                    command "$binary" $argv
                    return $status
                end
                if set -q AUTOMEXIA_CLI
                    set binary "$AUTOMEXIA_CLI"
                end
                if test (count $binary) -eq 0
                    set binary (command -s automexia)
                end
                if test (count $binary) -eq 0; or not test -x "$binary"
                    printf '%s\n' 'amx: Automexia command unavailable; reopen a current Automexia session.' >&2
                    return 127
                end
                if string match -q '*.exe' -- "$binary"; and set -q WSL_DISTRO_NAME
                    command "$binary" --amx-wsl-distribution "$WSL_DISTRO_NAME" --amx-wsl-cwd "$PWD" --amx-wsl-path (string join ':' -- $PATH) --amx-wsl-home "$HOME" $argv
                else
                    command "$binary" $argv
                end
            end
        end
    end
    # Keep `ssh` usable: this pane's TERM is xterm-automexia, which most hosts do
    # not know. The helper makes the system client send a terminal type every
    # host knows and does nothing else; it never changes your ssh configuration.
    # A user alias or function wins, and AUTOMEXIA_SSH=0 before loading disables it.
    if not set -q AUTOMEXIA_SSH; or test "$AUTOMEXIA_SSH" != 0
        if not functions -q ssh
            function ssh --description 'OpenSSH with a terminal type every host knows'
                # A Windows executable reached from WSL cannot carry input and
                # resizing across its process bridge, and WSL panes carry no
                # private terminal type.
                if set -q AUTOMEXIA_CLI; and test -x "$AUTOMEXIA_CLI"; and not string match -q '*.exe' -- "$AUTOMEXIA_CLI"
                    command "$AUTOMEXIA_CLI" +ssh --integration terminal -- $argv
                else
                    command ssh $argv
                end
            end
        end
    end
    set -g __automexia_fish_prompt_generation 0

    # SetUserVar values are base64-encoded by Fish itself: a base64|tr pipeline
    # per value cost tens of milliseconds of process startup each under WSL, on
    # every new shell. Fish has no byte-level string access, so URL escaping
    # exposes the UTF-8 bytes: each byte is %XX or an unreserved ASCII
    # character. Print the RFC 4648 base64 of $value, or return 1 before the
    # byte loop when it holds more than $limit bytes.
    #
    # A command substitution costs Fish about 70 microseconds, nine times what
    # the builtin inside it costs, and this runs for every identity field of
    # every new shell. So each stage is one substitution over the whole value,
    # not one per byte: printf turns every token into its byte at once, and one
    # loop inside one substitution prints every group's four alphabet positions.
    set -g __automexia_base64_alphabet (string split '' -- ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/)
    function __automexia_base64 --argument-names value limit
        set -l tokens (string match -ar '%[0-9A-Fa-f]{2}|.' -- (string escape --style=url -- "$value"))
        set -l total (count $tokens)
        test $total -le $limit; or return 1
        set -q tokens[1]; or return 0
        # printf reads 0xHH as that byte and 'c as the code of the character c.
        set -l operands (string replace -r '^%(..)$' '0x$1' -- $tokens)
        set operands (string replace -r '^(.)$' "'"'$1' -- $operands)
        set -l bytes (printf '%d\n' $operands)
        # Zero bytes complete the last group; padding replaces their sextets.
        set -l remainder (math "$total % 3")
        switch $remainder
            case 1
                set -a bytes 0 0
            case 2
                set -a bytes 0
        end
        set -l positions (
            while set -q bytes[1]
                set -l b0 $bytes[1]
                set -l b1 $bytes[2]
                set -l b2 $bytes[3]
                set -e bytes[1..3]
                math "floor($b0 / 4) + 1"
                math "($b0 % 4) * 16 + floor($b1 / 16) + 1"
                math "($b1 % 16) * 4 + floor($b2 / 64) + 1"
                math "$b2 % 64 + 1"
            end
        )
        set -l encoded $__automexia_base64_alphabet[$positions]
        switch $remainder
            case 1
                set -e encoded[-2..-1]
                set -a encoded = =
            case 2
                set -e encoded[-1]
                set -a encoded =
        end
        printf '%s' $encoded
    end

    function __automexia_hint_encode --argument-names value
        test -n "$value"; or return 0
        test (string length -- "$value") -le 4096; or return 1
        string match -rq '[\x00-\x1f\x7f-\x9f]' -- "$value"; and return 1
        set -l encoded (__automexia_base64 "$value" 4096); or return 1
        # Fish counts Unicode scalars. Base64 length plus padding independently
        # bounds the original UTF-8 payload to 4096 bytes on older Fish versions.
        set -l size (string length -- "$encoded")
        test $size -gt 0; and test $size -le 5464; or return 1
        if test $size -eq 5464; and not string match -q '*==' -- "$encoded"
            return 1
        end
        printf '%s' "$encoded"
    end

    function __automexia_publish_location_hints
        set -l hint_home "$HOME"
        set -l hint_config ''
        if set -q -x KUBECONFIG
            if not set -q KUBECONFIG[2]
                set hint_config "$KUBECONFIG"
            else if set -q --path KUBECONFIG
                set hint_config (string join ':' -- $KUBECONFIG | string collect --allow-empty)
            else
                set hint_config (string join ' ' -- $KUBECONFIG | string collect --allow-empty)
            end
        end
        if test "$AUTOMEXIA_CONTEXT_PATH_HINTS" = 0; or \
                test (string length -- "$hint_home") -gt 4096; or \
                test (string length -- "$hint_config") -gt 4096
            set hint_home ''; set hint_config ''
        end
        if not set -q __automexia_location_ready; or \
                test "$hint_home" != "$__automexia_location_home"; or \
                test "$hint_config" != "$__automexia_location_config"
            set -g __automexia_location_home "$hint_home"
            set -g __automexia_location_config "$hint_config"
            set -g __automexia_home_encoded (__automexia_hint_encode "$hint_home")
            set -l home_result $status
            set -g __automexia_config_encoded (__automexia_hint_encode "$hint_config")
            set -l config_result $status
            if test $home_result -ne 0; or test $config_result -ne 0
                set -g __automexia_home_encoded ''; set -g __automexia_config_encoded ''
            end
            set -g __automexia_location_ready 1
        end
        printf '\e]1337;SetUserVar=automexia_env_HOME=%s\a' "$__automexia_home_encoded"
        printf '\e]1337;SetUserVar=automexia_env_KUBECONFIG=%s\a' "$__automexia_config_encoded"
    end

    # Publish only bounded public selectors. The Docker endpoint is represented by
    # a presence bit, never by its value or credentials.
    function __automexia_publish_selector_hints
        set -l names DOCKER_CONTEXT DOCKER_HOST_PRESENT AWS_PROFILE AWS_DEFAULT_PROFILE AWS_REGION AWS_DEFAULT_REGION AZURE_CLOUD_NAME CLOUDSDK_ACTIVE_CONFIG_NAME CLOUDSDK_CORE_PROJECT CLOUDSDK_COMPUTE_REGION TF_WORKSPACE AUTOMEXIA_ENV ENVIRONMENT APP_ENV NODE_ENV
        # This runs before every prompt, and a command substitution costs Fish
        # about 70 microseconds. A literal index list and a test on the value
        # before any check or encoding keep the usual pass, where most of these
        # variables are unset, free of substitutions.
        for index in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15
            set -l name $names[$index]
            set -l value ''
            if test "$name" = DOCKER_HOST_PRESENT
                set value 0
                if set -q -x DOCKER_HOST; and test -n "$DOCKER_HOST"
                    set value 1
                end
            else if set -q -x $name
                set -l selected $$name
                if test (count $selected) -eq 1
                    set value "$selected[1]"
                end
            end
            if test -n "$value"
                if test (string length -- "$value") -gt 256; or \
                        string match -rq '[\x00-\x1f\x7f-\x9f]' -- "$value"
                    set value ''
                end
            end
            if not set -q __automexia_selector_ready; or \
                    test "$value" != "$__automexia_selector_values[$index]"
                set -g __automexia_selector_values[$index] "$value"
                set -l encoded ''
                if test -n "$value"
                    set encoded (__automexia_hint_encode "$value")
                    if test $status -ne 0
                        set encoded ''
                    else
                        # Fish counts Unicode scalars above; base64 independently
                        # enforces the receiver's 256-byte UTF-8 selector limit.
                        set -l size (string length -- "$encoded")
                        if test $size -gt 344; or \
                                begin
                                    test $size -eq 344; and \
                                        not string match -q '*==' -- "$encoded"
                                end
                            set encoded ''
                        end
                    end
                end
                set -g __automexia_selector_frames[$index] "$encoded"
            end
            printf '\e]1337;SetUserVar=automexia_env_%s=%s\a' \
                "$name" "$__automexia_selector_frames[$index]"
        end
        set -g __automexia_selector_ready 1
    end

    # Parse one os-release value held in $argv[1] into __automexia_os_value: a
    # bare word, or text in single or double quotes, never evaluated. A value
    # that is too long or malformed becomes empty. Only printable ASCII reaches
    # this function (see __automexia_os_identity), where characters are bytes.
    function __automexia_os_value_parse --argument-names raw
        set -g __automexia_os_value ''
        # The usual value, plain text in double quotes, takes one match. Only
        # printable ASCII reaches here, so the only whitespace to trim is a
        # space; anything else, such as a backslash, goes through the full parse.
        set -l plain (string match -r '^ *"([^"\\\\$`]{0,256})" *$' -- "$raw")
        if set -q plain[2]
            set -g __automexia_os_value "$plain[2]"
            return 0
        end
        set raw (string trim -- "$raw")
        set -l length (string length -- "$raw")
        test $length -gt 1024; and return 0
        set -l quote (string sub -s 1 -l 1 -- "$raw")
        set -l out "$raw"
        if test "$quote" = "'"; or test "$quote" = '"'
            test $length -ge 2; and test (string sub -s $length -l 1 -- "$raw") = "$quote"; or return 0
            set -l inner (string sub -s 2 -l (math "$length - 2") -- "$raw")
            if test "$quote" = "'"
                string match -q "*'*" -- "$inner"; and return 0
                set out "$inner"
            else
                # Every backslash takes the next character with it; only these
                # four characters may be escaped, and any other keeps its slash.
                string match -rq '^(?:[^"\\\\]|\\\\.)*$' -- "$inner"; or return 0
                set out (string replace -ra '\\\\([\\\\"$`])' '$1' -- "$inner")
            end
        else if string match -rq '[ \t\'"\\\\]' -- "$raw"
            return 0
        end
        test (string length -- "$out") -le 256; or return 0
        set -g __automexia_os_value "$out"
    end

    # Read the first line of standard input into __automexia_line.
    function __automexia_read_line
        set -l line ''
        read -l line
        set -g __automexia_line "$line"
    end

    # Read standard input into __automexia_os_data. Fish itself bounds the read
    # to the 65,537 bytes set here (it fails with status 122 beyond them) and
    # keeps bytes that are not valid UTF-8 where a count of characters would
    # drop them. __automexia_os_unusable is set when the read failed or a NUL
    # byte split the input in two, which Fish cannot hold in one string.
    function __automexia_os_read
        set -l fish_read_limit 65537
        set -l data ''
        set -l rest ''
        set -g __automexia_os_data ''
        set -e __automexia_os_unusable
        read -z -l data
        # 0 is a record and 1 an empty input; anything else, such as the 122 of
        # a read past the limit, is not a file this function can use.
        test $status -le 1; or set -g __automexia_os_unusable 1
        set -g __automexia_os_data "$data"
        # A second record can only follow a NUL byte; the end of input is 1.
        read -z -l rest
        test $status -eq 1; or set -g __automexia_os_unusable 1
    end

    # Display name and version of the Linux distribution, read in this shell.
    # This is the contract of shell-integration/posix/automexia-os.sh for the
    # common file, which it replaces together with the `sh`, `dd` and `awk`
    # processes (each costly under WSL) on every new shell. Fish has no
    # byte-level strings, so it answers only for a file made of printable ASCII
    # lines, where characters are bytes, that is well inside the helper's limits
    # (64 KiB and 2048 lines), and reads only NAME, PRETTY_NAME, ID and
    # VERSION_ID, never executing the file. For anything else (other bytes,
    # including bytes that are not valid UTF-8, a NUL, a long file) it returns 1
    # and the caller asks the helper. Sets
    # __automexia_os_name and __automexia_os_version. A path in $argv[1]
    # replaces the system files, as the helper's first argument does.
    function __automexia_os_identity --argument-names file
        set -g __automexia_os_name Linux
        set -g __automexia_os_version ''
        if test -z "$file"
            set file /etc/os-release
            test -e "$file"; or set file /usr/lib/os-release
        end
        test -f "$file"; and test -r "$file"; or return 0
        __automexia_os_read < "$file" 2>/dev/null
        set -q __automexia_os_unusable; and return 1
        set -l data "$__automexia_os_data"
        test (string length -- "$data") -le 60000; or return 1
        string match -rq '[^\x20-\x7e\n]' -- "$data"; and return 1
        test -n "$data"; or return 0
        set -l lines (string split \n -- "$data")
        # A final newline leaves an empty element that is not a record.
        string match -rq '\n$' -- "$data"; and set -e lines[-1]
        test (count $lines) -le 2000; or return 1
        # One match reads every field. A key that appears twice keeps its last
        # line, as a second assignment would, and a field that is never used
        # (PRETTY_NAME and ID only matter when NAME is empty) is never parsed.
        set -l fields (string match -r '^(NAME|PRETTY_NAME|ID|VERSION_ID)=(.*)$' -- $lines)
        set -l raw_name ''
        set -l raw_pretty ''
        set -l raw_id ''
        set -l raw_version ''
        while set -q fields[3]
            switch "$fields[2]"
                case NAME
                    set raw_name "$fields[3]"
                case PRETTY_NAME
                    set raw_pretty "$fields[3]"
                case ID
                    set raw_id "$fields[3]"
                case VERSION_ID
                    set raw_version "$fields[3]"
            end
            set -e fields[1..3]
        end
        __automexia_os_value_parse "$raw_name"
        set -l name "$__automexia_os_value"
        set -l pretty ''
        set -l id ''
        if test -z "$name"
            __automexia_os_value_parse "$raw_pretty"
            set pretty "$__automexia_os_value"
            if test -z "$pretty"
                __automexia_os_value_parse "$raw_id"
                set id "$__automexia_os_value"
            end
        end
        __automexia_os_value_parse "$raw_version"
        set -l release_version "$__automexia_os_value"
        if test -n "$name"
            set -g __automexia_os_name "$name"
        else if test -n "$pretty"
            set -g __automexia_os_name "$pretty"
        else if string match -rq '^[a-z0-9._-]+$' -- "$id"
            set -g __automexia_os_name "$id"
        end
        set -g __automexia_os_version "$release_version"
    end

    # The kernel name, without a process wherever the system publishes it (Linux
    # and WSL do, under /proc). Other systems ask `uname` once, as before, for
    # the identity helper, the alias directory and the completion adapter.
    set -g __automexia_fish_kernel ''
    if test -r /proc/sys/kernel/ostype
        __automexia_read_line < /proc/sys/kernel/ostype 2>/dev/null
        set -g __automexia_fish_kernel "$__automexia_line"
    end
    if test -z "$__automexia_fish_kernel"
        set -g __automexia_fish_kernel (uname -s 2>/dev/null)
    end

    # Fish owns these existing identity fields too. Cache their encoding once, then
    # restore the parent identity after nested Bash/Zsh/WSL sessions on every prompt.
    set -g __automexia_fish_os_name ''
    set -g __automexia_fish_os_version ''
    if test "$__automexia_fish_kernel" = Linux; and __automexia_os_identity "$AUTOMEXIA_OS_RELEASE_FILE"
        set -g __automexia_fish_os_name (__automexia_hint_encode "$__automexia_os_name")
        set -g __automexia_fish_os_version (__automexia_hint_encode "$__automexia_os_version")
    else
        set -l automexia_identity_dir (status dirname)
        set -l automexia_os_helper "$automexia_identity_dir/../posix/automexia-os.sh"
        if not test -f "$automexia_os_helper"
            set automexia_os_helper "$automexia_identity_dir/automexia-os.sh"
        end
        if test -f "$automexia_os_helper"; and test -r "$automexia_os_helper"
            # Naming the kernel saves the helper a `uname` process.
            set -l identity
            if test "$__automexia_fish_kernel" = Linux
                set identity (command sh "$automexia_os_helper" '' Linux 2>/dev/null)
            else
                set identity (command sh "$automexia_os_helper" 2>/dev/null)
            end
            if test (count $identity) -ge 1
                set -g __automexia_fish_os_name (__automexia_hint_encode "$identity[1]")
            end
            if test (count $identity) -ge 2
                set -g __automexia_fish_os_version (__automexia_hint_encode "$identity[2]")
            end
        end
    end
    set -g __automexia_fish_distro (__automexia_hint_encode "$WSL_DISTRO_NAME")
    set -g __automexia_fish_user (__automexia_hint_encode "$USER")
    set -g __automexia_fish_shell (__automexia_hint_encode (status fish-path))

    # A directory name is attacker-controlled: a cloned repository or an
    # unpacked archive can contain one with an ESC or BEL byte, which would end
    # an OSC sequence early and let the rest run as terminal output. Print the
    # path percent-encoded for OSC 7: every byte RFC 3986 does not keep
    # literal becomes %XX, `/` stays, so `;`, `?`, `#` and `%` cannot truncate
    # or misread it either.
    function __automexia_osc7_path --argument-names value
        if string escape --style=url -- "$value" 2>/dev/null
            return 0
        end
        # A Fish without URL escaping can still report a path that needs none.
        string match -rq '^[A-Za-z0-9/._~:-]+$' -- "$value"; and printf '%s' "$value"
    end

    function __automexia_fish_prompt --on-event fish_prompt
        printf '\e]1337;SetUserVar=automexia_env_pending=MQ==\a'
        printf '\e]1337;SetUserVar=automexia_distro=%s\a' "$__automexia_fish_distro"
        printf '\e]1337;SetUserVar=automexia_shell_user=%s\a' "$__automexia_fish_user"
        printf '\e]1337;SetUserVar=automexia_shell_path=%s\a' "$__automexia_fish_shell"
        printf '\e]1337;SetUserVar=automexia_os_name=%s\a' "$__automexia_fish_os_name"
        printf '\e]1337;SetUserVar=automexia_os_version=%s\a' "$__automexia_fish_os_version"
        __automexia_publish_location_hints
        __automexia_publish_selector_hints
        printf '\e]1337;SetUserVar=automexia_shell=MQ==\a'
        printf '\e]1337;SetUserVar=automexia_shell_name=ZmlzaA==\a'
        printf '\e]1337;SetUserVar=automexia_env_pending=MA==\a'
        set -g __automexia_fish_prompt_generation \
            (math --scale 0 "$__automexia_fish_prompt_generation + 1")
        set -l encoded_path (__automexia_osc7_path "$PWD")
        if test -n "$encoded_path"
            printf '\e]7;file://localhost%s\a' "$encoded_path"
        end
        # Reserve one terminal-owned blank row before Fish paints its native
        # prompt. Keep Fish in charge of prompt text, editing, and redisplay.
        printf '\e]1337;SetUserVar=automexia_prompt_active=MQ==\a'
        printf '\e]133;A;aid=%s\a \n' "$__automexia_fish_prompt_generation"
        printf '\e]133;P;k=c;aid=%s\a' "$__automexia_fish_prompt_generation"
        # Fish owns all prompt text and its native highlighter. Mark the boundary
        # after our spacer so screen-clear recovery retains only that context.
        printf '\e]133;B\a'
    end

    function __automexia_fish_preexec --on-event fish_preexec
        printf '\e]1337;SetUserVar=automexia_prompt_active=MA==\a'
        printf '\e]133;C\a'
    end

    function __automexia_fish_finish --argument-names status_code
        printf '\e]133;D;%s\a' "$status_code"
    end

    function __automexia_fish_postexec --on-event fish_postexec
        # Event arguments contain the expanded command line, not the exit code.
        # Capture $status before any Fish builtin can overwrite it.
        set -l status_code $status
        __automexia_fish_finish "$status_code"
    end

    # Fish 4.8+ publishes syntax failures separately. Older supported Fish versions
    # accept the named handler and simply never emit the event.
    function __automexia_fish_posterror --on-event fish_posterror
        set -l status_code $status
        __automexia_fish_finish "$status_code"
    end

    set -l integration_dir (status dirname)
    set -l completion_adapter "$integration_dir/automexia-completion.fish"
    if not test -r "$completion_adapter"
        set completion_adapter "$integration_dir/../completion/fish/automexia-completion.fish"
    end
    test -r "$completion_adapter"; and source "$completion_adapter"
    # CP3.1 persistent aliases consume one private immutable generation. Fish
    # abbreviations/functions are fingerprinted so explicit reload is exact.
    if not set -q __automexia_alias_loader_initialized
        set -g __automexia_alias_loader_initialized 1
        if set -q AUTOMEXIA_CONFIG_HOME; and test -n "$AUTOMEXIA_CONFIG_HOME"
            set -g __automexia_alias_config_root "$AUTOMEXIA_CONFIG_HOME"
        else if test "$__automexia_fish_kernel" = Darwin
            set -g __automexia_alias_config_root "$HOME/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal"
        else if set -q XDG_CONFIG_HOME; and test -n "$XDG_CONFIG_HOME"
            set -g __automexia_alias_config_root "$XDG_CONFIG_HOME/automexia"
        else
            set -g __automexia_alias_config_root "$HOME/.config/automexia"
        end
        set -g __automexia_alias_root "$__automexia_alias_config_root/generated/aliases"
        set -g __automexia_alias_state uninitialized
        set -g __automexia_alias_reason
        set -g __automexia_alias_generation
        set -g __automexia_alias_loaded_path
        set -g __automexia_alias_record_kinds
        set -g __automexia_alias_record_names
        set -g __automexia_alias_record_definitions
        set -g __automexia_alias_collisions

        function __automexia_alias_hash_stream
            set -l output
            # Match external execution without autoloading shell functions.
            if command --query sha256sum
                set output (command sha256sum); or return 1
                string match -rg '^([0-9a-f]{64})[ \t]' -- "$output"
            else if command --query shasum
                set output (command shasum -a 256); or return 1
                string match -rg '^([0-9a-f]{64})[ \t]' -- "$output"
            else if command --query openssl
                set output (command openssl dgst -sha256); or return 1
                string match -rg ' ([0-9a-f]{64})$' -- "$output"
            else
                return 127
            end
        end

        function __automexia_alias_hash_file --argument-names file
            set -l output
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

        function __automexia_alias_stat_metadata
            set -g __automexia_alias_stat_reply
            set -g __automexia_alias_stat_reply (command stat -c '%a|%s' -- $argv 2>/dev/null)
            or set -g __automexia_alias_stat_reply (command stat -f '%Lp|%z' $argv 2>/dev/null)
            or return 1
            test (count $__automexia_alias_stat_reply) -eq (count $argv)
        end

        function __automexia_alias_verify_active_entries --argument-names pointer directory manifest shell_directory artifact
            set -l generated "$__automexia_alias_config_root/generated"
            set -l generations "$__automexia_alias_root/generations"
            for candidate in "$generated" "$__automexia_alias_root" "$generations" \
                    "$directory" "$shell_directory"
                test -d "$candidate"; and not test -L "$candidate"; or return 1
            end
            for candidate in "$pointer" "$manifest" "$artifact"
                test -f "$candidate"; and not test -L "$candidate"; or return 1
            end
            __automexia_alias_stat_metadata "$generated" "$__automexia_alias_root" \
                "$generations" "$pointer" "$directory" "$shell_directory" \
                "$manifest" "$artifact"; or return 1
            set -l verified $__automexia_alias_stat_reply
            test (count $verified) -eq 8; or return 1
            # Reject any invalid row in one builtin pass. Re-splitting eight
            # records and checking each field separately dominates small reloads.
            string match -rvq '^[0-7]{1,2}00\|[0-9]+$' -- $verified; and return 1
            set -l pointer_fields (string split '|' -- "$verified[4]")
            set -l manifest_fields (string split '|' -- "$verified[7]")
            set -l artifact_fields (string split '|' -- "$verified[8]")
            test "$pointer_fields[2]" -le 80; and \
                test "$manifest_fields[2]" -le 65536; and \
                test "$artifact_fields[2]" -le 1114112; or return 1
            # Check byte ceilings before hashing; launch one exact command for
            # both files and parse its result with Fish builtins.
            set -l hashes
            set -l pattern '^([0-9a-f]{64})[ \t]'
            if command --query sha256sum
                set hashes (command sha256sum -- "$manifest" "$artifact"); or return 1
            else if command --query shasum
                set hashes (command shasum -a 256 -- "$manifest" "$artifact"); or return 1
            else if command --query openssl
                set hashes (command openssl dgst -sha256 "$manifest" "$artifact"); or return 1
                set pattern ' ([0-9a-f]{64})$'
            else
                return 127
            end
            test (count $hashes) -eq 2; or return 1
            set -g __automexia_alias_hash_pair_reply
            for hash in $hashes
                set -l digest (string match -rg "$pattern" -- "$hash"); or return 1
                set -ga __automexia_alias_hash_pair_reply "$digest"
            end
        end
        function __automexia_alias_private_root_entries --argument-names pointer
            set -l generated "$__automexia_alias_config_root/generated"
            set -l generations "$__automexia_alias_root/generations"
            for directory in "$generated" "$__automexia_alias_root" "$generations"
                test -d "$directory"; and not test -L "$directory"; or return 1
            end
            test -f "$pointer"; and not test -L "$pointer"; or return 1
            __automexia_alias_stat_metadata "$generated" "$__automexia_alias_root" \
                "$generations" "$pointer"; or return 1
            for index in 1 2 3
                set -l fields (string split '|' -- "$__automexia_alias_stat_reply[$index]")
                test (count $fields) -eq 2; and \
                    string match -qr '^[0-7]{3,4}$' -- "$fields[1]"; and \
                    test (string sub -s -2 -- "$fields[1]") = 00; or return 1
            end
            set -l pointer_fields (string split '|' -- "$__automexia_alias_stat_reply[4]")
            test (count $pointer_fields) -eq 2; and \
                string match -qr '^[0-7]{3,4}$' -- "$pointer_fields[1]"; and \
                test (string sub -s -2 -- "$pointer_fields[1]") = 00; and \
                string match -qr '^[0-9]+$' -- "$pointer_fields[2]"; and \
                test "$pointer_fields[2]" -le 80
        end

        function __automexia_alias_definition_text --argument-names kind name
            switch "$kind"
                case A
                    abbr --show "$name" 2>/dev/null | string collect
                case F
                    functions "$name" 2>/dev/null | string collect
                case '*'
                    return 1
            end
        end

        function __automexia_alias_owned_public --argument-names requested
            set -l index (contains -i -- "$requested" $__automexia_alias_record_names)
            test -n "$index"; or return 1
            set -l actual (__automexia_alias_definition_text \
                "$__automexia_alias_record_kinds[$index]" "$requested")
            test -n "$actual"; and \
                test "$actual" = "$__automexia_alias_record_definitions[$index]"
        end

        function __automexia_alias_consent --argument-names requested
            set -g __automexia_alias_consent_reply
            for entry in (string split ',' -- "$__automexia_alias_candidate_overrides")
                set -l parts (string split ':' -- "$entry")
                if test (count $parts) -eq 2; and test "$parts[1]" = "$requested"; and \
                        string match -qr '^[0-9a-f]{64}$' -- "$parts[2]"
                    set -g __automexia_alias_consent_reply "$parts[2]"
                    return 0
                end
            end
            return 1
        end

        function __automexia_alias_runtime_fingerprint --argument-names requested
            set -l kind (type -t "$requested" 2>/dev/null)
            switch "$kind"
                case file
                    set -l path (type -p "$requested" 2>/dev/null)
                    test -f "$path"; and not test -L "$path"; or return 1
                    __automexia_alias_hash_file "$path"
                case builtin
                    printf '%s' "fish|Builtin|$requested|shell-builtin" |
                        __automexia_alias_hash_stream
                case '*'
                    return 1
            end
        end

        function __automexia_alias_prepare
            set -g __automexia_alias_reason
            set -g __automexia_alias_collisions
            set -g __automexia_alias_candidate_generation
            set -g __automexia_alias_candidate_path
            set -g __automexia_alias_candidate_names
            set -g __automexia_alias_candidate_overrides

            string match -qr '^/' -- "$__automexia_alias_config_root"; and \
                test (string length -- "$__automexia_alias_config_root") -le 4096
            or begin
                set -g __automexia_alias_state unsafe-path
                set -g __automexia_alias_reason config-root
                return 1
            end
            set -l pointer "$__automexia_alias_root/current"
            test -f "$pointer"; and not test -L "$pointer"
            or begin
                set -g __automexia_alias_state uninitialized
                set -g __automexia_alias_reason current
                return 1
            end
            set -l candidate_generation
            set -l extra_pointer_data
            set -l pointer_read_ok 1
            begin
                read -f -n 81 candidate_generation; or set pointer_read_ok 0
                read -f -n 1 extra_pointer_data; and set pointer_read_ok 0
            end <"$pointer"
            if test $pointer_read_ok -ne 1
                set -g __automexia_alias_state tampered
                set -g __automexia_alias_reason current-lines
                return 1
            end
            set -g __automexia_alias_candidate_generation "$candidate_generation"
            if test "$__automexia_alias_candidate_generation" = disabled
                __automexia_alias_private_root_entries "$pointer"
                or begin
                    set -g __automexia_alias_state unsafe-permissions
                    set -g __automexia_alias_reason current
                    return 1
                end
                set -g __automexia_alias_state disabled
                return 1
            end
            string match -qr '^[0-9a-f]{64}$' -- "$__automexia_alias_candidate_generation"
            or begin
                set -g __automexia_alias_state tampered
                set -g __automexia_alias_reason current-format
                return 1
            end

            set -g __automexia_alias_candidate_directory "$__automexia_alias_root/generations/$__automexia_alias_candidate_generation"
            set -l manifest "$__automexia_alias_candidate_directory/generation.manifest"
            set -g __automexia_alias_candidate_shell_directory "$__automexia_alias_candidate_directory/fish"
            set -g __automexia_alias_candidate_path "$__automexia_alias_candidate_shell_directory/automexia-aliases.fish"
            __automexia_alias_verify_active_entries "$pointer" \
                "$__automexia_alias_candidate_directory" "$manifest" \
                "$__automexia_alias_candidate_shell_directory" \
                "$__automexia_alias_candidate_path"
            or begin
                set -g __automexia_alias_state tampered
                set -g __automexia_alias_reason generation-directory
                return 1
            end
            # Read one bounded buffer. Canonical manifests contain ASCII records
            # with a final LF; compare the byte count to detect a consumed NUL.
            set -l manifest_contents
            set -l fish_read_limit 65537
            read -z manifest_contents <"$manifest"
            set -l manifest_metadata (string split '|' -- "$__automexia_alias_stat_reply[7]")
            if not string match -qr '^[\x20-\x7e\n]+\n$' -- "$manifest_contents"; or \
                    test (string length -- "$manifest_contents") -ne "$manifest_metadata[2]"
                set -g __automexia_alias_state tampered
                set -g __automexia_alias_reason manifest-file
                return 1
            end
            set -l manifest_lines (string split \n -- "$manifest_contents")
            set -e manifest_lines[-1]
            if test (count $manifest_lines) -ne 10; or \
                    test "$manifest_lines[1]" != automexia-alias-generation-v1; or \
                    test "$manifest_lines[2]" != schema=1; or \
                    not string match -qr '^source-revision=(0|[1-9][0-9]*)$' -- "$manifest_lines[3]"; or \
                    not string match -qr '^source-digest=[0-9a-f]{64}$' -- "$manifest_lines[4]"; or \
                    test "$manifest_lines[5]" != generator=automexia-devops/0.4.0; or \
                    not string match -q 'shell=powershell|*' -- "$manifest_lines[6]"; or \
                    not string match -q 'shell=bash|*' -- "$manifest_lines[7]"; or \
                    not string match -q 'shell=zsh|*' -- "$manifest_lines[8]"; or \
                    not string match -q 'shell=fish|*' -- "$manifest_lines[9]"; or \
                    not string match -q 'shell=cmd|*' -- "$manifest_lines[10]"
                set -g __automexia_alias_state tampered
                set -g __automexia_alias_reason manifest-header
                return 1
            end
            set -l fields (string split '|' -- "$manifest_lines[9]")
            if test (count $fields) -ne 8; or \
                    test "$fields[1]" != shell=fish; or \
                    test "$fields[2]" != automexia-aliases.fish; or \
                    not string match -qr '^[0-9a-f]{64}$' -- "$fields[3]"; or \
                    not string match -qr '^[0-9a-f]{64}$' -- "$fields[4]"; or \
                    not string match -qr '^[0-9]+$' -- "$fields[5]"; or \
                    not string match -qr '^[0-9]+$' -- "$fields[6]"
                set -g __automexia_alias_state tampered
                set -g __automexia_alias_reason manifest-shell
                return 1
            end
            set -g __automexia_alias_candidate_names "$fields[7]"
            set -g __automexia_alias_candidate_overrides "$fields[8]"

            if test "$__automexia_alias_hash_pair_reply[1]" != "$__automexia_alias_candidate_generation"
                set -g __automexia_alias_state tampered
                set -g __automexia_alias_reason manifest-digest
                return 1
            end
            if test "$__automexia_alias_hash_pair_reply[2]" != "$fields[3]"
                set -g __automexia_alias_state tampered
                set -g __automexia_alias_reason artifact-digest
                return 1
            end

            set -l names
            test -z "$__automexia_alias_candidate_names"; or \
                set names (string split ',' -- "$__automexia_alias_candidate_names")
            test (count $names) -eq "$fields[5]"
            or begin
                set -g __automexia_alias_state tampered
                set -g __automexia_alias_reason binding-count
                return 1
            end
            for name in $names
                string match -qr '^[a-z][a-z0-9-]{1,31}$' -- "$name"
                or begin
                    set -g __automexia_alias_state tampered
                    set -g __automexia_alias_reason alias-name
                    return 1
                end
                if not __automexia_alias_owned_public "$name"; and type -q "$name"
                    if not __automexia_alias_consent "$name"
                        set -a __automexia_alias_collisions "$name"
                        continue
                    end
                    set actual (__automexia_alias_runtime_fingerprint "$name")
                    if test -z "$actual"; or test "$actual" != "$__automexia_alias_consent_reply"
                        set -a __automexia_alias_collisions "$name"
                    end
                end
            end
            if test (count $__automexia_alias_collisions) -ne 0
                set -g __automexia_alias_state collision
                set -g __automexia_alias_reason native-wins
                return 1
            end
            return 0
        end

        function __automexia_alias_activate_candidate
            source "$__automexia_alias_candidate_path"; or return 1
            set -g __automexia_alias_record_kinds
            set -g __automexia_alias_record_names
            set -g __automexia_alias_record_definitions
            set -l names
            test -z "$__automexia_alias_candidate_names"; or \
                set names (string split ',' -- "$__automexia_alias_candidate_names")
            for name in $names
                set -l kind
                if abbr --query "$name"
                    set kind A
                else if functions --query "$name"
                    set kind F
                else
                    return 1
                end
                set -l definition (__automexia_alias_definition_text "$kind" "$name")
                test -n "$definition"; or return 1
                set -a __automexia_alias_record_kinds "$kind"
                set -a __automexia_alias_record_names "$name"
                set -a __automexia_alias_record_definitions "$definition"
            end
            set -g __automexia_alias_generation "$__automexia_alias_candidate_generation"
            set -g __automexia_alias_loaded_path "$__automexia_alias_candidate_path"
            set -g __automexia_alias_state ready
            set -g __automexia_alias_reason
        end

        function automexia_aliases_reload
            set -l old_generation "$__automexia_alias_generation"
            set -l old_path "$__automexia_alias_loaded_path"
            set -l old_kinds $__automexia_alias_record_kinds
            set -l old_names $__automexia_alias_record_names
            set -l old_definitions $__automexia_alias_record_definitions
            if not __automexia_alias_prepare
                test -z "$old_generation"; or \
                    set -g __automexia_alias_reason "reload-$__automexia_alias_state-lkg"
                return 1
            end
            if test "$__automexia_alias_candidate_generation" = "$old_generation"
                set -g __automexia_alias_state ready
                return 0
            end
            set -l record_index 1
            for name in $old_names
                set -l actual (__automexia_alias_definition_text \
                    "$old_kinds[$record_index]" "$name")
                if test -z "$actual"; or test "$actual" != "$old_definitions[$record_index]"
                    set -g __automexia_alias_state reload-conflict
                    set -g __automexia_alias_reason definition-changed
                    return 1
                end
                set record_index (math $record_index + 1)
            end
            set record_index 1
            for name in $old_names
                switch "$old_kinds[$record_index]"
                    case A
                        abbr --erase "$name"
                    case F
                        functions --erase "$name"
                end
                set record_index (math $record_index + 1)
            end
            __automexia_alias_activate_candidate; and return 0

            if test -n "$old_path"; and test -f "$old_path"; and not test -L "$old_path"
                source "$old_path"
            end
            set -g __automexia_alias_generation "$old_generation"
            set -g __automexia_alias_loaded_path "$old_path"
            set -g __automexia_alias_record_kinds $old_kinds
            set -g __automexia_alias_record_names $old_names
            set -g __automexia_alias_record_definitions $old_definitions
            set -g __automexia_alias_state reload-failed-lkg
            set -g __automexia_alias_reason activation
            return 1
        end

        function automexia_aliases_health
            set -l generation none
            set -l collisions none
            set -l reason none
            test -z "$__automexia_alias_generation"; or set generation "$__automexia_alias_generation"
            test (count $__automexia_alias_collisions) -eq 0; or \
                set collisions (string join , $__automexia_alias_collisions)
            test -z "$__automexia_alias_reason"; or set reason "$__automexia_alias_reason"
            printf 'state=%s generation=%s collisions=%s reason=%s\n' \
                "$__automexia_alias_state" "$generation" "$collisions" "$reason"
        end

        if __automexia_alias_prepare
            __automexia_alias_activate_candidate
            or begin
                set -g __automexia_alias_state activation-failed
                set -g __automexia_alias_reason source
            end
        end
    end
end

__automexia_initialize
functions --erase __automexia_initialize
