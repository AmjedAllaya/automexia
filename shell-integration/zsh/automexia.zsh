# Automexia Zsh/macOS/WSL shell integration. Metadata, prompt styling, and an
# optional icon-aware directory-listing experience.
[[ ${AUTOMEXIA_SHELL_INTEGRATION:-} == 0 ]] && return 0
case "${TERM_PROGRAM:-}|${AUTOMEXIA_SHELL_INTEGRATION:-}|${WSLENV:-}" in
  Automexia*|*'|1|'*|*'AUTOMEXIA_SHELL_INTEGRATION/u'*) ;;
  *) return 0 ;;
esac

[[ -n ${AUTOMEXIA_ZSH_INTEGRATION_LOADED:-} ]] && return 0
typeset -g AUTOMEXIA_ZSH_INTEGRATION_LOADED=1

export COLORTERM=truecolor
export TERM_PROGRAM=Automexia
export AUTOMEXIA_SHELL_INTEGRATION=1
if [[ ${AUTOMEXIA_AMX:-1} != 0 ]] && ! (( ${+aliases[amx]} || ${+functions[amx]} )); then
  function amx {
    # Only the shell can change its own directory. `amx cd <place>` asks the
    # helper for the folder, then enters it here; listing, --print and every
    # other shape go to the helper unchanged.
    if [[ ${1:-} == cd && $# -eq 2 && $2 != -* ]]; then
      local destination
      destination=$(amx cd --print "$2") || return $?
      builtin cd -- "$destination" || return $?
      return 0
    fi
    local binary
    if binary=$(builtin whence -p amx 2>/dev/null); then
      command "$binary" "$@"
      return $?
    fi
    binary=${AUTOMEXIA_CLI:-}
    [[ -n $binary ]] || binary=$(builtin whence -p automexia 2>/dev/null)
    if [[ -z $binary || ! -x $binary ]]; then
      print -u2 -r -- 'amx: Automexia command unavailable; reopen a current Automexia session.'
      return 127
    fi
    if [[ $binary == *.exe && -n ${WSL_DISTRO_NAME:-} ]]; then
      command "$binary" --amx-wsl-distribution "$WSL_DISTRO_NAME" --amx-wsl-cwd "$PWD" --amx-wsl-path "$PATH" --amx-wsl-home "$HOME" "$@"
    else
      command "$binary" "$@"
    fi
  }
fi
# Keep `ssh` usable: this pane's TERM is xterm-automexia, which most hosts do not
# know. The helper makes the system client send a terminal type every host knows
# and does nothing else; it never changes your ssh configuration. A user alias or
# function wins, and AUTOMEXIA_SSH=0 before loading disables the helper.
if [[ ${AUTOMEXIA_SSH:-1} != 0 ]] && ! (( ${+aliases[ssh]} || ${+functions[ssh]} )); then
  function ssh {
    # A Windows executable reached from WSL cannot carry input and resizing
    # across its process bridge, and WSL panes carry no private terminal type.
    local binary=${AUTOMEXIA_CLI:-}
    if [[ -n $binary && $binary != *.exe && -x $binary ]]; then
      command "$binary" +ssh --integration terminal -- "$@"
    else
      command ssh "$@"
    fi
  }
fi
typeset -gi __automexia_prompt_generation=${__automexia_prompt_generation:-0}
typeset -gi __automexia_prompt_is_active=0
# The keep-shell-prompt setting: leave the person's own PROMPT in place and only
# add the command marks around it.
typeset -g __automexia_keep_prompt=
[[ ${AUTOMEXIA_KEEP_PROMPT:-} != 1 ]] || __automexia_keep_prompt=1

autoload -Uz add-zsh-hook

# SetUserVar values are base64-encoded by Zsh itself: a base64|tr pipeline per
# value cost tens of milliseconds of process startup each under WSL, on every
# new shell. Store the RFC 4648 base64 of the bytes of $1 in REPLY.
__automexia_base64() {
  emulate -L zsh
  # Count and index bytes, not characters, so UTF-8 encodes like base64(1).
  setopt no_multibyte
  local alphabet='ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
  local value=$1 encoded='' byte
  integer length=${#value} index byte0 byte1 byte2 triple c0 c1 c2 c3
  for (( index = 1; index <= length; index += 3 )); do
    # #byte is the code of the first byte of $byte; callers bound their values.
    byte=${value[index]}
    byte0=$(( #byte & 255 )) byte1=0 byte2=0
    if (( index + 1 <= length )); then byte=${value[index+1]}; byte1=$(( #byte & 255 )); fi
    if (( index + 2 <= length )); then byte=${value[index+2]}; byte2=$(( #byte & 255 )); fi
    triple=$(( byte0 << 16 | byte1 << 8 | byte2 ))
    # Subscripts are 1-based. Computing them first keeps a leading parenthesis
    # from being read as subscript flags.
    c0=$(( (triple >> 18 & 63) + 1 )) c1=$(( (triple >> 12 & 63) + 1 ))
    c2=$(( (triple >> 6 & 63) + 1 )) c3=$(( (triple & 63) + 1 ))
    encoded+=${alphabet[c0]}${alphabet[c1]}
    if (( index + 1 <= length )); then encoded+=${alphabet[c2]}; else encoded+='='; fi
    if (( index + 2 <= length )); then encoded+=${alphabet[c3]}; else encoded+='='; fi
  done
  REPLY=$encoded
}

# Store one complete SetUserVar frame for name $1 and value $2 in the caller's
# __automexia_frame without a subshell. Empty values are explicit clears,
# including cached identity fields, and must not leave a nested shell's value
# behind.
__automexia_user_var_frame() {
  local REPLY
  if [[ -z $2 ]]; then
    __automexia_frame=$'\e]1337;SetUserVar='"$1"$'=\a'
  else
    __automexia_base64 "$2"
    __automexia_frame=$'\e]1337;SetUserVar='"$1=$REPLY"$'\a'
  fi
}

__automexia_set_user_var() {
  local __automexia_frame
  __automexia_user_var_frame "$1" "$2"
  printf '%s' "$__automexia_frame"
}

# Parse one os-release value held in $1 into __automexia_os_value: a bare
# word, or text in single or double quotes, never evaluated. A value that is
# too long, holds a control character, or is malformed becomes empty. Same
# contract as the Bash parser and shell-integration/posix/automexia-os.sh.
__automexia_os_value_parse() {
  emulate -L zsh
  # Count and index bytes, not characters, as the helper does.
  setopt no_multibyte
  local LC_ALL=C raw=$1 lead trail quote char next out=''
  integer length index
  __automexia_os_value=
  lead=${raw%%[![:blank:]]*}
  raw=${raw#"$lead"}
  trail=${raw##*[![:blank:]]}
  raw=${raw%"$trail"}
  length=${#raw}
  (( length > 1024 )) && return 0
  [[ $raw == *[[:cntrl:]]* ]] && return 0
  quote=${raw[1]}
  if [[ $quote == \' || $quote == \" ]]; then
    (( length >= 2 )) && [[ ${raw[length]} == "$quote" ]] || return 0
    for (( index = 2; index < length; index++ )); do
      char=${raw[index]}
      [[ $char == "$quote" ]] && return 0
      if [[ $quote == \" && $char == \\ ]]; then
        (( ++index > length - 1 )) && return 0
        next=${raw[index]}
        # Only these four characters may be escaped; any other keeps its slash.
        case $next in
          \\|\"|\$|\`) ;;
          *) out+=$char ;;
        esac
        char=$next
      fi
      out+=$char
    done
  else
    case $raw in
      *' '*|*$'\t'*|*\'*|*\"*|*\\*) return 0 ;;
    esac
    out=$raw
  fi
  (( ${#out} > 256 )) && return 0
  __automexia_os_value=$out
}

# Display name and version of the Linux distribution, read in this shell.
# This is the same contract as shell-integration/posix/automexia-os.sh, whose
# `sh`, `dd` and `awk` processes (a subshell and three program starts, each
# costly under WSL) it replaces on every new shell: at most 64 KiB and 2048
# lines are considered, only NAME, PRETTY_NAME, ID and VERSION_ID are read, and
# the file is never sourced. Sets __automexia_os_name and
# __automexia_os_version. Returns 1 when the file cannot be read this way (a NUL
# byte), so the caller can use the helper instead. A path in $1 replaces the
# system files, as the helper's first argument does.
__automexia_os_identity() {
  emulate -L zsh
  setopt no_multibyte
  local LC_ALL=C file=${1:-} data='' line key name='' pretty='' id='' version=''
  local -a lines
  integer bytes=0 records=0
  __automexia_os_name=Linux __automexia_os_version=
  if [[ -z $file ]]; then
    file=/etc/os-release
    [[ -e $file ]] || file=/usr/lib/os-release
  fi
  [[ -f $file && -r $file ]] || return 0
  # One byte past the limit shows that the file is longer than the limit. -u 0
  # reads the redirected file; without it read -k wants a terminal. A
  # file that cannot be read leaves no data, which the helper answers the same.
  IFS= read -r -k 65537 -u 0 data < "$file" 2>/dev/null
  [[ $data == *$'\0'* ]] && return 1
  (( ${#data} > 65536 )) && return 0
  # Splitting at newlines leaves an empty element after a final newline, which
  # is not a record.
  if [[ -n $data ]]; then
    lines=("${(@f)data}")
    [[ $data == *$'\n' ]] && lines[-1]=()
  fi
  for line in "${lines[@]}"; do
    records+=1
    bytes+=$(( ${#line} + 1 ))
    (( bytes > 65536 || records > 2048 )) && return 0
    case $line in
      NAME=*|PRETTY_NAME=*|ID=*|VERSION_ID=*) ;;
      *) continue ;;
    esac
    key=${line%%=*}
    __automexia_os_value_parse "${line#*=}"
    case $key in
      NAME) name=$__automexia_os_value ;;
      PRETTY_NAME) pretty=$__automexia_os_value ;;
      ID) id=$__automexia_os_value ;;
      VERSION_ID) version=$__automexia_os_value ;;
    esac
  done
  if [[ -n $name ]]; then
    __automexia_os_name=$name
  elif [[ -n $pretty ]]; then
    __automexia_os_name=$pretty
  else
    case $id in
      ''|*[!a-z0-9._-]*) ;;
      *) __automexia_os_name=$id ;;
    esac
  fi
  __automexia_os_version=$version
}

# Collect the one-time identity frames in __automexia_identity_frame. Nothing
# here starts a process or a subshell on Linux; other systems ask the helper.
typeset -g __automexia_identity_dir=${${(%):-%N}:A:h}
typeset -g __automexia_identity_frame=
__automexia_publish_static_metadata() {
  local os_name='' os_version='' identity='' shell_path helper directory
  local __automexia_frame
  __automexia_identity_frame=
  if [[ ${OSTYPE:-} == linux* ]] &&
    __automexia_os_identity "${AUTOMEXIA_OS_RELEASE_FILE:-}"; then
    os_name=$__automexia_os_name os_version=$__automexia_os_version
  else
    helper="$__automexia_identity_dir/../posix/automexia-os.sh"
    [[ -r $helper ]] || helper="$__automexia_identity_dir/automexia-os.sh"
    if [[ -f $helper && -r $helper ]]; then
      # Naming the kernel Zsh was built for saves the helper a `uname` process.
      case ${OSTYPE:-} in
        linux*) identity=$(command sh "$helper" '' Linux 2>/dev/null) ;;
        *) identity=$(command sh "$helper" 2>/dev/null) ;;
      esac
      os_name=${identity%%$'\n'*}
      [[ $identity != "$os_name" ]] && os_version=${identity#*$'\n'}
    fi
  fi
  __automexia_user_var_frame automexia_os_name "$os_name"
  __automexia_identity_frame+=$__automexia_frame
  __automexia_user_var_frame automexia_distro "${WSL_DISTRO_NAME:-}"
  __automexia_identity_frame+=$__automexia_frame
  __automexia_user_var_frame automexia_os_version "$os_version"
  __automexia_identity_frame+=$__automexia_frame
  # Containers, su and cron often leave USER unset but keep LOGNAME; both are
  # plain variables, so the fallback starts no process.
  __automexia_user_var_frame automexia_shell_user "${USER:-${LOGNAME:-}}"
  __automexia_identity_frame+=$__automexia_frame
  # The first executable `zsh` on PATH, as `whence -p zsh` found it, without the
  # subshell it needed to capture the answer. Only the directories up to the
  # match are looked at: the `commands` table would read every PATH directory.
  shell_path=
  for directory in ${(s.:.)PATH}; do
    [[ $directory == /* && -f $directory/zsh && -x $directory/zsh ]] || continue
    shell_path=$directory/zsh
    break
  done
  __automexia_user_var_frame automexia_shell_path "${shell_path:-${SHELL:-}}"
  __automexia_identity_frame+=$__automexia_frame
  # base64("1") and base64("zsh") are constant.
  __automexia_identity_frame+=$'\e]1337;SetUserVar=automexia_shell=MQ==\a'
  __automexia_identity_frame+=$'\e]1337;SetUserVar=automexia_shell_name=enNo\a'
  # Who draws the prompt. The empty value clears an outer shell's answer.
  __automexia_identity_frame+=$'\e]1337;SetUserVar=automexia_prompt_style='
  __automexia_identity_frame+=${__automexia_keep_prompt:+b3du}$'\a'
}
__automexia_publish_static_metadata
unfunction __automexia_publish_static_metadata 2>/dev/null || true
unset __automexia_identity_dir

# Zsh-native attribute inspection avoids exporting an unexported shell variable
# as though kubectl could see it. Keep this adapter separate from Bash's older
# attribute fallback; both replay cached frames without prompt-time encoders.
__automexia_publish_location_hints() {
  emulate -L zsh
  local LC_ALL=C hint_home=${HOME:-} hint_config='' __automexia_frame
  [[ ${(t)KUBECONFIG} == *export* ]] && hint_config=${KUBECONFIG:-}
  if [[ ${AUTOMEXIA_CONTEXT_PATH_HINTS:-1} == 0 ||
        ${#hint_home} -gt 4096 || ${#hint_config} -gt 4096 ||
        $hint_home == *[[:cntrl:]]* || $hint_config == *[[:cntrl:]]* ]]; then
    hint_home='' hint_config=''
  fi
  if [[ ${__automexia_location_ready:-0} != 1 ||
        $hint_home != "${__automexia_location_home:-}" ||
        $hint_config != "${__automexia_location_config:-}" ]]; then
    typeset -g __automexia_location_home=$hint_home
    typeset -g __automexia_location_config=$hint_config
    __automexia_user_var_frame automexia_env_HOME "$hint_home"
    typeset -g __automexia_home_frame=$__automexia_frame
    __automexia_user_var_frame automexia_env_KUBECONFIG "$hint_config"
    typeset -g __automexia_config_frame=$__automexia_frame
    typeset -g __automexia_location_ready=1
  fi
  if [[ -n $__automexia_home_frame ]]; then
    printf '%s' "$__automexia_home_frame"
  else
    printf '\e]1337;SetUserVar=automexia_env_HOME=\a'
  fi
  if [[ -n $__automexia_config_frame ]]; then
    printf '%s' "$__automexia_config_frame"
  else
    printf '\e]1337;SetUserVar=automexia_env_KUBECONFIG=\a'
  fi
}

typeset -ga __automexia_selector_values __automexia_selector_frames
__automexia_publish_selector_hints() {
  emulate -L zsh
  local LC_ALL=C name value index=1 __automexia_frame
  local -a names=(DOCKER_CONTEXT DOCKER_HOST_PRESENT AWS_PROFILE AWS_DEFAULT_PROFILE AWS_REGION AWS_DEFAULT_REGION AZURE_CLOUD_NAME CLOUDSDK_ACTIVE_CONFIG_NAME CLOUDSDK_CORE_PROJECT CLOUDSDK_COMPUTE_REGION TF_WORKSPACE AUTOMEXIA_ENV ENVIRONMENT APP_ENV NODE_ENV)
  for name in $names; do
    value=''
    if [[ $name == DOCKER_HOST_PRESENT ]]; then
      value=0
      [[ -n ${DOCKER_HOST:-} && ${(t)DOCKER_HOST} == *export* ]] && value=1
    elif [[ ${(tP)name} == *export* ]]; then
      value=${(P)name}
    fi
    if [[ ${#value} -gt 256 || $value == *[[:cntrl:]]* ]]; then
      value=''
    fi
    if [[ ${__automexia_selector_ready:-0} != 1 ||
          $value != "${__automexia_selector_values[index]-}" ]]; then
      __automexia_selector_values[index]=$value
      __automexia_user_var_frame "automexia_env_$name" "$value"
      __automexia_selector_frames[index]=$__automexia_frame
    fi
    printf '%s' "${__automexia_selector_frames[index]}"
    (( index++ ))
  done
  typeset -g __automexia_selector_ready=1
}

# Startup uses the same complete metadata transaction as prompt replay. The
# cached identity and locations stay together even if the PTY splits the bytes.
printf '\e]1337;SetUserVar=automexia_env_pending=MQ==\a'
printf '%s' "$__automexia_identity_frame"
__automexia_publish_location_hints
__automexia_publish_selector_hints
printf '\e]1337;SetUserVar=automexia_env_pending=MA==\a'

# Let eza emit the file-type glyphs seen in the liquid-hacker mockup. Keeping
# this at the shell layer preserves the terminal's PTY contract: Automexia does
# not guess which pieces of arbitrary command output happen to be filenames.
# Long listings gain a labeled, color-separated table only on the interactive
# path. `command ls` bypasses it, and AUTOMEXIA_PLAIN_LS=1 keeps stock commands.
__automexia_find_eza() {
  emulate -L zsh
  # Windows PATH folders that WSL appends under /mnt don't hold the Linux eza,
  # and a lookup that misses there crosses into the Windows file system once per
  # folder. Leave them out of this one search.
  if [[ -n ${WSL_DISTRO_NAME:-} ]]; then
    local -a kept
    local entry
    for entry in "${path[@]}"; do
      [[ -z $entry || $entry == /mnt/[A-Za-z] || $entry == /mnt/[A-Za-z]/* ]] ||
        kept+=("$entry")
    done
    local PATH=${(j.:.)kept}
  fi
  builtin whence -p eza >/dev/null 2>&1
}
if [[ ${AUTOMEXIA_PLAIN_LS:-0} != 1 ]] && __automexia_find_eza; then
  # Each metadata column has a stable visual role: cyan read bits, gold write
  # bits, green execute bits, violet ownership, blue groups, orange sizes and
  # muted teal dates. DrvFs executable filenames remain neutral because WSL
  # commonly marks every Windows-hosted file executable. User colors win.
  if (( ! ${+EZA_COLORS} )); then
    typeset -gx EZA_COLORS='reset:ur=36:uw=93:ux=32:ue=32:gr=36:gw=93:gx=32:tr=36:tw=93:tx=32:su=1;31:sf=1;31:sn=1;33:sb=33:uu=1;94:uR=1;31:un=35:gu=34:gR=31:gn=34:lc=90:lm=39:da=90:hd=1;94:xx=90:di=1;34:fi=39:ex=39:ln=96:or=1;31:pi=33:so=35:bd=33:cd=33:sp=33:mp=34:sc=39:bu=39:do=39:cr=31:co=33:tm=90:cm=90:im=35:vi=35:mu=35:lo=35:ga=32:gm=93:gd=31:gv=36:gt=33:gi=90:gc=1;31:*secret=1;31:*secrets=1;31:*private=1;31:*credentials=1;31:*vault=1;31:*.env=1;31:*.env.*=1;31:*.key=1;31:*.pem=1;31:*config=33:*configs=33:*settings=33:*log=93:*logs=93:*.log=93:*.trace=93:*apps=36:*src=36:*source=36:*lib=36:*librio*=36:*rio-*=36:*corcovado=36:*sugarloaf=36:*teletypewriter=36:*docs=32:*documentation=32:*guides=32:*test=35:*tests=35:*specs=35:*fuzz=35:*fixtures=35:*target=91:*build=91:*dist=91:*out=91:*changes=91:*coverage=91:*assets=95:*public=95:*static=95:*media=95:*images=95:*icons=95:*fonts=95:*node_modules=94:*vendor=94:*packages=94:*deps=94:*.cargo=94:*.git=35:*.github=35:*scripts=36:*tools=36:*shell-integration=36:*ci=36:*data=34:*db=34:*database=34:*storage=34:*migrations=34:*.db=34:*.sqlite=34:*.cache=90:*cache=90:*tmp=90:*temp=90:*backups=90:*infra=34:*infrastructure=34:*terraform=94:*k8s=34:*kubernetes=34:*helm=34:*docker=34:*packaging=33:*Dockerfile=34:*docker-compose*.yml=34:*docker-compose*.yaml=34'
  fi

  # Profiles commonly create an `ls` alias before this managed block. Clear
  # only the shortcuts Automexia intentionally replaces before functions are
  # parsed, avoiding alias expansion of the function names.
  unalias ls l ll la lA tree 2>/dev/null || true
  typeset -g __automexia_integration_dir=${${(%):-%N}:A:h}
  typeset -g __automexia_eza_filter_path="$__automexia_integration_dir/../posix/automexia-eza-filter.pl"
  [[ -r $__automexia_eza_filter_path ]] || \
    __automexia_eza_filter_path="$__automexia_integration_dir/automexia-eza-filter.pl"

  __automexia_run_eza() {
    if [[ -t 1 && -r $__automexia_eza_filter_path ]] && builtin whence -p perl >/dev/null 2>&1; then
      # eza writes presentation bytes into the badge filter only for a real
      # terminal. Piped and redirected listings keep eza's plain semantics.
      command eza --icons=always --color=always --width="${COLUMNS:-80}" "$@" |
        perl -CS "$__automexia_eza_filter_path"
      local eza_status=${pipestatus[1]}
      return $eza_status
    fi
    command eza --icons=auto --color=auto "$@"
  }

  __automexia_eza() {
    local long_view=0 argument
    for argument in "$@"; do
      case $argument in
        --) break ;;
        --long) long_view=1 ;;
        --*) ;;
        -*) [[ ${argument#-} == *l* ]] && long_view=1 ;;
      esac
    done

    if (( long_view )); then
      __automexia_run_eza --group-directories-first \
        --header --group --time-style=long-iso "$@"
    else
      __automexia_run_eza --group-directories-first "$@"
    fi
  }
  function ls { __automexia_eza "$@"; }
  function l { __automexia_eza -l "$@"; }
  function ll { __automexia_eza -lah --git "$@"; }
  function la { __automexia_eza -la "$@"; }
  function lA { __automexia_eza -lA "$@"; }
  function tree { __automexia_run_eza --tree "$@"; }
elif [[ ${AUTOMEXIA_PLAIN_LS:-0} != 1 && $- == *i* && -t 2 &&
        -n ${WSL_DISTRO_NAME:-} ]]; then
  # The session-load guard above also makes this notice one-time.
  builtin printf '%s\n' 'Automexia warning: eza is missing. Install it in this WSL distribution for file icons.' >&2 || :
fi
unfunction __automexia_find_eza 2>/dev/null || true

# A directory name is attacker-controlled: a cloned repository or an unpacked
# archive can contain one with an ESC or BEL byte, which would end an OSC
# sequence early and let the rest run as terminal output. Everything below
# therefore encodes or removes control bytes before a path, host or user name
# reaches the terminal. Builtins only, and plain text costs one pattern test.

# Percent-encode every byte of $1 that RFC 3986 does not keep literal and store
# the result in REPLY. `/` stays literal, so the path keeps its shape, and `;`,
# `?`, `#` and `%` can no longer truncate or misread it.
__automexia_osc7_encode() {
  emulate -L zsh
  # Count and index bytes, not characters, so UTF-8 encodes like a URL library.
  setopt no_multibyte
  local value=$1 encoded='' character
  integer index length=${#value} code
  if [[ $value != *[^A-Za-z0-9/._~:-]* ]]; then
    REPLY=$value
    return 0
  fi
  for (( index = 1; index <= length; index++ )); do
    character=${value[index]}
    case $character in
      [A-Za-z0-9/._~:-]) encoded+=$character ;;
      *)
        # #character is the code of its first byte; [##16] prints it as bare
        # hexadecimal digits, which the left pad widens to two.
        code=$(( #character & 255 ))
        character=$(( [##16] code ))
        encoded+="%${(l:2::0:)character}"
        ;;
    esac
  done
  REPLY=$encoded
}

# Store $1 in REPLY with every control character replaced by $2. `print -r`
# and `printf %s` never expand escapes, but a raw ESC or BEL byte in the value
# is still a control character.
__automexia_sanitize_text() {
  emulate -L zsh
  local value=$1
  if [[ $value == *[[:cntrl:]]* ]]; then
    value=${value//[[:cntrl:]]/$2}
  fi
  REPLY=$value
}

__automexia_print_colored_path() {
  # The path is printed into the prompt as text, so a control character in a
  # directory name would otherwise run as a terminal sequence at every prompt.
  # Show it as `?` instead, the way shells render unprintable prompt bytes.
  local REPLY
  __automexia_sanitize_text "$1" '?'
  local remaining=$REPLY component separators color parent_index=0
  local first_component=1
  local root_color=$'\e[34m'
  local parent_cyan=$'\e[36m'
  local parent_violet=$'\e[35m'
  local parent_blue=$'\e[94m'
  local leaf_color=$'\e[32m'
  local separator_color=$'\e[90m'
  local reset_color=$'\e[0m'

  # Keep the path formatter allocation- and subprocess-free on ZLE's hot path.
  while [[ -n $remaining ]]; do
    if [[ $remaining == /* ]]; then
      separators=${remaining%%[^/]*}
      printf '%s%s' "$separator_color" "$separators"
      remaining=${remaining#"$separators"}
      continue
    fi

    if [[ $remaining == */* ]]; then
      component=${remaining%%/*}
      if (( first_component )); then
        color=$root_color
      else
        case $((parent_index % 3)) in
          0) color=$parent_cyan ;;
          1) color=$parent_violet ;;
          *) color=$parent_blue ;;
        esac
        ((parent_index += 1))
      fi
    else
      component=$remaining
      color=$leaf_color
    fi
    printf '%s%s' "$color" "$component"
    first_component=0
    remaining=${remaining#"$component"}
  done
  printf '%s' "$reset_color"
}

# Keep the person's prompt and mark where it starts and where input begins. ZLE
# redraws the whole PROMPT, so both marks live inside it; earlier start marks
# are removed before the new one is added.
__automexia_mark_own_prompt() {
  # Without percent escapes the marks would print as text.
  [[ -o prompt_percent ]] || return 0
  emulate -L zsh
  local start=$'%{\e]133;A;aid=' stop=$'\a%}' finish=$'%{\e]133;B\a%}' tail
  while [[ $PROMPT == *"$start"* ]]; do
    tail=${PROMPT#*"$start"}
    PROMPT=${PROMPT%%"$start"*}${tail#*"$stop"}
  done
  [[ $PROMPT == *"$finish"* ]] || PROMPT+=$finish
  PROMPT=$start$__automexia_prompt_generation$stop$PROMPT
}

__automexia_precmd() {
  # `status` is a read-only special parameter in Zsh; use a private name so
  # the hook works under both interactive Zsh and the non-interactive tests.
  local exit_status=$?
  printf '\e]1337;SetUserVar=automexia_env_pending=MQ==\a'
  printf '%s' "$__automexia_identity_frame"
  __automexia_publish_location_hints
  __automexia_publish_selector_hints
  printf '\e]1337;SetUserVar=automexia_env_pending=MA==\a'
  printf '\e[0m\e]133;D;%s\a' "$exit_status"
  local REPLY osc7_host osc7_path title_user title_host title_directory
  # A host name never holds a control byte or a slash; dropping them keeps a
  # damaged value from shifting where the path begins.
  __automexia_sanitize_text "${HOST:-localhost}" ''
  osc7_host=${REPLY//\//}
  __automexia_osc7_encode "$PWD"
  osc7_path=$REPLY
  printf '\e]7;file://%s%s\a' "${osc7_host:-localhost}" "$osc7_path"
  __automexia_sanitize_text "${USER:-user}" ''
  title_user=$REPLY
  __automexia_sanitize_text "${HOST:-host}" ''
  title_host=$REPLY
  __automexia_sanitize_text "$PWD" ''
  title_directory=$REPLY
  printf '\e]2;%s@%s: %s\a' "$title_user" "$title_host" "$title_directory"
  ((__automexia_prompt_generation += 1))
  __automexia_prompt_is_active=1
  if [[ -n $__automexia_keep_prompt ]]; then
    printf '\e]1337;SetUserVar=automexia_prompt_active=MQ==\a'
    __automexia_mark_own_prompt
    return 0
  fi
  # Automexia owns the stable context spacer and complete path rows. ZLE owns
  # only the lambda, editable command, and cursor row, so its delayed SIGWINCH
  # repaint cannot erase or duplicate the terminal-owned path.
  printf '\e]1337;SetUserVar=automexia_prompt_active=MQ==\a\e]133;A;aid=%s\a \n' \
    "$__automexia_prompt_generation"
  printf '\e]133;P;k=c;aid=%s\a' "$__automexia_prompt_generation"
  __automexia_print_colored_path "$PWD"
  printf '\n'
  printf '\e]133;P;k=c;aid=%s\a' "$__automexia_prompt_generation"
  PROMPT=$'%F{cyan}\xCE\xBB%f %{\e]133;B\a%}'
  # ZLE measures the prompt in the shell's character set, but the terminal always
  # reads UTF-8. Outside a UTF-8 locale, where a three-byte character has another
  # length than one, state that the lambda takes one column. A dumb terminal
  # cannot use that hint.
  local probe=$'\xE2\x82\xAC'
  [[ ${#probe} == 1 || ${TERM-} == dumb ]] ||
    PROMPT=$'%F{cyan}%1{\xCE\xBB%}%f %{\e]133;B\a%}'
}
__automexia_preexec() {
  __automexia_prompt_is_active=0
  printf '\e[0m\e]1337;SetUserVar=automexia_prompt_active=MA==\a\e]133;C\a'
}
add-zsh-hook precmd __automexia_precmd
add-zsh-hook preexec __automexia_preexec
# `precmd` emits the stable context and complete path rows. ZLE owns only the
# editable lambda row. A kept prompt stays exactly as the person set it,
# including whether it is expanded.
if [[ -z $__automexia_keep_prompt ]]; then
  setopt PROMPT_SUBST
  PROMPT=''
fi

# Completion is independently removable and never calls `compinit`; the user's
# existing compsys setup remains authoritative.
typeset __automexia_completion_adapter="${${(%):-%N}:A:h}/automexia-completion.zsh"
[[ -r $__automexia_completion_adapter ]] || \
  __automexia_completion_adapter="${${(%):-%N}:A:h}/../completion/zsh/automexia-completion.zsh"
[[ -r $__automexia_completion_adapter ]] && source "$__automexia_completion_adapter"
unset __automexia_completion_adapter
# CP3.1 persistent aliases use the same immutable generation contract as Bash,
# with Zsh-native collision and definition ownership checks.
if [[ -z ${__automexia_alias_loader_initialized+x} ]]; then
  typeset -g __automexia_alias_loader_initialized=1
  if [[ -n ${AUTOMEXIA_CONFIG_HOME:-} ]]; then
    typeset -g __automexia_alias_config_root=$AUTOMEXIA_CONFIG_HOME
  elif [[ $OSTYPE == darwin* ]]; then
    typeset -g __automexia_alias_config_root="$HOME/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal"
  else
    typeset -g __automexia_alias_config_root=${XDG_CONFIG_HOME:-$HOME/.config}/automexia
  fi
  typeset -g __automexia_alias_root=$__automexia_alias_config_root/generated/aliases
  typeset -g __automexia_alias_state=uninitialized
  typeset -g __automexia_alias_reason=
  typeset -g __automexia_alias_generation=
  typeset -g __automexia_alias_loaded_path=
  typeset -ga __automexia_alias_record_kinds=() __automexia_alias_record_names=() __automexia_alias_record_definitions=()
  typeset -g __automexia_alias_collisions=

  __automexia_alias_hash_stream() {
    if builtin whence -p sha256sum >/dev/null 2>&1; then
      command sha256sum | command awk '{print $1}'
    elif builtin whence -p shasum >/dev/null 2>&1; then
      command shasum -a 256 | command awk '{print $1}'
    elif builtin whence -p openssl >/dev/null 2>&1; then
      command openssl dgst -sha256 | command awk '{print $NF}'
    else
      return 127
    fi
  }

  __automexia_alias_hash_files() {
    local output line digest openssl_format=0
    if builtin whence -p sha256sum >/dev/null 2>&1; then
      output=$(command sha256sum -- "$@") || return 1
    elif builtin whence -p shasum >/dev/null 2>&1; then
      output=$(command shasum -a 256 -- "$@") || return 1
    elif builtin whence -p openssl >/dev/null 2>&1; then
      output=$(command openssl dgst -sha256 "$@") || return 1
      openssl_format=1
    else
      return 127
    fi
    reply=()
    for line in "${(@f)output}"; do
      if (( openssl_format )); then digest=${line##* }; else digest=${line%% *}; fi
      [[ $digest =~ '^[0-9a-f]{64}$' ]] || return 1
      reply+=("$digest")
    done
    (( ${#reply} == $# ))
  }

  __automexia_alias_real_private_directory() {
    local -A metadata
    zmodload zsh/stat 2>/dev/null || return 1
    zstat -L -H metadata -- "$1" 2>/dev/null || return 1
    (( (metadata[mode] & 8#170000) == 8#040000 && (metadata[mode] & 63) == 0 ))
  }

  __automexia_alias_real_private_file() {
    local file_path=$1 maximum=$2
    local -A metadata
    zmodload zsh/stat 2>/dev/null || return 1
    zstat -L -H metadata -- "$file_path" 2>/dev/null || return 1
    (( (metadata[mode] & 8#170000) == 8#100000 &&
       (metadata[mode] & 63) == 0 && metadata[size] <= maximum ))
  }

  __automexia_alias_consent() {
    local requested=$1 entry name fingerprint extra
    REPLY=
    for entry in ${(s:,:)__automexia_alias_candidate_overrides}; do
      IFS=: read -r name fingerprint extra <<<"$entry"
      if [[ $name == "$requested" && -z $extra &&
            $fingerprint =~ '^[0-9a-f]{64}$' ]]; then
        REPLY=$fingerprint
        return 0
      fi
    done
    return 1
  }

  __automexia_alias_current_definition() {
    local kind=$1 name=$2
    case $kind in
      A) (( ${+aliases[$name]} )) || return 1; REPLY=${aliases[$name]} ;;
      F) (( ${+functions[$name]} )) || return 1; REPLY=${functions[$name]} ;;
      *) return 1 ;;
    esac
  }

  __automexia_alias_owned_public() {
    local requested=$1 index REPLY
    for (( index=1; index <= ${#__automexia_alias_record_names}; index++ )); do
      [[ $__automexia_alias_record_kinds[$index] == A && $__automexia_alias_record_names[$index] == "$requested" ]] || continue
      __automexia_alias_current_definition A "$requested" || return 1
      [[ $REPLY == "$__automexia_alias_record_definitions[$index]" ]]
      return
    done
    return 1
  }

  __automexia_alias_name_exists() {
    local requested=$1
    whence -w "$requested" >/dev/null 2>&1
  }

  __automexia_alias_runtime_fingerprint() {
    local requested=$1 command_path classification
    local -a reply
    classification=$(whence -w "$requested" 2>/dev/null) || return 1
    case $classification in
      "$requested: command")
        command_path=$(whence -p "$requested" 2>/dev/null) || return 1
        [[ -f $command_path && ! -h $command_path ]] || return 1
        __automexia_alias_hash_files "$command_path" || return 1
        print -r -- "$reply[1]"
        ;;
      "$requested: builtin"|"$requested: reserved")
        print -rn -- "zsh|Builtin|$requested|shell-builtin" |
          __automexia_alias_hash_stream
        ;;
      *) return 1 ;;
    esac
  }

  __automexia_alias_read_bounded() {
    local limit=$1 chunk read_status
    local -i total=0 bytes=0
    REPLY=
    zmodload zsh/system 2>/dev/null || return 1
    while (( total <= limit )); do
      if sysread -s $((limit + 1 - total)) -c bytes chunk; then
        (( total += bytes ))
        (( total <= limit )) || return 1
        [[ $chunk != *$'\0'* ]] || return 1
        REPLY+=$chunk
      else
        read_status=$?
        (( read_status == 5 )) && return 0
        return 1
      fi
    done
    return 1
  }

  __automexia_alias_prepare() {
    local pointer manifest manifest_hash line count=0 tag
    local manifest_lines=0 manifest_valid=1
    local name expected actual REPLY
    local -a reply manifest_records fields
    local manifest_contents

    __automexia_alias_reason=
    __automexia_alias_collisions=
    __automexia_alias_candidate_generation=
    __automexia_alias_candidate_path=
    __automexia_alias_candidate_names=
    __automexia_alias_candidate_overrides=

    [[ $__automexia_alias_config_root == /* &&
       ${#__automexia_alias_config_root} -le 4096 ]] || {
      __automexia_alias_state=unsafe-path
      __automexia_alias_reason=config-root
      return 1
    }
    for line in "$__automexia_alias_config_root/generated" \
      "$__automexia_alias_root" "$__automexia_alias_root/generations"; do
      __automexia_alias_real_private_directory "$line" || {
        __automexia_alias_state=unsafe-permissions
        __automexia_alias_reason=directory
        return 1
      }
    done

    pointer=$__automexia_alias_root/current
    __automexia_alias_real_private_file "$pointer" 80 || {
      __automexia_alias_state=uninitialized
      __automexia_alias_reason=current
      return 1
    }
    __automexia_alias_read_bounded 80 <"$pointer" || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=current-read
      return 1
    }
    __automexia_alias_candidate_generation=${REPLY%$'\n'}
    [[ $REPLY == "$__automexia_alias_candidate_generation"$'\n' ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=current-lines
      return 1
    }
    if [[ $__automexia_alias_candidate_generation == disabled ]]; then
      __automexia_alias_state=disabled
      return 1
    fi
    [[ $__automexia_alias_candidate_generation =~ '^[0-9a-f]{64}$' ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=current-format
      return 1
    }

    __automexia_alias_candidate_directory="$__automexia_alias_root/generations/$__automexia_alias_candidate_generation"
    __automexia_alias_real_private_directory "$__automexia_alias_candidate_directory" || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=generation-directory
      return 1
    }
    manifest=$__automexia_alias_candidate_directory/generation.manifest
    __automexia_alias_real_private_file "$manifest" 65536 || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=manifest-file
      return 1
    }
    __automexia_alias_candidate_shell_directory="$__automexia_alias_candidate_directory/zsh"
    __automexia_alias_candidate_path="$__automexia_alias_candidate_shell_directory/automexia-aliases.zsh"
    __automexia_alias_real_private_directory "$__automexia_alias_candidate_shell_directory" &&
      __automexia_alias_real_private_file "$__automexia_alias_candidate_path" 1114112 || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=artifact-file
      return 1
    }
    __automexia_alias_hash_files "$manifest" "$__automexia_alias_candidate_path" || {
      __automexia_alias_state=unavailable
      __automexia_alias_reason=sha256
      return 1
    }
    manifest_hash=$reply[1]
    actual=$reply[2]
    [[ $manifest_hash == "$__automexia_alias_candidate_generation" ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=manifest-digest
      return 1
    }
    # Bound allocation even if the manifest grows after its metadata check.
    __automexia_alias_read_bounded 65536 <"$manifest" || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=manifest-file
      return 1
    }
    manifest_contents=$REPLY
    [[ $manifest_contents == *$'\n' ]] || manifest_valid=0
    manifest_contents=${manifest_contents%$'\n'}
    manifest_records=("${(@f)manifest_contents}")
    for line in "${manifest_records[@]}"; do
      manifest_lines=$((manifest_lines + 1))
      case $manifest_lines in
        1) [[ $line == automexia-alias-generation-v1 ]] || manifest_valid=0 ;;
        2) [[ $line == schema=1 ]] || manifest_valid=0 ;;
        3) [[ $line =~ '^(source-revision=)(0|[1-9][0-9]*)$' ]] || manifest_valid=0 ;;
        4) [[ $line =~ '^source-digest=[0-9a-f]{64}$' ]] || manifest_valid=0 ;;
        5) [[ $line == generator=automexia-devops/0.4.0 ]] || manifest_valid=0 ;;
        6) [[ $line == 'shell=powershell|'* ]] || manifest_valid=0 ;;
        7) [[ $line == 'shell=bash|'* ]] || manifest_valid=0 ;;
        8)
          [[ $line == 'shell=zsh|'* ]] || manifest_valid=0
          count=$((count + 1))
          fields=("${(@s:|:)line}")
          (( ${#fields} == 8 )) || { manifest_valid=0; break; }
          tag=$fields[1]
          __automexia_alias_candidate_file=$fields[2]
          __automexia_alias_candidate_sha=$fields[3]
          __automexia_alias_candidate_artifact=$fields[4]
          __automexia_alias_candidate_ready=$fields[5]
          __automexia_alias_candidate_decisions=$fields[6]
          __automexia_alias_candidate_names=$fields[7]
          __automexia_alias_candidate_overrides=$fields[8]
          ;;
        9) [[ $line == 'shell=fish|'* ]] || manifest_valid=0 ;;
        10) [[ $line == 'shell=cmd|'* ]] || manifest_valid=0 ;;
        *) manifest_valid=0 ;;
      esac
    done
    [[ $manifest_lines -eq 10 && $manifest_valid -eq 1 &&
       $count -eq 1 && $tag == shell=zsh &&
       $__automexia_alias_candidate_file == automexia-aliases.zsh &&
       $__automexia_alias_candidate_sha =~ '^[0-9a-f]{64}$' &&
       $__automexia_alias_candidate_artifact =~ '^[0-9a-f]{64}$' &&
       $__automexia_alias_candidate_ready =~ '^[0-9]+$' &&
       $__automexia_alias_candidate_decisions =~ '^[0-9]+$' ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=manifest-shell
      return 1
    }

    [[ $actual == "$__automexia_alias_candidate_sha" ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=artifact-digest
      return 1
    }

    count=0
    for name in ${(s:,:)__automexia_alias_candidate_names}; do
      [[ $name =~ '^[a-z][a-z0-9-]{1,31}$' ]] || {
        __automexia_alias_state=tampered
        __automexia_alias_reason=alias-name
        return 1
      }
      count=$((count + 1))
      if __automexia_alias_name_exists "$name" &&
         ! __automexia_alias_owned_public "$name"; then
        if ! __automexia_alias_consent "$name"; then
          __automexia_alias_collisions="${__automexia_alias_collisions}${__automexia_alias_collisions:+,}$name"
          continue
        fi
        expected=$REPLY
        actual=$(__automexia_alias_runtime_fingerprint "$name") || actual=
        [[ $actual == "$expected" ]] ||
          __automexia_alias_collisions="${__automexia_alias_collisions}${__automexia_alias_collisions:+,}$name"
      fi
    done
    [[ $count -eq $__automexia_alias_candidate_ready ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=binding-count
      return 1
    }
    [[ -z $__automexia_alias_collisions ]] || {
      __automexia_alias_state=collision
      __automexia_alias_reason=native-wins
      return 1
    }
    return 0
  }

  __automexia_alias_activate_candidate() {
    local name target REPLY
    source "$__automexia_alias_candidate_path" || return 1
    __automexia_alias_record_kinds=() __automexia_alias_record_names=() __automexia_alias_record_definitions=()
    for name in ${(s:,:)__automexia_alias_candidate_names}; do
      __automexia_alias_current_definition A "$name" || return 1
      __automexia_alias_record_kinds+=(A)
      __automexia_alias_record_names+=("$name")
      __automexia_alias_record_definitions+=("$REPLY")
      target=$REPLY
      if [[ $target =~ '^_automexia_cp3_[0-9a-f]{16}$' ]] &&
         (( ${+functions[$target]} )); then
        __automexia_alias_current_definition F "$target" || return 1
        __automexia_alias_record_kinds+=(F)
        __automexia_alias_record_names+=("$target")
        __automexia_alias_record_definitions+=("$REPLY")
      fi
    done
    __automexia_alias_generation=$__automexia_alias_candidate_generation
    __automexia_alias_loaded_path=$__automexia_alias_candidate_path
    __automexia_alias_state=ready
    __automexia_alias_reason=
  }

  automexia_aliases_reload() {
    local old_generation=$__automexia_alias_generation
    local old_path=$__automexia_alias_loaded_path
    local -a old_kinds=("${__automexia_alias_record_kinds[@]}")
    local -a old_names=("${__automexia_alias_record_names[@]}")
    local -a old_definitions=("${__automexia_alias_record_definitions[@]}")
    local kind name index REPLY

    if ! __automexia_alias_prepare; then
      [[ -n $old_generation ]] && __automexia_alias_reason="reload-$__automexia_alias_state-lkg"
      return 1
    fi
    [[ $__automexia_alias_candidate_generation != "$old_generation" ]] || {
      __automexia_alias_state=ready
      return 0
    }
    for (( index=1; index <= ${#old_names}; index++ )); do
      kind=$old_kinds[$index] name=$old_names[$index]
      __automexia_alias_current_definition "$kind" "$name" || {
        __automexia_alias_state=reload-conflict
        __automexia_alias_reason=definition-changed
        return 1
      }
      [[ $REPLY == "$old_definitions[$index]" ]] || {
        __automexia_alias_state=reload-conflict
        __automexia_alias_reason=definition-changed
        return 1
      }
    done

    for (( index=1; index <= ${#old_names}; index++ )); do
      kind=$old_kinds[$index] name=$old_names[$index]
      case $kind in
        A) builtin unalias -- "$name" ;;
        F) unfunction -- "$name" ;;
      esac
    done
    if __automexia_alias_activate_candidate; then
      return 0
    fi
    [[ -n $old_path && -f $old_path && ! -h $old_path ]] && source "$old_path"
    __automexia_alias_generation=$old_generation
    __automexia_alias_loaded_path=$old_path
    __automexia_alias_record_kinds=("${old_kinds[@]}")
    __automexia_alias_record_names=("${old_names[@]}")
    __automexia_alias_record_definitions=("${old_definitions[@]}")
    __automexia_alias_state=reload-failed-lkg
    __automexia_alias_reason=activation
    return 1
  }

  automexia_aliases_health() {
    print -r -- "state=$__automexia_alias_state generation=${__automexia_alias_generation:-none} collisions=${__automexia_alias_collisions:-none} reason=${__automexia_alias_reason:-none}"
  }

  if __automexia_alias_prepare; then
    __automexia_alias_activate_candidate || {
      __automexia_alias_state=activation-failed
      __automexia_alias_reason=source
    }
  fi
fi
