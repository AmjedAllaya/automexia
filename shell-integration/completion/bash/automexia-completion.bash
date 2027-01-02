# Automexia CP1 Bash completion adapter. Native definitions always win.
[[ ${AUTOMEXIA_COMPLETION_ADAPTER_BASH_LOADED:-0} == 1 ]] && return 0
AUTOMEXIA_COMPLETION_ADAPTER_BASH_LOADED=1

if [[ -n ${AUTOMEXIA_CONFIG_HOME:-} ]]; then
  __automexia_completion_config_root=$AUTOMEXIA_CONFIG_HOME
elif [[ ${OSTYPE:-} == darwin* ]]; then
  __automexia_completion_config_root="$HOME/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal"
else
  __automexia_completion_config_root=${XDG_CONFIG_HOME:-$HOME/.config}/automexia
fi
__automexia_completion_root=$__automexia_completion_config_root/generated/completion
__automexia_completion_collisions=''
__automexia_completion_loaded=''

__automexia_completion_directory_safe() {
  local generated_dir config_dir shell_dir directory
  [[ $__automexia_completion_config_root == /* ]] || return 1
  [[ ${#__automexia_completion_config_root} -le 4096 ]] || return 1
  generated_dir=${__automexia_completion_root%/*}
  config_dir=${generated_dir%/*}
  shell_dir="$__automexia_completion_root/bash"
  for directory in "$config_dir" "$generated_dir" "$__automexia_completion_root" "$shell_dir"; do
    [[ ! -L $directory && ( ! -e $directory || -d $directory ) ]] || return 1
  done
}

__automexia_completion_path_safe=0
__automexia_completion_directory_safe && __automexia_completion_path_safe=1

__automexia_completion_hash() {
  local file=$1 output
  if command -v sha256sum >/dev/null 2>&1; then
    output=$(exec sha256sum -- "$file") || return 1
    REPLY=${output%% *}
  elif command -v shasum >/dev/null 2>&1; then
    output=$(exec shasum -a 256 -- "$file") || return 1
    REPLY=${output%% *}
  elif command -v openssl >/dev/null 2>&1; then
    output=$(exec openssl dgst -sha256 "$file") || return 1
    REPLY=${output##* }
  else
    return 127
  fi
}

__automexia_load_completion() {
  local target=$1 file expected alternate actual digest digest_count sizes first second extra REPLY
  file="$__automexia_completion_root/bash/$target.bash"
  [[ -f $file && ! -L $file && -f $file.sha256 && ! -L $file.sha256 ]] || return 0
  if complete -p "$target" >/dev/null 2>&1; then
    __automexia_completion_collisions="${__automexia_completion_collisions}${__automexia_completion_collisions:+,}$target"
    return 0
  fi
  sizes=$(exec stat -c '%s' -- "$file" "$file.sha256" 2>/dev/null) ||
    sizes=$(exec stat -f '%z' "$file" "$file.sha256" 2>/dev/null) || return 0
  first=${sizes%%$'\n'*} second=${sizes#*$'\n'}
  [[ $sizes == *$'\n'* && $first =~ ^[0-9]{1,7}$ && $second =~ ^[0-9]{1,3}$ ]] || return 0
  (( 10#$first <= 1114112 && 10#$second <= 192 )) || return 0
  expected=''
  alternate=''
  digest_count=0
  while IFS= read -r digest; do
    ((digest_count += 1))
    ((digest_count <= 2)) || return 0
    [[ $digest =~ ^[0-9a-f]{64}$ ]] || return 0
    if ((digest_count == 1)); then
      expected=$digest
    else
      alternate=$digest
    fi
  done <"$file.sha256"
  ((digest_count >= 1)) || return 0
  __automexia_completion_hash "$file" || return 0
  actual=$REPLY
  [[ $actual == "$expected" || $actual == "$alternate" ]] || return 0
  # shellcheck disable=SC1090 # The exact, user-private, digest-verified path is intentional.
  . "$file"
  __automexia_completion_loaded="${__automexia_completion_loaded}${__automexia_completion_loaded:+,}$target"
}

# Tab after `amx connect`: names, lists, tags and options, as `amx` itself knows
# them. Readline also splits at the `:` of `tag:web` and replaces only its own
# part, $2, so what stands before that is taken off every answer.
__automexia_complete_amx() {
  local line=${COMP_LINE:0:COMP_POINT} word kept='' answer
  local -a words
  COMPREPLY=()
  IFS=$' \t\n' read -r -a words <<<"$line"
  [[ $line != *[[:space:]] ]] || words+=('')
  ((${#words[@]} > 2)) && [[ ${words[1]} == connect ]] || return 0
  word=${words[${#words[@]} - 1]}
  [[ $word != *"$2" ]] || kept=${word%"$2"}
  words=("${words[@]:2}")
  while IFS= read -r answer; do
    [[ $answer == "$kept"* ]] || continue
    answer=${answer#"$kept"}
    [[ $answer != *[![:alnum:]_.,:@%+/-]* ]] || printf -v answer %q "$answer"
    COMPREPLY+=("$answer")
  done < <(\amx connect list --complete "${words[@]/#/=}" </dev/null 2>/dev/null)
  # The server used last comes first, where Bash can keep the order.
  ((${#COMPREPLY[@]} == 0)) || compopt -o nosort 2>/dev/null || :
  return 0
}

automexia_completion_health() {
  local state=enabled
  if [[ $__automexia_completion_path_safe != 1 ]]; then
    state=unsafe-path/native-fallback
  elif [[ ${AUTOMEXIA_COMPLETION_DISABLED:-0} == 1 || -f $__automexia_completion_root/.disabled ]]; then
    state=disabled
  fi
  printf 'shell=bash\nversion=%s\nstate=%s\nloaded=%s\ncollisions=%s\n' \
    "$BASH_VERSION" \
    "$state" \
    "${__automexia_completion_loaded:-none}" \
    "${__automexia_completion_collisions:-none}"
}

if [[ $__automexia_completion_path_safe == 1 && ${AUTOMEXIA_COMPLETION_DISABLED:-0} != 1 && ! -f $__automexia_completion_root/.disabled ]]; then
  for __automexia_completion_target in docker kubectl oc helm; do
    __automexia_load_completion "$__automexia_completion_target"
  done
  unset __automexia_completion_target
  complete -p amx >/dev/null 2>&1 ||
    complete -o bashdefault -o default -F __automexia_complete_amx amx
fi
