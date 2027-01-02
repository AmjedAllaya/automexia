# Automexia CP1 Zsh completion adapter. It never invokes compinit and native
# `_comps` registrations remain authoritative.
[[ ${AUTOMEXIA_COMPLETION_ADAPTER_ZSH_LOADED:-0} == 1 ]] && return 0
typeset -g AUTOMEXIA_COMPLETION_ADAPTER_ZSH_LOADED=1
if [[ -n ${AUTOMEXIA_CONFIG_HOME:-} ]]; then
  typeset -g __automexia_completion_config_root=$AUTOMEXIA_CONFIG_HOME
elif [[ ${OSTYPE:-} == darwin* ]]; then
  typeset -g __automexia_completion_config_root="$HOME/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal"
else
  typeset -g __automexia_completion_config_root=${XDG_CONFIG_HOME:-$HOME/.config}/automexia
fi
typeset -g __automexia_completion_root=$__automexia_completion_config_root/generated/completion
typeset -g __automexia_completion_collisions=''
typeset -g __automexia_completion_loaded=''

__automexia_completion_directory_safe() {
  [[ $__automexia_completion_config_root == /* ]] || return 1
  [[ ${#__automexia_completion_config_root} -le 4096 ]] || return 1
  local generated_dir=${__automexia_completion_root:h}
  local config_dir=${generated_dir:h}
  local shell_dir="$__automexia_completion_root/zsh"
  local directory
  for directory in "$config_dir" "$generated_dir" "$__automexia_completion_root" "$shell_dir"; do
    [[ ! -h $directory && ( ! -e $directory || -d $directory ) ]] || return 1
  done
}

typeset -g __automexia_completion_path_safe=0
__automexia_completion_directory_safe && __automexia_completion_path_safe=1

__automexia_completion_hash() {
  local file=$1 output
  if (( $+commands[sha256sum] )); then
    output=$(command sha256sum -- "$file") || return 1
    REPLY=${output%% *}
  elif (( $+commands[shasum] )); then
    output=$(command shasum -a 256 -- "$file") || return 1
    REPLY=${output%% *}
  elif (( $+commands[openssl] )); then
    output=$(command openssl dgst -sha256 "$file") || return 1
    REPLY=${output##* }
  else
    return 127
  fi
}

__automexia_load_completion() {
  local target=$1 file expected alternate actual digest digest_count REPLY
  local -a sizes
  file="$__automexia_completion_root/zsh/$target.zsh"
  [[ -f $file && ! -h $file && -f $file.sha256 && ! -h $file.sha256 ]] || return 0
  if (( ${+_comps[$target]} )); then
    __automexia_completion_collisions="${__automexia_completion_collisions}${__automexia_completion_collisions:+,}$target"
    return 0
  fi
  (( $+functions[compdef] )) || return 0
  zmodload zsh/stat 2>/dev/null || return 0
  zstat -A sizes +size -- "$file" "$file.sha256" 2>/dev/null || return 0
  (( ${#sizes} == 2 && sizes[1] <= 1114112 && sizes[2] <= 192 )) || return 0
  expected=''
  alternate=''
  digest_count=0
  while IFS= read -r digest; do
    ((digest_count += 1))
    ((digest_count <= 2)) || return 0
    [[ $digest =~ '^[0-9a-f]{64}$' ]] || return 0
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
  source "$file"
  __automexia_completion_loaded="${__automexia_completion_loaded}${__automexia_completion_loaded:+,}$target"
}

# Tab after `amx connect`: names, lists, tags and options, as `amx` itself knows
# them, with the server used last first. Anything else is left to Zsh.
__automexia_complete_amx() {
  local -a typed answers
  if [[ ${words[2]-} == connect ]] && (( CURRENT > 2 )); then
    typed=("${(@Q)words[3,CURRENT-1]}" "${(Q)PREFIX}")
    answers=("${(@f)$(\amx connect list --complete "${(@)typed/#/=}" </dev/null 2>/dev/null)}")
    answers=("${(@)answers:#}")
    (( ! ${#answers} )) || { compadd -U -V servers -a answers; return }
  fi
  (( ! $+functions[_default] )) || _default
}

automexia_completion_health() {
  local state=enabled
  if [[ $__automexia_completion_path_safe != 1 ]]; then
    state=unsafe-path/native-fallback
  elif [[ ${AUTOMEXIA_COMPLETION_DISABLED:-0} == 1 || -f $__automexia_completion_root/.disabled ]]; then
    state=disabled
  fi
  print -r -- "shell=zsh" "version=$ZSH_VERSION" "state=$state" \
    "loaded=${__automexia_completion_loaded:-none}" \
    "collisions=${__automexia_completion_collisions:-none}"
}

if [[ $__automexia_completion_path_safe == 1 && ${AUTOMEXIA_COMPLETION_DISABLED:-0} != 1 && ! -f $__automexia_completion_root/.disabled ]]; then
  for __automexia_completion_target in docker kubectl oc helm; do
    __automexia_load_completion "$__automexia_completion_target"
  done
  unset __automexia_completion_target
  (( ${+_comps[amx]} || ! $+functions[compdef] )) || compdef __automexia_complete_amx amx
fi
