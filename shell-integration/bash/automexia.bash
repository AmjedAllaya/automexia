# Automexia Bash/WSL shell integration. Prompt metadata, editor colors, and
# an optional icon-aware directory-listing experience.

# WSLENV itself is inherited into WSL even on systems where an individual
# variable import is misconfigured. Treat the presence of Automexia's /u entry
# as a reliable activation hint, but remain inert outside Automexia.
[[ ${AUTOMEXIA_SHELL_INTEGRATION:-} == 0 ]] && return 0
case "${TERM_PROGRAM:-}|${AUTOMEXIA_SHELL_INTEGRATION:-}|${WSLENV:-}" in
  Automexia*|*'|1|'*|*'AUTOMEXIA_SHELL_INTEGRATION/u'*) ;;
  *) return 0 ;;
esac

export COLORTERM=truecolor
export TERM_PROGRAM=Automexia
export AUTOMEXIA_SHELL_INTEGRATION=1
if [[ ${AUTOMEXIA_AMX:-1} != 0 ]] && ! builtin alias amx >/dev/null 2>&1 && ! declare -F amx >/dev/null; then
  amx() {
    # Only the shell can change its own directory. `amx cd <place>` asks the
    # helper for the folder, then enters it here; listing, --print and every
    # other shape go to the helper unchanged.
    if [[ ${1-} == cd && $# -eq 2 && $2 != -* ]]; then
      local destination
      destination=$(amx cd --print "$2") || return $?
      builtin cd -- "$destination" || return $?
      return 0
    fi
    # Resolve external-name collisions only on use, not on WSL's startup path.
    local binary
    if binary=$(type -P amx 2>/dev/null); then
      command "$binary" "$@"
      return $?
    fi
    binary=${AUTOMEXIA_CLI:-}
    [[ -n $binary ]] || binary=$(type -P automexia 2>/dev/null)
    if [[ -z $binary || ! -x $binary ]]; then
      printf '%s\n' 'amx: Automexia command unavailable; reopen a current Automexia session.' >&2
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
if [[ ${AUTOMEXIA_SSH:-1} != 0 ]] && ! builtin alias ssh >/dev/null 2>&1 && ! declare -F ssh >/dev/null; then
  # The `function` form keeps a user alias of the same name from being expanded
  # inside this definition, which `ssh() {` would turn into a syntax error.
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
__automexia_prompt_generation=${__automexia_prompt_generation:-0}
__automexia_prompt_is_active=0
# The keep-shell-prompt setting: leave the person's own PS1 in place and only
# add the command marks around it.
__automexia_keep_prompt=
[[ ${AUTOMEXIA_KEEP_PROMPT:-} != 1 ]] || __automexia_keep_prompt=1

# Publish distro/version once. OSC 1337 SetUserVar is metadata only; the
# terminal never executes it as a command. Values are base64-encoded by Bash
# itself: a base64|tr pipeline per value cost tens of milliseconds of process
# startup each under WSL, on every new shell.
__automexia_base64() {
  # RFC 4648 base64 of the bytes of $1, stored in __automexia_base64_value.
  # Callers bound their values, so this byte loop stays short.
  local LC_ALL=C value=$1 alphabet length index triple byte0 byte1 byte2
  local c0 c1 c2 c3 encoded=''
  alphabet='ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
  length=${#value}
  for (( index = 0; index < length; index += 3 )); do
    # A leading quote makes printf report the character's code. The mask keeps
    # the byte value where a C library maps high bytes to a private range.
    printf -v byte0 '%d' "'${value:index:1}"
    byte1=0 byte2=0
    (( index + 1 < length )) && printf -v byte1 '%d' "'${value:index+1:1}"
    (( index + 2 < length )) && printf -v byte2 '%d' "'${value:index+2:1}"
    # Assignments, not bare (( )), so a zero sextet never trips errexit.
    triple=$(( (byte0 & 255) << 16 | (byte1 & 255) << 8 | (byte2 & 255) ))
    c0=$(( triple >> 18 & 63 )) c1=$(( triple >> 12 & 63 ))
    c2=$(( triple >> 6 & 63 )) c3=$(( triple & 63 ))
    encoded+=${alphabet:c0:1}${alphabet:c1:1}
    if (( index + 1 < length )); then encoded+=${alphabet:c2:1}; else encoded+='='; fi
    if (( index + 2 < length )); then encoded+=${alphabet:c3:1}; else encoded+='='; fi
  done
  __automexia_base64_value=$encoded
}

# Store one complete SetUserVar frame for name $1 and value $2 in
# __automexia_frame without a subshell. Empty values are explicit clears,
# including cached identity fields, and must not leave a nested shell's value
# behind.
__automexia_user_var_frame() {
  local __automexia_base64_value
  if [[ -z $2 ]]; then
    printf -v __automexia_frame '\e]1337;SetUserVar=%s=\a' "$1"
  else
    __automexia_base64 "$2"
    printf -v __automexia_frame '\e]1337;SetUserVar=%s=%s\a' "$1" "$__automexia_base64_value"
  fi
}

__automexia_set_user_var() {
  local __automexia_frame
  __automexia_user_var_frame "$1" "$2"
  printf '%s' "$__automexia_frame"
}

# Parse one os-release value held in $1 into __automexia_os_value: a bare
# word, or text in single or double quotes, never evaluated. A value that is
# too long, holds a control character, or is malformed becomes empty.
__automexia_os_value_parse() {
  local LC_ALL=C raw=$1 lead trail quote length index char next out=''
  __automexia_os_value=
  lead=${raw%%[![:blank:]]*}
  raw=${raw#"$lead"}
  trail=${raw##*[![:blank:]]}
  raw=${raw%"$trail"}
  length=${#raw}
  (( length > 1024 )) && return 0
  [[ $raw == *[[:cntrl:]]* ]] && return 0
  quote=${raw:0:1}
  if [[ $quote == \' || $quote == \" ]]; then
    (( length >= 2 )) && [[ ${raw:length-1:1} == "$quote" ]] || return 0
    for (( index = 1; index < length - 1; index++ )); do
      char=${raw:index:1}
      [[ $char == "$quote" ]] && return 0
      if [[ $quote == \" && $char == \\ ]]; then
        (( ++index > length - 2 )) && return 0
        next=${raw:index:1}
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
# byte or a read error), so the caller can use the helper instead. A path in $1
# replaces the system files, as the helper's first argument does.
__automexia_os_identity() {
  local LC_ALL=C file=${1:-} data='' rest line key name='' pretty='' id='' version=''
  local bytes=0 records=0 status
  __automexia_os_name=Linux __automexia_os_version=
  if [[ -z $file ]]; then
    file=/etc/os-release
    [[ -e $file ]] || file=/usr/lib/os-release
  fi
  [[ -f $file && -r $file ]] || return 0
  # -d '' makes NUL the delimiter, so a status of 0 before the byte limit means
  # the file holds a NUL byte, which this parser does not interpret.
  status=0
  IFS= read -r -d '' -n 65537 data < "$file" 2>/dev/null || status=$?
  (( status > 1 || (status == 0 && ${#data} < 65537) )) && return 1
  (( ${#data} > 65536 )) && return 0
  rest=$data
  while [[ -n $rest ]]; do
    if [[ $rest == *$'\n'* ]]; then
      line=${rest%%$'\n'*}
      rest=${rest#*$'\n'}
    else
      line=$rest
      rest=
    fi
    records=$(( records + 1 ))
    bytes=$(( bytes + ${#line} + 1 ))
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
__automexia_publish_static_metadata() {
  local os_name='' os_version='' identity='' helper integration_dir
  local __automexia_frame
  __automexia_identity_frame=
  if [[ ${OSTYPE:-} == linux* ]] &&
    __automexia_os_identity "${AUTOMEXIA_OS_RELEASE_FILE:-}"; then
    os_name=$__automexia_os_name os_version=$__automexia_os_version
  else
    integration_dir=${BASH_SOURCE[0]%/*}
    [[ $integration_dir != "${BASH_SOURCE[0]}" ]] || integration_dir=.
    helper="$integration_dir/../posix/automexia-os.sh"
    [[ -r $helper ]] || helper="$integration_dir/automexia-os.sh"
    if [[ -f $helper && -r $helper ]]; then
      # Naming the kernel Bash was built for saves the helper a `uname` process.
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
  # $BASH is always set; the lookup only guards a shell that unset it.
  __automexia_user_var_frame automexia_shell_path "${BASH:-$(command -v bash 2>/dev/null)}"
  __automexia_identity_frame+=$__automexia_frame
  # base64("1") and base64("bash") are constant; publish the activation markers
  # without spawning an encoder process on shell startup.
  __automexia_identity_frame+=$'\e]1337;SetUserVar=automexia_shell=MQ==\a'
  __automexia_identity_frame+=$'\e]1337;SetUserVar=automexia_shell_name=YmFzaA==\a'
  # Who draws the prompt. The empty value clears an outer shell's answer.
  __automexia_identity_frame+=$'\e]1337;SetUserVar=semantic_prompt_style='
  __automexia_identity_frame+=${__automexia_keep_prompt:+b3du}$'\a'
}
__automexia_publish_static_metadata
unset -f __automexia_publish_static_metadata

# Only these two local paths cross the prompt metadata boundary. Cache bounded
# values and complete frames; unchanged prompts never launch an encoder. Replay
# both frames after every command so a nested shell cannot leave its paths behind.
__automexia_publish_location_hints() {
  local LC_ALL=C hint_home=${HOME:-} hint_config='' attributes __automexia_frame
  if [[ -n ${KUBECONFIG:-} ]]; then
    if (( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4) )); then
      [[ ${KUBECONFIG@a} == *x* ]] && hint_config=$KUBECONFIG
    else
      # Bash 3.2 has no attribute expansion. This fallback runs only a builtin
      # in a subshell, and only when an override exists; it never evaluates data.
      attributes=$(declare -p KUBECONFIG 2>/dev/null)
      [[ $attributes == 'declare -'*x*' KUBECONFIG='* ]] && hint_config=$KUBECONFIG
    fi
  fi
  if [[ ${AUTOMEXIA_CONTEXT_PATH_HINTS:-1} == 0 ||
        ${#hint_home} -gt 4096 || ${#hint_config} -gt 4096 ||
        $hint_home == *[[:cntrl:]]* || $hint_config == *[[:cntrl:]]* ]]; then
    hint_home='' hint_config=''
  fi
  if [[ ${__automexia_location_ready:-0} != 1 ||
        $hint_home != "${__automexia_location_home:-}" ||
        $hint_config != "${__automexia_location_config:-}" ]]; then
    __automexia_location_home=$hint_home
    __automexia_location_config=$hint_config
    __automexia_user_var_frame automexia_env_HOME "$hint_home"
    __automexia_home_frame=$__automexia_frame
    __automexia_user_var_frame automexia_env_KUBECONFIG "$hint_config"
    __automexia_config_frame=$__automexia_frame
    __automexia_location_ready=1
  fi
  printf '%s' "${__automexia_home_frame:-$'\e]1337;SetUserVar=automexia_env_HOME=\a'}"
  printf '%s' "${__automexia_config_frame:-$'\e]1337;SetUserVar=automexia_env_KUBECONFIG=\a'}"
}

# Only public, non-path selectors cross this prompt frame. The Docker endpoint
# is reduced to one presence bit; credentials and provider paths never cross.
__automexia_selector_exported() {
  local name=$1 attributes
  if (( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4) )); then
    # Bash 3.2 parses both branches; keep the newer test behind runtime dispatch.
    builtin test -v "$name" || return 1
    case $name in
      DOCKER_CONTEXT) [[ ${DOCKER_CONTEXT@a} == *x* ]] ;;
      DOCKER_HOST) [[ ${DOCKER_HOST@a} == *x* ]] ;;
      AWS_PROFILE) [[ ${AWS_PROFILE@a} == *x* ]] ;;
      AWS_DEFAULT_PROFILE) [[ ${AWS_DEFAULT_PROFILE@a} == *x* ]] ;;
      AWS_REGION) [[ ${AWS_REGION@a} == *x* ]] ;;
      AWS_DEFAULT_REGION) [[ ${AWS_DEFAULT_REGION@a} == *x* ]] ;;
      AZURE_CLOUD_NAME) [[ ${AZURE_CLOUD_NAME@a} == *x* ]] ;;
      CLOUDSDK_ACTIVE_CONFIG_NAME) [[ ${CLOUDSDK_ACTIVE_CONFIG_NAME@a} == *x* ]] ;;
      CLOUDSDK_CORE_PROJECT) [[ ${CLOUDSDK_CORE_PROJECT@a} == *x* ]] ;;
      CLOUDSDK_COMPUTE_REGION) [[ ${CLOUDSDK_COMPUTE_REGION@a} == *x* ]] ;;
      TF_WORKSPACE) [[ ${TF_WORKSPACE@a} == *x* ]] ;;
      AUTOMEXIA_ENV) [[ ${AUTOMEXIA_ENV@a} == *x* ]] ;;
      ENVIRONMENT) [[ ${ENVIRONMENT@a} == *x* ]] ;;
      APP_ENV) [[ ${APP_ENV@a} == *x* ]] ;;
      NODE_ENV) [[ ${NODE_ENV@a} == *x* ]] ;;
      *) return 1 ;;
    esac
  else
    # Bash 3.2 has no attribute expansion. Inspect only nonempty candidates.
    attributes=$(declare -p "$name" 2>/dev/null) || return 1
    [[ $attributes == 'declare -'*x*' '* ]]
  fi
}

__automexia_selector_values=()
__automexia_selector_frames=()
__automexia_selector_ready=0
__automexia_publish_selector_hints() {
  local LC_ALL=C name value index __automexia_frame
  local names=(DOCKER_CONTEXT DOCKER_HOST_PRESENT AWS_PROFILE AWS_DEFAULT_PROFILE AWS_REGION AWS_DEFAULT_REGION AZURE_CLOUD_NAME CLOUDSDK_ACTIVE_CONFIG_NAME CLOUDSDK_CORE_PROJECT CLOUDSDK_COMPUTE_REGION TF_WORKSPACE AUTOMEXIA_ENV ENVIRONMENT APP_ENV NODE_ENV)
  for index in "${!names[@]}"; do
    name=${names[index]}
    value=''
    if [[ $name == DOCKER_HOST_PRESENT ]]; then
      value=0
      if [[ -n ${DOCKER_HOST:-} ]] && __automexia_selector_exported DOCKER_HOST; then
        value=1
      fi
    elif __automexia_selector_exported "$name"; then
      value=${!name:-}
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
  done
  __automexia_selector_ready=1
}

# Startup uses the same complete metadata transaction as prompt replay. The
# cached identity and locations stay together even if the PTY splits the bytes.
printf '\e]1337;SetUserVar=automexia_env_pending=MQ==\a'
printf '%s' "$__automexia_identity_frame"
__automexia_publish_location_hints
__automexia_publish_selector_hints
printf '\e]1337;SetUserVar=automexia_env_pending=MA==\a'

# Match the liquid-hacker reference experience without parsing or rewriting
# terminal output. eza owns the listing and emits Nerd Font codepoints before
# the bytes reach the PTY, which keeps copy/paste, selection, pipes, and
# scrollback honest. Long listings gain a labeled, color-separated table only
# on the interactive path. `command ls` remains an explicit escape hatch, and
# AUTOMEXIA_PLAIN_LS=1 disables the presentation layer before this file loads.
__automexia_find_eza() {
  # Windows PATH folders that WSL appends under /mnt don't hold the Linux eza,
  # and a lookup that misses there crosses into the Windows file system once per
  # folder. Leave them out of this one search.
  local PATH=$PATH
  if [[ -n ${WSL_DISTRO_NAME:-} ]]; then
    local rest=$PATH: entry kept=
    while [[ -n $rest ]]; do
      entry=${rest%%:*}
      rest=${rest#*:}
      [[ -z $entry || $entry == /mnt/[A-Za-z] || $entry == /mnt/[A-Za-z]/* ]] ||
        kept+=${kept:+:}$entry
    done
    [[ -n $kept ]] || return 1
    PATH=$kept
  fi
  command -v eza >/dev/null 2>&1
}
if [[ ${AUTOMEXIA_PLAIN_LS:-0} != 1 ]] && __automexia_find_eza; then
  # Each metadata column has a stable visual role: cyan read bits, gold write
  # bits, green execute bits, violet ownership, blue groups, orange sizes and
  # muted teal dates. DrvFs executable filenames remain neutral because WSL
  # commonly marks every Windows-hosted file executable. User colors win.
  if [[ -z ${EZA_COLORS+x} ]]; then
    export EZA_COLORS='reset:ur=36:uw=93:ux=32:ue=32:gr=36:gw=93:gx=32:tr=36:tw=93:tx=32:su=1;31:sf=1;31:sn=1;33:sb=33:uu=1;94:uR=1;31:un=35:gu=34:gR=31:gn=34:lc=90:lm=39:da=90:hd=1;94:xx=90:di=1;34:fi=39:ex=39:ln=96:or=1;31:pi=33:so=35:bd=33:cd=33:sp=33:mp=34:sc=39:bu=39:do=39:cr=31:co=33:tm=90:cm=90:im=35:vi=35:mu=35:lo=35:ga=32:gm=93:gd=31:gv=36:gt=33:gi=90:gc=1;31:*secret=1;31:*secrets=1;31:*private=1;31:*credentials=1;31:*vault=1;31:*.env=1;31:*.env.*=1;31:*.key=1;31:*.pem=1;31:*config=33:*configs=33:*settings=33:*log=93:*logs=93:*.log=93:*.trace=93:*apps=36:*src=36:*source=36:*lib=36:*librio*=36:*rio-*=36:*corcovado=36:*sugarloaf=36:*teletypewriter=36:*docs=32:*documentation=32:*guides=32:*test=35:*tests=35:*specs=35:*fuzz=35:*fixtures=35:*target=91:*build=91:*dist=91:*out=91:*changes=91:*coverage=91:*assets=95:*public=95:*static=95:*media=95:*images=95:*icons=95:*fonts=95:*node_modules=94:*vendor=94:*packages=94:*deps=94:*.cargo=94:*.git=35:*.github=35:*scripts=36:*tools=36:*shell-integration=36:*ci=36:*data=34:*db=34:*database=34:*storage=34:*migrations=34:*.db=34:*.sqlite=34:*.cache=90:*cache=90:*tmp=90:*temp=90:*backups=90:*infra=34:*infrastructure=34:*terraform=94:*k8s=34:*kubernetes=34:*helm=34:*docker=34:*packaging=33:*Dockerfile=34:*docker-compose*.yml=34:*docker-compose*.yaml=34'
  fi

  # Ubuntu and many user profiles define `ls` aliases before this managed
  # block. Bash expands an alias while parsing a same-named `ls()` function,
  # producing invalid syntax, so clear only the shortcuts Automexia replaces.
  unalias ls l ll la lA tree 2>/dev/null || true
  __automexia_integration_dir=${BASH_SOURCE[0]%/*}
  [[ $__automexia_integration_dir != "${BASH_SOURCE[0]}" ]] || __automexia_integration_dir=.
  __automexia_eza_filter_path="$__automexia_integration_dir/../posix/automexia-eza-filter.pl"
  [[ -r $__automexia_eza_filter_path ]] || \
    __automexia_eza_filter_path="$__automexia_integration_dir/automexia-eza-filter.pl"

  __automexia_run_eza() {
    if [[ -t 1 && -r $__automexia_eza_filter_path ]] && command -v perl >/dev/null 2>&1; then
      # Force presentation while eza writes into the badge filter. The wrapper
      # itself is still TTY-gated, so pipes and redirects retain plain output.
      command eza --icons=always --color=always --width="${COLUMNS:-80}" "$@" |
        perl -CS "$__automexia_eza_filter_path"
      local eza_status=${PIPESTATUS[0]}
      return "$eza_status"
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
        -n ${WSL_DISTRO_NAME:-} && ${__automexia_eza_notice_shown:-0} != 1 ]]; then
  __automexia_eza_notice_shown=1
  builtin printf '%s\n' 'Automexia warning: eza is missing. Install it in this WSL distribution for file icons.' >&2 || :
fi
unset -f __automexia_find_eza

# A directory name is attacker-controlled: a cloned repository or an unpacked
# archive can contain one with an ESC or BEL byte, which would end an OSC
# sequence early and let the rest run as terminal output. Everything below
# therefore encodes or removes control bytes before a path, host or user name
# reaches the terminal. Builtins only, and plain text costs one pattern test.

# Percent-encode every byte of $1 that RFC 3986 does not keep literal and store
# the result in __automexia_osc7_path. `/` stays literal, so the path keeps its
# shape, and `;`, `?`, `#` and `%` can no longer truncate or misread it.
__automexia_osc7_encode() {
  local LC_ALL=C value=$1 index length encoded='' character code
  if [[ $value != *[!A-Za-z0-9/._~:-]* ]]; then
    __automexia_osc7_path=$value
    return 0
  fi
  length=${#value}
  for (( index = 0; index < length; index++ )); do
    character=${value:index:1}
    case $character in
      [A-Za-z0-9/._~:-]) encoded+=$character ;;
      *)
        # A leading quote makes printf report the character's code; the mask
        # keeps the byte where a C library maps high bytes to a private range.
        printf -v code '%d' "'$character"
        printf -v code '%%%02X' "$(( code & 255 ))"
        encoded+=$code
        ;;
    esac
  done
  __automexia_osc7_path=$encoded
}

# Store $1 in __automexia_clean with every control character replaced by $2.
# C0 and DEL are removed by byte, which cannot split a multi-byte character.
# C1 controls are two-byte characters in UTF-8, so the shell's own locale
# removes those.
__automexia_sanitize_text() {
  __automexia_clean=$1
  [[ $__automexia_clean == *[[:cntrl:]]* ]] || return 0
  __automexia_strip_c0 "$__automexia_clean" "$2"
  __automexia_clean=${__automexia_clean//[[:cntrl:]]/$2}
}

__automexia_strip_c0() {
  local LC_ALL=C
  __automexia_clean=${1//[$'\001'-$'\037'$'\177']/$2}
}

__automexia_osc7() {
  local host=${HOSTNAME:-localhost}
  # A host name never holds a control byte or a slash; dropping them keeps a
  # damaged value from shifting where the path begins.
  __automexia_sanitize_text "$host" ''
  host=${__automexia_clean//\//}
  __automexia_osc7_encode "$PWD"
  printf '\e]7;file://%s%s\a' "${host:-localhost}" "$__automexia_osc7_path"
}

__automexia_title() {
  local user=${USER:-user} host=${HOSTNAME:-host} directory
  __automexia_sanitize_text "$user" ''
  user=$__automexia_clean
  __automexia_sanitize_text "$host" ''
  host=$__automexia_clean
  __automexia_sanitize_text "$PWD" ''
  directory=$__automexia_clean
  # Keep the terminal's raw title useful for passive WSL/session detection.
  printf '\e]2;%s@%s: %s\a' "$user" "$host" "$directory"
}

__automexia_print_colored_path() {
  # The path is printed into the prompt as text, so a control character in a
  # directory name would otherwise run as a terminal sequence at every prompt.
  # Show it as `?` instead, the way shells render unprintable prompt bytes.
  __automexia_sanitize_text "$1" '?'
  local remaining=$__automexia_clean component separators color parent_index=0
  local first_component=1
  local root_color=$'\e[34m'
  local parent_cyan=$'\e[36m'
  local parent_violet=$'\e[35m'
  local parent_blue=$'\e[94m'
  local leaf_color=$'\e[32m'
  local separator_color=$'\e[90m'
  local reset_color=$'\e[0m'

  # Builtins only: path styling must never add a process to the prompt hot
  # path. Separator runs are emitted literally, so copied text remains exact.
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

__automexia_capture_status() {
  __automexia_command_status=$?
  # An empty Enter starts another prompt, not a command. Close the legacy
  # preexec latch before any user PROMPT_COMMAND hooks run.
  __automexia_prompt_is_active=0
  # The user's first prompt hook still observes the command's exit status.
  return "$__automexia_command_status"
}

# Readline measures the prompt in the shell's character set, but the terminal
# always reads UTF-8. Outside a UTF-8 locale it would count the lambda's two
# bytes as two columns and redraw a long command line over its first row. There,
# hide the first byte from the count: the terminal receives the same bytes. Only
# Automexia's own lambda is rewritten, whatever a user or tool added around it.
#
# A prompt tool such as Starship rebuilds PS1 before every prompt, after this
# file set it. Without the keep-shell-prompt setting the prompt is Automexia's,
# so it is set again when the lambda is gone. What a tool puts around the
# lambda, such as the name of a virtual environment, stays.
__automexia_fit_prompt_glyph() {
  # A three-byte UTF-8 character has length one only in a UTF-8 locale.
  local probe=$'\xE2\x82\xAC' color='\[\e[36m' from to swap
  from=$color'\]'$'\xCE\xBB' to=$color$'\xCE''\]'$'\xBB'
  if (( ${#probe} == 1 )); then
    swap=$from from=$to to=$swap
  fi
  # Nearly every prompt already has the right form and pays no locale switch.
  [[ ${PS1-} != *"$to"* ]] || return 0
  # Match bytes: the split form is not valid UTF-8.
  local LC_ALL=C
  if [[ ${PS1-} == *"$from"* ]]; then
    PS1=${PS1%%"$from"*}$to${PS1#*"$from"}
    return 0
  fi
  PS1=$to'\[\e[0m\] \[\e]133;B\a\]'
  # Bash before 4.4 arms its preexec latch from PS1.
  [[ -z ${__automexia_preexec_from_ps1:-} ]] || PS1=$__automexia_arm$PS1
}

# Zero in value, so Readline draws nothing while it arms the latch.
__automexia_arm='\[\e[0;$((__automexia_prompt_is_active=1,0))m\]'

# Keep the person's prompt and mark where it starts and where input begins.
# Their hooks may rebuild PS1 on every prompt or set it only once, so earlier
# start marks are removed before the new one is added.
__automexia_mark_own_prompt() {
  local start='\[\e]133;A;aid=' finish='\[\e]133;B\a\]' head tail
  while [[ ${PS1-} == *"$start"* ]]; do
    head=${PS1%%"$start"*}
    tail=${PS1#*"$start"}
    PS1=$head${tail#*'\a\]'}
  done
  [[ ${PS1-} == *"$finish"* ]] || PS1=${PS1-}$finish
  PS1=$start$__automexia_prompt_generation'\a\]'$PS1
  # Bash before 4.4 arms its preexec latch from PS1, which a hook may rebuild.
  [[ -z ${__automexia_preexec_from_ps1:-} || $PS1 == *"$__automexia_arm"* ]] ||
    PS1=$__automexia_arm$PS1
}

__automexia_pre_prompt() {
  # User prompt hooks may succeed after a failed command. Retain the command
  # status captured before those hooks, and consume it once per prompt.
  local status=${__automexia_command_status:-$?}
  unset __automexia_command_status
  printf '\e]1337;SetUserVar=automexia_env_pending=MQ==\a'
  printf '%s' "$__automexia_identity_frame"
  __automexia_publish_location_hints
  __automexia_publish_selector_hints
  printf '\e]1337;SetUserVar=automexia_env_pending=MA==\a'
  printf '\e[0m\e]133;D;%s\a' "$status"
  __automexia_osc7
  __automexia_title
  ((__automexia_prompt_generation += 1))
  # Bash before 4.4 arms its preexec latch from PS1 instead, once Readline shows
  # the prompt and every prompt hook has finished. Arming it here would make any
  # simple command that still follows this function in PROMPT_COMMAND (the
  # trailing `:` of this entry, or a user's own hook) look like a typed command
  # and emit a second command boundary before the prompt is even drawn.
  [[ -n ${__automexia_preexec_from_ps1:-} ]] || __automexia_prompt_is_active=1
  if [[ -n $__automexia_keep_prompt ]]; then
    printf '\e]1337;SetUserVar=automexia_prompt_active=MQ==\a'
    __automexia_mark_own_prompt
    return "$status"
  fi
  # Automexia owns the stable context spacer and complete path rows. Readline
  # owns only the lambda, editable command, and cursor row, so its delayed
  # SIGWINCH repaint cannot erase or duplicate the terminal-owned path.
  printf '\e]1337;SetUserVar=automexia_prompt_active=MQ==\a\e]133;A;aid=%s\a \n' \
    "$__automexia_prompt_generation"
  printf '\e]133;P;k=c;aid=%s\a' "$__automexia_prompt_generation"
  __automexia_print_colored_path "$PWD"
  printf '\n'
  printf '\e]133;P;k=c;aid=%s\a' "$__automexia_prompt_generation"
  __automexia_fit_prompt_glyph
  return "$status"
}

# Preserve a user's PROMPT_COMMAND rather than replacing it. Bash 5 may expose
# it as either a string or array; normalize only the common string case and do
# no external work on the prompt hot path.
# Keep each Automexia hook on the left of && so forwarding a nonzero command
# status to the next hook cannot trigger errexit or a second ERR trap.
__automexia_pc_capture='__automexia_capture_status && :'
__automexia_pc_prompt='__automexia_pre_prompt && :'
# shellcheck disable=SC2178 # The two runtime variants are handled explicitly.
# Whether PROMPT_COMMAND is an array decides how the prompt hooks attach. Bash
# 4.4 reports that through an attribute query without a subshell; older shells
# print the declaration, which costs one.
__automexia_pc_kind=
if (( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4) )); then
  [[ -z ${PROMPT_COMMAND+set} ]] || {
    case ${PROMPT_COMMAND@a} in *a*) __automexia_pc_kind='declare -a' ;; esac
  }
else
  __automexia_pc_kind=$(declare -p PROMPT_COMMAND 2>/dev/null)
fi
case $__automexia_pc_kind in
  'declare -a'*)
  __automexia_has_pc=0
  __automexia_has_capture=0
  for __automexia_pc_index in "${!PROMPT_COMMAND[@]}"; do
    case ${PROMPT_COMMAND[__automexia_pc_index]} in
      "$__automexia_pc_prompt") __automexia_has_pc=1 ;;
      "$__automexia_pc_capture") __automexia_has_capture=1 ;;
      __automexia_pre_prompt)
        PROMPT_COMMAND[__automexia_pc_index]=$__automexia_pc_prompt
        __automexia_has_pc=1 ;;
      __automexia_capture_status)
        PROMPT_COMMAND[__automexia_pc_index]=$__automexia_pc_capture
        __automexia_has_capture=1 ;;
    esac
  done
  # Capture first without changing the status seen by existing hooks; emit
  # metadata only after the user hooks have completed.
  (( __automexia_has_capture )) || PROMPT_COMMAND=("$__automexia_pc_capture" "${PROMPT_COMMAND[@]}")
  (( __automexia_has_pc )) || PROMPT_COMMAND+=("$__automexia_pc_prompt")
  unset __automexia_has_pc __automexia_has_capture __automexia_pc_index
;;
  *)
  __automexia_pc_string=${PROMPT_COMMAND[0]:-}
  # A pending legacy installer is reattached after the prompt hooks below.
  __automexia_pc_string=${__automexia_pc_string#'__automexia_legacy_install && :;'}
  __automexia_pc_string=${__automexia_pc_string#'__automexia_legacy_install;'}
  case ";${__automexia_pc_string};" in
    *";$__automexia_pc_prompt;"*) ;;
    *';__automexia_pre_prompt;') __automexia_pc_string+=' && :' ;;
    ';;') __automexia_pc_string=$__automexia_pc_prompt ;;
    *)
      # Avoid creating `;;` when an existing string hook already ends in a
      # semicolon. `eval "$PROMPT_COMMAND"` must remain valid Bash syntax.
      __automexia_pc_string="${__automexia_pc_string%';'};$__automexia_pc_prompt"
      ;;
  esac
  case $__automexia_pc_string in
    "$__automexia_pc_capture;"*) ;;
    *) __automexia_pc_string="$__automexia_pc_capture;${__automexia_pc_string#__automexia_capture_status;}" ;;
  esac
  if [[ ${PROMPT_COMMAND[0]:-} != "$__automexia_pc_string" ]]; then
    # This branch only runs when PROMPT_COMMAND is not an array.
    # shellcheck disable=SC2178
    PROMPT_COMMAND=$__automexia_pc_string
  fi
  unset __automexia_pc_string
  ;;
esac
unset __automexia_pc_kind
unset __automexia_pc_capture __automexia_pc_prompt

# Readline owns only the short lambda/input row. The path was already emitted
# by `__automexia_pre_prompt` as terminal-owned content.
# shellcheck disable=SC2016 # Readline evaluates the arithmetic at prompt time.
__automexia_ps0='\[\e[0;$((__automexia_prompt_is_active=0))m\]\[\e]1337;SetUserVar=automexia_prompt_active=MA==\a\]\[\e]133;C\a\]'
if [[ -z $__automexia_keep_prompt ]]; then
  PS1='\[\e[36m\]'$'\xCE\xBB''\[\e[0m\] \[\e]133;B\a\]'
else
  # A kept prompt may time commands through PS0, so add to it, once.
  __automexia_user_ps0=${PS0-}
  __automexia_ps0=${__automexia_user_ps0//"$__automexia_ps0"/}$__automexia_ps0
  unset __automexia_user_ps0
fi
PS0=$__automexia_ps0
unset __automexia_ps0

# CP1 completion remains a separate managed adapter so disabling or removing it
# cannot affect prompt, history, listing, or editor ownership.
__automexia_completion_adapter="${BASH_SOURCE[0]%/*}/automexia-completion.bash"
[[ -r $__automexia_completion_adapter ]] || \
  __automexia_completion_adapter="${BASH_SOURCE[0]%/*}/../completion/bash/automexia-completion.bash"
if [[ -r $__automexia_completion_adapter ]]; then
  # shellcheck source=/dev/null
  . "$__automexia_completion_adapter"
fi
unset __automexia_completion_adapter
# CP3.1 persistent aliases are loaded from one immutable, content-addressed
# generation. The hook never regenerates state and never executes a provider.
if [[ -z ${__automexia_alias_loader_initialized+x} ]]; then
  __automexia_alias_loader_initialized=1
  if [[ -n ${AUTOMEXIA_CONFIG_HOME:-} ]]; then
    __automexia_alias_config_root=$AUTOMEXIA_CONFIG_HOME
  elif [[ ${OSTYPE:-} == darwin* ]]; then
    __automexia_alias_config_root="$HOME/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal"
  else
    __automexia_alias_config_root=${XDG_CONFIG_HOME:-$HOME/.config}/automexia
  fi
  __automexia_alias_root=$__automexia_alias_config_root/generated/aliases
  __automexia_alias_state=uninitialized
  __automexia_alias_reason=
  __automexia_alias_generation=
  __automexia_alias_loaded_path=
  __automexia_alias_record_kinds=() __automexia_alias_record_names=() __automexia_alias_record_definitions=()
  __automexia_alias_collisions=

  __automexia_alias_hash_stream() {
    local output
    if command -v sha256sum >/dev/null 2>&1; then
      output=$(command sha256sum) || return 1
      printf '%s\n' "${output%% *}"
    elif command -v shasum >/dev/null 2>&1; then
      output=$(command shasum -a 256) || return 1
      printf '%s\n' "${output%% *}"
    elif command -v openssl >/dev/null 2>&1; then
      output=$(command openssl dgst -sha256) || return 1
      printf '%s\n' "${output##* }"
    else
      return 127
    fi
  }

  __automexia_alias_hash_file() {
    local file=$1 output
    if command -v sha256sum >/dev/null 2>&1; then
      output=$(command sha256sum -- "$file") || return 1
      printf '%s\n' "${output%% *}"
    elif command -v shasum >/dev/null 2>&1; then
      output=$(command shasum -a 256 -- "$file") || return 1
      printf '%s\n' "${output%% *}"
    elif command -v openssl >/dev/null 2>&1; then
      output=$(command openssl dgst -sha256 "$file") || return 1
      printf '%s\n' "${output##* }"
    else
      return 127
    fi
  }

  __automexia_alias_verify_entries() {
    local output line kind maximum path mode size numeric_mode count=0 bsd_mode=0
    local paths=() kinds=() maxima=()
    while (( $# )); do
      (( $# >= 3 )) || return 1
      kind=$1 maximum=$2 path=$3
      shift 3
      [[ $kind == D || $kind == F ]] || return 1
      paths+=("$path") kinds+=("$kind") maxima+=("$maximum")
    done
    # Both stat dialects default to lstat. Check type and permissions from the
    # same result, including rejection of symlinks, without probing each twice.
    output=$(exec stat -c '%f %s' -- "${paths[@]}" 2>/dev/null) || {
      bsd_mode=1
      output=$(exec stat -f '%p %z' "${paths[@]}" 2>/dev/null) || return 1
    }
    while [[ -n $output ]]; do
      line=${output%%$'\n'*}
      if [[ $output == *$'\n'* ]]; then output=${output#*$'\n'}; else output=''; fi
      mode=${line%% *} size=${line#* }
      (( count < ${#paths[@]} )) || return 1
      [[ $size =~ ^[0-9]{1,18}$ ]] || return 1
      if (( bsd_mode )); then
        [[ $mode =~ ^[0-7]{5,7}$ ]] || return 1
        numeric_mode=$((8#$mode))
      else
        [[ $mode =~ ^[0-9a-fA-F]{4,6}$ ]] || return 1
        numeric_mode=$((16#$mode))
      fi
      (( (numeric_mode & 077) == 0 )) || return 1
      if [[ ${kinds[$count]} == D ]]; then
        (( (numeric_mode & 0170000) == 0040000 )) || return 1
      else
        (( (numeric_mode & 0170000) == 0100000 && 10#$size <= maxima[count] )) || return 1
      fi
      count=$((count + 1))
    done
    (( count == ${#paths[@]} ))
  }

  __automexia_alias_hash_pair() {
    local output line digest openssl_format=0
    __automexia_alias_hash_pair_reply=()
    if command -v sha256sum >/dev/null 2>&1; then
      output=$(exec sha256sum -- "$1" "$2") || return 1
    elif command -v shasum >/dev/null 2>&1; then
      output=$(exec shasum -a 256 -- "$1" "$2") || return 1
    elif command -v openssl >/dev/null 2>&1; then
      output=$(exec openssl dgst -sha256 "$1" "$2") || return 1
      openssl_format=1
    else
      return 127
    fi
    while [[ -n $output ]]; do
      line=${output%%$'\n'*}
      if [[ $output == *$'\n'* ]]; then output=${output#*$'\n'}; else output=''; fi
      if (( openssl_format )); then digest=${line##* }; else digest=${line%% *}; fi
      [[ $digest =~ ^[0-9a-f]{64}$ ]] || return 1
      __automexia_alias_hash_pair_reply+=("$digest")
    done
    (( ${#__automexia_alias_hash_pair_reply[@]} == 2 ))
  }

  __automexia_alias_consent() {
    local requested=$1 entry name fingerprint
    REPLY=
    local old_ifs=$IFS
    IFS=,
    for entry in $__automexia_alias_candidate_overrides; do
      IFS=:
      read -r name fingerprint extra <<<"$entry"
      IFS=,
      if [[ $name == "$requested" && -z $extra &&
            $fingerprint =~ ^[0-9a-f]{64}$ ]]; then
        REPLY=$fingerprint
        IFS=$old_ifs
        return 0
      fi
    done
    IFS=$old_ifs
    return 1
  }

  __automexia_alias_current_definition() {
    local kind=$1 name=$2
    case $kind in
      A)
        builtin alias -- "$name" >/dev/null 2>&1 || return 1
        if (( BASH_VERSINFO[0] >= 4 )); then
          REPLY=${BASH_ALIASES[$name]}
        else
          REPLY=$(builtin alias -- "$name" 2>/dev/null) || return 1
          REPLY=${REPLY#*=} REPLY=${REPLY#\'} REPLY=${REPLY%\'}
        fi
        ;;
      F) REPLY=$(declare -f -- "$name" 2>/dev/null) || return 1 ;;
      *) return 1 ;;
    esac
  }

  __automexia_alias_owned_public() {
    local requested=$1 index REPLY
    for (( index=0; index < ${#__automexia_alias_record_names[@]}; index++ )); do
      [[ ${__automexia_alias_record_kinds[$index]} == A && ${__automexia_alias_record_names[$index]} == "$requested" ]] || continue
      __automexia_alias_current_definition A "$requested" || return 1
      [[ $REPLY == "${__automexia_alias_record_definitions[$index]}" ]]
      return
    done
    return 1
  }

  __automexia_alias_runtime_fingerprint() {
    local requested=$1 kind path
    kind=$(builtin type -t -- "$requested" 2>/dev/null) || return 1
    case $kind in
      file)
        path=$(builtin type -P -- "$requested" 2>/dev/null) || return 1
        [[ -f $path && ! -L $path ]] || return 1
        __automexia_alias_hash_file "$path"
        ;;
      builtin)
        printf '%s' "bash|Builtin|$requested|shell-builtin" |
          __automexia_alias_hash_stream
        ;;
      *)
        return 1
        ;;
    esac
  }

  __automexia_alias_prepare() {
    local pointer manifest manifest_hash line count=0 tag
    local fields=()
    local manifest_lines=0 manifest_valid=1
    local manifest_contents=''
    local name expected actual kind old_ifs pointer_data=''

    __automexia_alias_reason=
    __automexia_alias_collisions=
    __automexia_alias_candidate_generation=
    __automexia_alias_candidate_path=
    __automexia_alias_candidate_names=
    __automexia_alias_candidate_overrides=

    [[ $__automexia_alias_config_root == /* &&
       ${#__automexia_alias_config_root} -le 4096 ]] || {
      __automexia_alias_state=unsafe-path
      __automexia_alias_reason="config-root"
      return 1
    }
    pointer=$__automexia_alias_root/current
    [[ -f $pointer && ! -L $pointer ]] || {
      __automexia_alias_state=uninitialized
      __automexia_alias_reason=current
      return 1
    }
    # Read at most 81 bytes, including newlines; a NUL or hitting the limit is
    # invalid. Permission checks follow before any manifest/artifact is read.
    if LC_ALL=C IFS= read -r -d '' -n 81 pointer_data <"$pointer"; then
      __automexia_alias_state=tampered
      __automexia_alias_reason="current-lines"
      return 1
    fi
    __automexia_alias_candidate_generation=${pointer_data%$'\n'}
    [[ $pointer_data == "$__automexia_alias_candidate_generation"$'\n' ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason=current-format
      return 1
    }
    if [[ $__automexia_alias_candidate_generation == disabled ]]; then
      __automexia_alias_verify_entries \
        D 0 "$__automexia_alias_config_root/generated" D 0 "$__automexia_alias_root" \
        D 0 "$__automexia_alias_root/generations" F 9 "$pointer" || {
        __automexia_alias_state=unsafe-permissions
        __automexia_alias_reason=current
        return 1
      }
      __automexia_alias_state=disabled
      return 1
    fi
    [[ $__automexia_alias_candidate_generation =~ ^[0-9a-f]{64}$ ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason="current-format"
      return 1
    }

    __automexia_alias_candidate_directory="$__automexia_alias_root/generations/$__automexia_alias_candidate_generation"
    __automexia_alias_candidate_shell_directory="$__automexia_alias_candidate_directory/bash"
    __automexia_alias_candidate_path="$__automexia_alias_candidate_shell_directory/automexia-aliases.bash"
    manifest=$__automexia_alias_candidate_directory/generation.manifest
    __automexia_alias_verify_entries \
      D 0 "$__automexia_alias_config_root/generated" D 0 "$__automexia_alias_root" \
      D 0 "$__automexia_alias_root/generations" F 65 "$pointer" \
      D 0 "$__automexia_alias_candidate_directory" D 0 "$__automexia_alias_candidate_shell_directory" \
      F 65536 "$manifest" F 1114112 "$__automexia_alias_candidate_path" || {
      __automexia_alias_state=tampered
      __automexia_alias_reason="generation-directory"
      return 1
    }
    __automexia_alias_hash_pair "$manifest" "$__automexia_alias_candidate_path" || {
      __automexia_alias_state=unavailable
      __automexia_alias_reason=sha256
      return 1
    }
    manifest_hash=${__automexia_alias_hash_pair_reply[0]}
    [[ $manifest_hash == "$__automexia_alias_candidate_generation" ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason="manifest-digest"
      return 1
    }
    # Bound the read itself, including if the file grows after stat. Bash 3.2
    # supports this builtin; NUL bytes and reaching the byte ceiling are invalid.
    if LC_ALL=C IFS= read -r -d '' -n 65537 manifest_contents <"$manifest"; then
      __automexia_alias_state=tampered
      __automexia_alias_reason="manifest-file"
      return 1
    fi
    while [[ -n $manifest_contents ]]; do
      [[ $manifest_contents == *$'\n'* ]] || { manifest_valid=0; break; }
      line=${manifest_contents%%$'\n'*}
      manifest_contents=${manifest_contents#*$'\n'}
      manifest_lines=$((manifest_lines + 1))
      case $manifest_lines in
        1) [[ $line == automexia-alias-generation-v1 ]] || manifest_valid=0 ;;
        2) [[ $line == schema=1 ]] || manifest_valid=0 ;;
        3) [[ $line =~ ^source-revision=(0|[1-9][0-9]*)$ ]] || manifest_valid=0 ;;
        4) [[ $line =~ ^source-digest=[0-9a-f]{64}$ ]] || manifest_valid=0 ;;
        5) [[ $line == generator=automexia-devops/0.4.0 ]] || manifest_valid=0 ;;
        6) [[ $line == 'shell=powershell|'* ]] || manifest_valid=0 ;;
        7)
          [[ $line == 'shell=bash|'* ]] || manifest_valid=0
          count=$((count + 1))
          # A here-string makes read consume this record one byte at a time.
          # Split the already bounded buffer with builtins instead.
          while [[ $line == *'|'* && ${#fields[@]} -lt 8 ]]; do
            fields+=("${line%%|*}")
            line=${line#*|}
          done
          fields+=("$line")
          (( ${#fields[@]} == 8 )) || { manifest_valid=0; break; }
          tag=${fields[0]}
          __automexia_alias_candidate_file=${fields[1]}
          __automexia_alias_candidate_sha=${fields[2]}
          __automexia_alias_candidate_artifact=${fields[3]}
          __automexia_alias_candidate_ready=${fields[4]}
          __automexia_alias_candidate_decisions=${fields[5]}
          __automexia_alias_candidate_names=${fields[6]}
          __automexia_alias_candidate_overrides=${fields[7]}
          ;;
        8) [[ $line == 'shell=zsh|'* ]] || manifest_valid=0 ;;
        9) [[ $line == 'shell=fish|'* ]] || manifest_valid=0 ;;
        10) [[ $line == 'shell=cmd|'* ]] || manifest_valid=0 ;;
        *) manifest_valid=0; break ;;
      esac
    done
    [[ $manifest_lines -eq 10 && $manifest_valid -eq 1 &&
       $count -eq 1 && $tag == shell=bash &&
       $__automexia_alias_candidate_file == automexia-aliases.bash &&
       $__automexia_alias_candidate_sha =~ ^[0-9a-f]{64}$ &&
       $__automexia_alias_candidate_artifact =~ ^[0-9a-f]{64}$ &&
       $__automexia_alias_candidate_ready =~ ^[0-9]+$ &&
       $__automexia_alias_candidate_decisions =~ ^[0-9]+$ ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason="manifest-shell"
      return 1
    }

    actual=${__automexia_alias_hash_pair_reply[1]}
    [[ $actual == "$__automexia_alias_candidate_sha" ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason="artifact-digest"
      return 1
    }

    count=0
    old_ifs=$IFS
    IFS=,
    for name in $__automexia_alias_candidate_names; do
      [[ $name =~ ^[a-z][a-z0-9-]{1,31}$ ]] || {
        IFS=$old_ifs
        __automexia_alias_state=tampered
        __automexia_alias_reason="alias-name"
        return 1
      }
      count=$((count + 1))
      if builtin type -t -- "$name" >/dev/null 2>&1 &&
         ! __automexia_alias_owned_public "$name"; then
        if ! __automexia_alias_consent "$name"; then
          __automexia_alias_collisions="${__automexia_alias_collisions}${__automexia_alias_collisions:+,}$name"
          continue
        fi
        expected=$REPLY
        actual=$(__automexia_alias_runtime_fingerprint "$name") || actual=
        if [[ $actual != "$expected" ]]; then
          __automexia_alias_collisions="${__automexia_alias_collisions}${__automexia_alias_collisions:+,}$name"
        fi
      fi
    done
    IFS=$old_ifs
    [[ $count -eq $__automexia_alias_candidate_ready ]] || {
      __automexia_alias_state=tampered
      __automexia_alias_reason="binding-count"
      return 1
    }
    [[ -z $__automexia_alias_collisions ]] || {
      __automexia_alias_state=collision
      __automexia_alias_reason="native-wins"
      return 1
    }
    return 0
  }

  __automexia_alias_activate_candidate() {
    local name target old_ifs REPLY
    # shellcheck source=/dev/null
    . "$__automexia_alias_candidate_path" || return 1
    __automexia_alias_record_kinds=() __automexia_alias_record_names=() __automexia_alias_record_definitions=()
    old_ifs=$IFS
    IFS=,
    for name in $__automexia_alias_candidate_names; do
      __automexia_alias_current_definition A "$name" || {
        IFS=$old_ifs
        return 1
      }
      __automexia_alias_record_kinds+=(A)
      __automexia_alias_record_names+=("$name")
      __automexia_alias_record_definitions+=("$REPLY")
      target=$REPLY
      if [[ $target =~ ^_automexia_cp3_[0-9a-f]{16}$ ]] &&
         declare -f -- "$target" >/dev/null 2>&1; then
        __automexia_alias_current_definition F "$target" || {
          IFS=$old_ifs
          return 1
        }
        __automexia_alias_record_kinds+=(F)
        __automexia_alias_record_names+=("$target")
        __automexia_alias_record_definitions+=("$REPLY")
      fi
    done
    IFS=$old_ifs
    __automexia_alias_generation=$__automexia_alias_candidate_generation
    __automexia_alias_loaded_path=$__automexia_alias_candidate_path
    __automexia_alias_state=ready
    __automexia_alias_reason=
    return 0
  }

  automexia_aliases_reload() {
    local old_generation=$__automexia_alias_generation
    local old_path=$__automexia_alias_loaded_path
    local old_kinds=("${__automexia_alias_record_kinds[@]}")
    local old_names=("${__automexia_alias_record_names[@]}")
    local old_definitions=("${__automexia_alias_record_definitions[@]}")
    local kind name index REPLY

    if ! __automexia_alias_prepare; then
      [[ -n $old_generation ]] && __automexia_alias_reason="reload-$__automexia_alias_state-lkg"
      return 1
    fi
    [[ $__automexia_alias_candidate_generation != "$old_generation" ]] || {
      __automexia_alias_state=ready
      return 0
    }
    for (( index=0; index < ${#old_names[@]}; index++ )); do
      kind=${old_kinds[$index]} name=${old_names[$index]}
      __automexia_alias_current_definition "$kind" "$name" || {
        __automexia_alias_state=reload-conflict
        __automexia_alias_reason="definition-changed"
        return 1
      }
      [[ $REPLY == "${old_definitions[$index]}" ]] || {
        __automexia_alias_state=reload-conflict
        __automexia_alias_reason="definition-changed"
        return 1
      }
    done

    for (( index=0; index < ${#old_names[@]}; index++ )); do
      kind=${old_kinds[$index]} name=${old_names[$index]}
      case $kind in
        A) builtin unalias -- "$name" ;;
        F) unset -f -- "$name" ;;
      esac
    done
    if __automexia_alias_activate_candidate; then
      return 0
    fi

    # The private generation path was already bounded and digest-verified.
    # shellcheck disable=SC1090
    [[ -n $old_path && -f $old_path && ! -L $old_path ]] && . "$old_path"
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
    printf 'state=%s generation=%s collisions=%s reason=%s\n' \
      "$__automexia_alias_state" \
      "${__automexia_alias_generation:-none}" \
      "${__automexia_alias_collisions:-none}" \
      "${__automexia_alias_reason:-none}"
  }

  if __automexia_alias_prepare; then
    __automexia_alias_activate_candidate || {
      __automexia_alias_state=activation-failed
      __automexia_alias_reason=source
    }
  fi
fi

# Bash before 4.4 has no PS0. Emit the same command boundary from DEBUG once
# per accepted command line, without changing Readline bindings or executing
# BASH_COMMAND. Keep an existing user DEBUG action in its native trap context.
# shellcheck disable=SC2178 # Legacy Bash executes PROMPT_COMMAND as a string.
if (( BASH_VERSINFO[0] < 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] < 4) )); then
  # Arm only when Readline displays PS1, after every user prompt hook.
  # The zero-valued arithmetic preserves the reset SGR and stays in-process.
  # __automexia_pre_prompt must not arm the latch earlier; see its comment.
  __automexia_preexec_from_ps1=1
  PS1=$__automexia_arm$PS1
  __automexia_legacy_preexec() {
    local status=$?
    if [[ ${__automexia_prompt_is_active:-0} == 1 &&
          ${BASH_SUBSHELL:-0} == 0 && ${#FUNCNAME[@]} == 1 &&
          $BASH_COMMAND != __automexia_capture_status ]]; then
      __automexia_prompt_is_active=0
      printf '\e[0m\e]1337;SetUserVar=automexia_prompt_active=MA==\a\e]133;C\a'
    fi
    return "$status"
  }
  __automexia_legacy_install() {
    local status=$? declaration action='' canonical
    local prefix="trap -- '" suffix="' DEBUG" escaped_quote="'\\''"
    PROMPT_COMMAND=${PROMPT_COMMAND#'__automexia_legacy_install && :;'}
    __automexia_prompt_is_active=0
    # A traced user hook can print before trap -p. Route only the builtin's
    # declaration through the capture FD; restore all descriptors on return.
    declaration=$( { builtin trap -p DEBUG >&3; } 3>&1 1>/dev/null )
    if [[ -n $declaration ]]; then
      [[ $declaration == "$prefix"*"$suffix" ]] || return "$status"
      action=${declaration#"$prefix"}
      action=${action%"$suffix"}
      action=${action//"$escaped_quote"/"'"}
      # Require canonical single-quote serialization. Never evaluate captured
      # text: even a DEBUG hook's diagnostic output can contain command input.
      canonical=${action//"'"/"$escaped_quote"}
      [[ $declaration == "$prefix$canonical$suffix" ]] || return "$status"
    fi
    case $action in
      '__automexia_legacy_preexec && :;'*) ;; # Re-sourcing never wraps the hook twice.
      *)
        action=${action#__automexia_legacy_preexec;}
        builtin trap -- "__automexia_legacy_preexec && :;${action:-:}" DEBUG
        ;;
    esac
    return "$status"
  }
  # Install after startup has returned. The trace attribute preserves the
  # caller's DEBUG trap across this function without changing shell options.
  builtin declare -ft __automexia_legacy_install
  case ${PROMPT_COMMAND[0]} in
    '__automexia_legacy_install && :;'*) ;;
    *) PROMPT_COMMAND="__automexia_legacy_install && :;${PROMPT_COMMAND[0]}" ;;
  esac
fi
