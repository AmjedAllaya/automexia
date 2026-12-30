# Automexia shell integration — metadata + unified prompt/editor colors only.
# Native filesystem icons are added through PowerShell's formatting layer.
# Interactive `cmd`/`cmd.exe` launches are kept inside the current Automexia PTY
# and initialized by the dedicated CMD integration. Explicit cmd arguments are
# passed to the native executable unchanged.
if (($env:TERM_PROGRAM -eq 'Automexia' -or $env:AUTOMEXIA_SHELL_INTEGRATION -eq '1') -and -not $global:AutomexiaShellIntegrationLoaded) {
    $global:AutomexiaShellIntegrationLoaded = $true
    $script:AutomexiaEsc = [char]27
    $script:AutomexiaBel = [char]7
    [uint64]$script:AutomexiaPromptGeneration = 0
    $script:AutomexiaCommandAwaitingCompletion = $false
    $script:AutomexiaWslInputOption = ''
    $script:AutomexiaWslShutdownOption = ''
    $script:AutomexiaCachedPromptPath = $null
    $script:AutomexiaCachedStyledPromptPath = ''
    $script:AutomexiaWrappedNativeExitCode = $null
    # The keep-shell-prompt setting: leave the person's own prompt in place and
    # only add the command marks around it. Their profile has already run.
    $script:AutomexiaKeepPrompt = $env:AUTOMEXIA_KEEP_PROMPT -eq '1'
    $script:AutomexiaPromptStyle = if ($script:AutomexiaKeepPrompt) { 'b3du' } else { '' }
    $script:AutomexiaUserPrompt = if ($script:AutomexiaKeepPrompt) { ${function:prompt} }

    $env:COLORTERM = 'truecolor'
    $env:TERM_PROGRAM = 'Automexia'
    $env:AUTOMEXIA_SHELL_INTEGRATION = '1'

    if ($env:AUTOMEXIA_AMX -ne '0' -and
        -not (Test-Path Alias:amx) -and -not (Test-Path Function:amx)) {
        function global:amx {
            # Application discovery is deferred until the user invokes amx.
            $existing = Get-Command amx -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
            $program = if ($existing) { $existing.Source } else { $env:AUTOMEXIA_CLI }
            $consoleLauncher = $null -ne $existing
            if (-not $program) {
                $installed = Get-Command automexia -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
                if ($installed) { $program = $installed.Source }
            }
            # Native verbatim paths must bypass PowerShell provider drives.
            if (-not $program -or -not ([System.IO.File]::Exists($program))) {
                $global:LASTEXITCODE = 127
                Write-Error 'amx: Automexia command unavailable; reopen a current Automexia session.'
                return
            }
            if (-not $consoleLauncher) {
                $programDirectory = [System.IO.Path]::GetDirectoryName($program)
                if ($programDirectory) {
                    $candidate = [System.IO.Path]::Combine($programDirectory, 'amx.exe')
                    if ([System.IO.File]::Exists($candidate)) {
                        $program = $candidate
                        $consoleLauncher = $true
                    }
                }
            }
            # Only the shell can change its own directory. `amx cd <place>` asks the
            # helper for the folder, then enters it here; listing, --print and
            # every other shape go to the helper unchanged.
            if ($args.Count -eq 2 -and $args[0] -ceq 'cd' -and "$($args[1])".Length -gt 0 -and
                -not "$($args[1])".StartsWith('-')) {
                $destination = @(& $program cd --print "$($args[1])" | ForEach-Object { $_ })
                $exitCode = $LASTEXITCODE
                if ($exitCode -ne 0 -or $destination.Count -ne 1 -or -not $destination[0]) {
                    # Windows PowerShell 5.1 may leave the caller's status at 0 here.
                    $global:LASTEXITCODE = if ($exitCode) { $exitCode } else { 1 }
                    return
                }
                Set-Location -LiteralPath $destination[0]
                return
            }
            if ($consoleLauncher) {
                # A console executable waits synchronously and inherits the real
                # stdout handle, including PowerShell redirects and pipelines.
                & $program @args
                return
            }
            # Older installations have only the GUI executable. Keep their
            # synchronous, capturable forwarding path until they are upgraded.
            $wantsHelp = $args -contains '-h' -or $args -contains '--help' -or
                ($args.Count -eq 1 -and $args[0] -eq 'help')
            $addedColumns = $false
            try {
                # The compatibility pipeline hides the console width from the
                # GUI executable. Supply a bounded hint only for help.
                if ($wantsHelp -and -not (Test-Path Env:COLUMNS)) {
                    try { $columns = [int]$Host.UI.RawUI.WindowSize.Width } catch { $columns = 0 }
                    if ($columns -ge 24 -and $columns -le 240) {
                        $env:COLUMNS = [string]$columns
                        $addedColumns = $true
                    }
                }
                & $program @args | ForEach-Object { $_ }
            } finally {
                if ($addedColumns) {
                    Remove-Item Env:COLUMNS
                }
            }
        }
    }

    $script:AutomexiaCmdExecutable = if ($env:ComSpec) {
        $env:ComSpec
    } else {
        Join-Path $env:SystemRoot 'System32\cmd.exe'
    }
    $script:AutomexiaCmdIntegration = Join-Path $PSScriptRoot 'automexia.cmd'
    if (-not (Test-Path -LiteralPath $script:AutomexiaCmdIntegration)) {
        # Repository-source layout; installation flattens these files.
        $script:AutomexiaCmdIntegration = Join-Path $PSScriptRoot '..\cmd\automexia.cmd'
    }
    function global:Invoke-AutomexiaCmd {
        [CmdletBinding(PositionalBinding = $false)]
        param(
            [Parameter(ValueFromRemainingArguments = $true, Position = 0)]
            [object[]]$ArgumentList
        )

        # PowerShell sends an explicit null through ForEach-Object as one empty
        # string. Normalize no arguments before enumeration; otherwise bare
        # cmd becomes cmd.exe with an empty argument and skips /K integration.
        $nativeArguments = @()
        if ($null -ne $ArgumentList) {
            $nativeArguments = @($ArgumentList | ForEach-Object { [string]$_ })
        }
        if ($nativeArguments.Count -gt 0 -or
            $env:AUTOMEXIA_PLAIN_CMD -eq '1' -or
            -not (Test-Path -LiteralPath $script:AutomexiaCmdIntegration)) {
            & $script:AutomexiaCmdExecutable @nativeArguments
            $script:AutomexiaWrappedNativeExitCode = [int]$global:LASTEXITCODE
            return
        }

        # Invoke the executable directly: the child inherits this exact ConPTY
        # and returns to the existing PowerShell session when the user types exit.
        $startup = 'chcp 65001>nul & set "AUTOMEXIA_CMD_PROMPT_GLYPH={0}" & call "{1}"' -f
            ([char]0x03BB), $script:AutomexiaCmdIntegration.Replace('"', '""')
        # Refresh only at nested CMD launch, never from a prompt. Preserve the
        # parent environment when this CMD (and any nested guest) returns.
        $cmdIdentityNames = @('AUTOMEXIA_CMD_USER_BASE64', 'AUTOMEXIA_CMD_PATH_BASE64',
            'AUTOMEXIA_CMD_REFERENCE', 'AUTOMEXIA_CMD_REFERENCE_BASE64')
        $previousCmdIdentity = @{}
        foreach ($name in $cmdIdentityNames) {
            $previousCmdIdentity[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
        }
        try {
            if ($env:AUTOMEXIA_CMD_REFERENCE_V1 -eq '1') {
                $cmdUser = [Environment]::UserName
                $env:AUTOMEXIA_CMD_USER_BASE64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($cmdUser))
                $env:AUTOMEXIA_CMD_PATH_BASE64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($script:AutomexiaCmdExecutable))
                $cmdHash = [Security.Cryptography.SHA256]::Create()
                try {
                    $bytes = [Text.Encoding]::UTF8.GetBytes($cmdUser + [char]0 + $script:AutomexiaCmdExecutable)
                    $env:AUTOMEXIA_CMD_REFERENCE = ([BitConverter]::ToString($cmdHash.ComputeHash($bytes))).Replace('-', '').Substring(0, 32).ToLowerInvariant()
                    $env:AUTOMEXIA_CMD_REFERENCE_BASE64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($env:AUTOMEXIA_CMD_REFERENCE))
                } finally { $cmdHash.Dispose() }
            }
            & $script:AutomexiaCmdExecutable /D /K $startup
            $script:AutomexiaWrappedNativeExitCode = [int]$global:LASTEXITCODE
        } finally {
            foreach ($name in $cmdIdentityNames) {
                [Environment]::SetEnvironmentVariable($name, $previousCmdIdentity[$name], 'Process')
            }
        }
    }
    Set-Alias -Name cmd -Value Invoke-AutomexiaCmd -Scope Global -Force
    Set-Alias -Name cmd.exe -Value Invoke-AutomexiaCmd -Scope Global -Force

    # Keep PowerShell's native `ls` -> Get-ChildItem alias and real filesystem
    # objects. Parsing a format file synchronously adds about 60 ms to every new
    # pane, so schedule that presentation-only work just after the first prompt
    # becomes visible. The event still runs automatically without user input.
    $formatPath = $null
    if ($env:AUTOMEXIA_PLAIN_LS -ne '1') {
        $candidateFormatPath = Join-Path $PSScriptRoot 'automexia.format.ps1xml'
        if (Test-Path -LiteralPath $candidateFormatPath) {
            $formatPath = $candidateFormatPath
        }
    }

    # Cache identity once, but publish it for every prompt. Reasserting the
    # parent shell after a nested CMD/WSL session exits prevents stale child
    # metadata from surviving until the user presses another key.
    $script:AutomexiaShellUser = [Convert]::ToBase64String(
        [Text.Encoding]::UTF8.GetBytes([Environment]::UserName)
    )
    $script:AutomexiaShellExecutable = try {
        if ($PSVersionTable.PSEdition -eq 'Core') {
            # One system call, where the cmdlet costs several milliseconds the
            # first time a session uses it.
            [Environment]::ProcessPath
        } else {
            (Get-Process -Id $PID -ErrorAction Stop).Path
        }
    } catch {
        $null
    }
    if ([string]::IsNullOrEmpty($script:AutomexiaShellExecutable)) {
        $script:AutomexiaShellExecutable = if ($PSVersionTable.PSEdition -eq 'Core') {
            Join-Path $PSHOME 'pwsh.exe'
        } else {
            Join-Path $PSHOME 'powershell.exe'
        }
    }
    $script:AutomexiaShellPath = [Convert]::ToBase64String(
        [Text.Encoding]::UTF8.GetBytes($script:AutomexiaShellExecutable)
    )
    function script:Publish-AutomexiaLocationHints {
        # kubectl consumes exported HOME, not PowerShell's immutable $HOME.
        # Publish candidates only; existence checks belong to the background
        # discovery worker and never run on the prompt/input path.
        $nativeWindows = [Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT
        $hintHome = if ($nativeWindows) { [string]$env:HOME } else { [string]$HOME }
        $hintNames = @('HOME', 'KUBECONFIG', 'HOMEDRIVE', 'HOMEPATH', 'USERPROFILE')
        $hintValues = @($hintHome, [string]$env:KUBECONFIG, '', '', '')
        if ($nativeWindows) {
            $hintValues[2] = [string]$env:HOMEDRIVE
            $hintValues[3] = [string]$env:HOMEPATH
            $hintValues[4] = [string]$env:USERPROFILE
        }
        $invalid = $env:AUTOMEXIA_CONTEXT_PATH_HINTS -eq '0'
        foreach ($hintValue in $hintValues) {
            # An empty value is always valid; most of them are, so skip the
            # byte count and the pattern match for them.
            if ($hintValue.Length -ne 0 -and
                ([Text.Encoding]::UTF8.GetByteCount($hintValue) -gt 4096 -or
                $hintValue -match '\p{Cc}')) {
                $invalid = $true
                break
            }
        }
        if ($invalid) { $hintValues = @('', '', '', '', '') }
        # Controls were rejected above, so a NUL separator is unambiguous.
        # Cached frames restore the parent after a nested guest shell exits.
        $hintKey = $hintValues -join [char]0
        if (-not $script:AutomexiaLocationReady -or
            $hintKey -cne $script:AutomexiaLocationKey) {
            $frames = New-Object Text.StringBuilder
            for ($hintIndex = 0; $hintIndex -lt $hintNames.Length; $hintIndex++) {
                $encoded = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($hintValues[$hintIndex]))
                [void]$frames.Append("$script:AutomexiaEsc]1337;SetUserVar=automexia_env_$($hintNames[$hintIndex])=$encoded$script:AutomexiaBel")
            }
            $script:AutomexiaLocationKey = $hintKey
            $script:AutomexiaLocationFrames = $frames.ToString()
            $script:AutomexiaLocationReady = $true
        }
        [Console]::Write($script:AutomexiaLocationFrames)
    }
    function script:Publish-AutomexiaSelectorHints {
        # Publish public selectors only. Never serialize Docker's endpoint,
        # provider paths, credentials, or arbitrary process environment.
        $names = @(
            'DOCKER_CONTEXT', 'DOCKER_HOST_PRESENT',
            'AWS_PROFILE', 'AWS_DEFAULT_PROFILE', 'AWS_REGION', 'AWS_DEFAULT_REGION',
            'AZURE_CLOUD_NAME', 'CLOUDSDK_ACTIVE_CONFIG_NAME',
            'CLOUDSDK_CORE_PROJECT', 'CLOUDSDK_COMPUTE_REGION', 'TF_WORKSPACE',
            'AUTOMEXIA_ENV', 'ENVIRONMENT', 'APP_ENV', 'NODE_ENV'
        )
        $values = foreach ($name in $names) {
            $value = if ($name -eq 'DOCKER_HOST_PRESENT') {
                if ([Environment]::GetEnvironmentVariable('DOCKER_HOST', 'Process')) { '1' } else { '0' }
            } else {
                [string][Environment]::GetEnvironmentVariable($name, 'Process')
            }
            # Most selectors are unset: an empty value needs no further check.
            if ($value.Length -ne 0 -and
                ([Text.Encoding]::UTF8.GetByteCount($value) -gt 256 -or
                $value -match '\p{Cc}')) {
                $value = ''
            }
            $value
        }
        $key = $values -join [char]0
        if (-not $script:AutomexiaSelectorReady -or
            $key -cne $script:AutomexiaSelectorKey) {
            $frames = New-Object Text.StringBuilder
            for ($index = 0; $index -lt $names.Length; $index++) {
                $encoded = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($values[$index]))
                [void]$frames.Append("$script:AutomexiaEsc]1337;SetUserVar=automexia_env_$($names[$index])=$encoded$script:AutomexiaBel")
            }
            $script:AutomexiaSelectorKey = $key
            $script:AutomexiaSelectorFrames = $frames.ToString()
            $script:AutomexiaSelectorReady = $true
        }
        [Console]::Write($script:AutomexiaSelectorFrames)
    }
    $osName = 'Windows'
    $osVersion = ''
    $osDistro = ''
    if ([Environment]::OSVersion.Platform -eq [PlatformID]::Unix) {
        $osName = ''
        $osDistro = [string]$env:WSL_DISTRO_NAME
        $osHelper = Join-Path $PSScriptRoot '../posix/automexia-os.sh'
        if (-not [IO.File]::Exists($osHelper)) { $osHelper = Join-Path $PSScriptRoot 'automexia-os.sh' }
        if ([IO.File]::Exists($osHelper)) {
            $identity = @(& /bin/sh $osHelper 2>$null)
            if ($identity.Count -ge 1) { $osName = [string]$identity[0] }
            if ($identity.Count -ge 2) { $osVersion = [string]$identity[1] }
        }
    }
    $script:AutomexiaOsName = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($osName))
    $script:AutomexiaOsVersion = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($osVersion))
    $script:AutomexiaOsDistro = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($osDistro))
    function script:Publish-AutomexiaPowerShellIdentity {
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_env_pending=MQ==$script:AutomexiaBel")
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_shell_name=UG93ZXJTaGVsbA==$script:AutomexiaBel")
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_shell_user=$script:AutomexiaShellUser$script:AutomexiaBel")
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_shell_path=$script:AutomexiaShellPath$script:AutomexiaBel")
        # Empty payloads deliberately clear WSL-only metadata left by a nested
        # wsl.exe session. The final marker is emitted only after identity is
        # internally consistent, so the renderer never observes a mixed shell.
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_distro=$script:AutomexiaOsDistro$script:AutomexiaBel")
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_os_version=$script:AutomexiaOsVersion$script:AutomexiaBel")
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_os_name=$script:AutomexiaOsName$script:AutomexiaBel")
        Publish-AutomexiaLocationHints
        Publish-AutomexiaSelectorHints
        # Who draws the prompt. The empty value clears an outer shell's answer.
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_prompt_style=$script:AutomexiaPromptStyle$script:AutomexiaBel")
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_shell=MQ==$script:AutomexiaBel")
        [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_env_pending=MA==$script:AutomexiaBel")
    }
    Publish-AutomexiaPowerShellIdentity

    # ConsoleHost normally imports PSReadLine before the first prompt. Use the
    # already-loaded module when available; otherwise one direct import is much
    # cheaper than scanning every PSModulePath entry and then importing it.
    $psReadLineModule = Get-Module -Name PSReadLine -ErrorAction SilentlyContinue
    if ($null -eq $psReadLineModule) {
        $psReadLineModule = Import-Module PSReadLine -PassThru -ErrorAction SilentlyContinue
    }
    $configureEditorColors = $null -ne $psReadLineModule
    if ($null -ne $psReadLineModule) {
        # PSConsoleHostReadLine is the console host's documented input extension
        # point. Its return is the first boundary after PSReadLine has completed
        # its final repaint but before PowerShell executes the accepted line.
        # Emitting OSC 133;C here prevents late editor cells from overwriting
        # command output after resize and leaves the user's history predicate
        # completely untouched.
        $readLineCommand = Get-Command PSConsoleHostReadLine -ErrorAction SilentlyContinue
        if ($null -ne $readLineCommand -and $null -ne $readLineCommand.ScriptBlock) {
            $script:AutomexiaOriginalPSConsoleHostReadLine = $readLineCommand.ScriptBlock
            function global:PSConsoleHostReadLine {
                $line = & $script:AutomexiaOriginalPSConsoleHostReadLine
                if ($null -ne $line) {
                    # Signal only the recognized action. Editor repaint and
                    # prediction cells need not reflect the line PowerShell accepted.
                    $acceptedWsl = ''
                    if ($line -is [string]) {
                        $command = $line.Trim()
                        if ([string]::Equals($command, 'wsl', [StringComparison]::OrdinalIgnoreCase) -or
                            [string]::Equals($command, 'wsl.exe', [StringComparison]::OrdinalIgnoreCase)) {
                            $acceptedWsl = $script:AutomexiaWslInputOption
                        }
                        elseif ($command -match '^wsl(\.exe)?[ \t]+--shutdown$') {
                            # Exactly this command and nothing chained to it. It
                            # lets Automexia release what keeps WSL running
                            # before WSL stops, so none of it slows the stop.
                            $acceptedWsl = $script:AutomexiaWslShutdownOption
                        }
                    }
                    # A resize can leave obsolete PSReadLine repaint cells below
                    # the accepted line. At this point the editor has returned
                    # and command output has not started, so ED(0) can retire
                    # only that unused tail without touching the command or
                    # completed history. This keeps short output from inheriting
                    # characters belonging to an earlier wrapped repaint.
                    [Console]::Write("$script:AutomexiaEsc[0J")
                    [Console]::Write("$script:AutomexiaEsc]1337;SetUserVar=automexia_prompt_active=MA==$script:AutomexiaBel")
                    [Console]::Write("$script:AutomexiaEsc]133;C$acceptedWsl$script:AutomexiaBel")
                    $script:AutomexiaCommandAwaitingCompletion = $true
                }
                return $line
            }
            $script:AutomexiaWslInputOption = ';amx-wsl=1'
            $script:AutomexiaWslShutdownOption = ';amx-wsl=shutdown'
        }
    }


    function script:Get-AutomexiaPromptPath {
        return (Get-Location).Path
    }

    # A directory name is attacker-controlled on Unix-like hosts: a cloned
    # repository or an unpacked archive can contain one with an ESC or BEL
    # byte, which would end an OSC sequence early and let the rest run as
    # terminal output. Report the path percent-encoded for OSC 7: every UTF-8
    # byte RFC 3986 does not keep literal becomes %XX, so `;`, `?`, `#` and `%`
    # cannot truncate or misread it either.
    function script:ConvertTo-AutomexiaOsc7Path {
        param([Parameter(Mandatory)][string]$Path)

        if ($Path -cmatch '\A[A-Za-z0-9/._~:-]*\z') { return $Path }
        $encoded = [Text.StringBuilder]::new($Path.Length + 32)
        foreach ($byte in [Text.Encoding]::UTF8.GetBytes($Path)) {
            if (($byte -ge 48 -and $byte -le 58) -or ($byte -ge 65 -and $byte -le 90) -or
                ($byte -ge 97 -and $byte -le 122) -or $byte -eq 45 -or $byte -eq 46 -or
                $byte -eq 47 -or $byte -eq 95 -or $byte -eq 126) {
                [void]$encoded.Append([char]$byte)
            }
            else {
                [void]$encoded.Append('%').Append($byte.ToString('X2', [Globalization.CultureInfo]::InvariantCulture))
            }
        }
        return $encoded.ToString()
    }

    # Replace every control character, C0, DEL and C1, so text printed into
    # the prompt or the window title can never run as a terminal sequence.
    function script:Remove-AutomexiaControlCharacters {
        param([Parameter(Mandatory)][string]$Text, [string]$Replacement = '')

        return [regex]::Replace($Text, '[\p{Cc}]', $Replacement)
    }

    function script:Format-AutomexiaPromptPath {
        param([Parameter(Mandatory)][string]$Path)

        if ($Path -ceq $script:AutomexiaCachedPromptPath) {
            return $script:AutomexiaCachedStyledPromptPath
        }

        # A restrained semantic hierarchy makes every component of a long path
        # independently scannable. The three parent hues repeat predictably;
        # the root and active leaf remain unique anchors. ANSI changes only
        # presentation, so copied text and VT path matching stay exact.
        $rootColor = "$script:AutomexiaEsc[34m"
        $parentColors = @(
            "$script:AutomexiaEsc[36m",
            "$script:AutomexiaEsc[35m",
            "$script:AutomexiaEsc[94m"
        )
        $leafColor = "$script:AutomexiaEsc[32m"
        $separatorColor = "$script:AutomexiaEsc[90m"
        $resetColor = "$script:AutomexiaEsc[0m"
        $tokens = [regex]::Split((Remove-AutomexiaControlCharacters -Text $Path -Replacement '?'), '([\\/]+)')
        $componentCount = 0
        foreach ($token in $tokens) {
            if ($token.Length -gt 0 -and $token[0] -ne [char]92 -and $token[0] -ne [char]47) {
                $componentCount++
            }
        }

        $componentIndex = 0
        $styled = [Text.StringBuilder]::new($Path.Length + 96)
        foreach ($token in $tokens) {
            if ($token.Length -eq 0) { continue }
            if ($token[0] -eq [char]92 -or $token[0] -eq [char]47) {
                [void]$styled.Append($separatorColor).Append($token)
                continue
            }

            $componentIndex++
            $color = if ($componentIndex -eq $componentCount) {
                $leafColor
            } elseif ($componentIndex -eq 1) {
                $rootColor
            } else {
                $parentColors[($componentIndex - 2) % $parentColors.Count]
            }
            [void]$styled.Append($color).Append($token)
        }
        [void]$styled.Append($resetColor)

        $script:AutomexiaCachedPromptPath = $Path
        $script:AutomexiaCachedStyledPromptPath = $styled.ToString()
        return $script:AutomexiaCachedStyledPromptPath
    }

    function global:prompt {
        $succeeded = $?
        # A PowerShell function call reports its own invocation as successful
        # even when the wrapped CMD child failed. Consume the exact status
        # captured by our wrapper; otherwise avoid stale LASTEXITCODE and use
        # PowerShell's truthful success/failure signal. Never mutate the
        # user-owned LASTEXITCODE variable.
        $wrappedNativeExitCode = $script:AutomexiaWrappedNativeExitCode
        $script:AutomexiaWrappedNativeExitCode = $null
        $exitCode = if ($null -ne $wrappedNativeExitCode) { $wrappedNativeExitCode } elseif ($succeeded) { 0 } else { 1 }
        Publish-AutomexiaPowerShellIdentity
        $script:AutomexiaPromptGeneration++
        $promptPath = Get-AutomexiaPromptPath
        $path = $promptPath.Replace('\', '/')
        $osc7 = "$script:AutomexiaEsc]7;file://localhost/$(ConvertTo-AutomexiaOsc7Path -Path $path)$script:AutomexiaBel"
        $titleText = "PowerShell - {0}" -f (Remove-AutomexiaControlCharacters -Text $path)
        $title = "$script:AutomexiaEsc]2;$titleText$script:AutomexiaBel"
        # PSReadLine may invoke prompt again for Ctrl+L without accepting a
        # command. Only pair D with a preceding C; otherwise a repaint looks
        # like a completed command and leaves a stale status badge behind.
        $done = if ($script:AutomexiaCommandAwaitingCompletion) {
            "$script:AutomexiaEsc]133;D;$exitCode$script:AutomexiaBel"
        } else { '' }
        $script:AutomexiaCommandAwaitingCompletion = $false
        $ready = "$script:AutomexiaEsc]1337;SetUserVar=automexia_prompt_active=MQ==$script:AutomexiaBel"
        $start = "$script:AutomexiaEsc]133;A;aid=$script:AutomexiaPromptGeneration$script:AutomexiaBel"
        $continuation = "$script:AutomexiaEsc]133;P;k=c;aid=$script:AutomexiaPromptGeneration$script:AutomexiaBel"
        $input = "$script:AutomexiaEsc]133;B$script:AutomexiaWslInputOption$script:AutomexiaBel"
        if ($script:AutomexiaKeepPrompt) {
            [Console]::Write($done + $osc7 + $title + $ready)
            # Their prompt reads $? itself, to show that a command failed.
            if ($exitCode -ne 0) { Write-Error 'failed' -ErrorAction Ignore }
            $userOutput = @(if ($script:AutomexiaUserPrompt) { & $script:AutomexiaUserPrompt })
            # PowerShell shows only the first value a prompt returns.
            $userText = if ($userOutput.Count -gt 0) { [string]$userOutput[0] } else { '' }
            if (-not $userText) { $userText = 'PS> ' }
            # Both marks are in the returned text, so a redraw repeats them.
            return $start + $userText + $input
        }
        $pathPrompt = Format-AutomexiaPromptPath -Path $promptPath
        $lambdaColor = if ($exitCode -eq 0) { '32' } else { '31' }
        $lambdaGlyph = [char]0x03BB
        $lambda = $script:AutomexiaEsc + "[" + $lambdaColor + "m" + $lambdaGlyph + $script:AutomexiaEsc + "[0m "
        # Automexia owns the stable context spacer and complete path rows.
        # PSReadLine owns only the lambda, editable command, and cursor row.
        # This prevents PSReadLine's delayed SIGWINCH repaint from erasing or
        # duplicating a path which the terminal has already reflowed.
        [Console]::Write(
            $done + $osc7 + $title + $ready + $start + " `r`n" +
            $continuation + $pathPrompt + "`r`n" + $continuation
        )
        return $lambda + $input
    }

    # Formatting and editor colors mutate state owned by this PowerShell
    # runspace. Apply them synchronously while the integration is being sourced,
    # before PSReadLine owns the first editable prompt. Deferring either change
    # through Timer or PowerShell.OnIdle callbacks can race an accepted command
    # and leave ConPTY waiting inside the callback.
    try {
        if ($null -ne $formatPath) {
            Update-FormatData -PrependPath $formatPath -ErrorAction Stop
        }
        if ($configureEditorColors) {
            # Editor colors name ANSI palette entries, not RGB values, so typed
            # commands follow the active theme on light and dark backgrounds.
            $sgr = { param($code) "$script:AutomexiaEsc[${code}m" }
            Set-PSReadLineOption -Colors @{
                Default   = (& $sgr 39)
                Command   = (& $sgr 35)
                Keyword   = (& $sgr 31)
                String    = (& $sgr 33)
                Operator  = (& $sgr 90)
                Parameter = (& $sgr 35)
                Variable  = (& $sgr 34)
                Number    = (& $sgr 33)
                Type      = (& $sgr 32)
                Member    = (& $sgr 36)
                Comment   = (& $sgr 90)
            } -ErrorAction SilentlyContinue
            foreach ($extra in @(
                @{ Error = (& $sgr 31) },
                @{ InlinePrediction = (& $sgr 90) },
                @{ Selection = (& $sgr 7) }
            )) {
                try { Set-PSReadLineOption -Colors $extra -ErrorAction SilentlyContinue } catch {}
            }
        }
    } catch {
        # Presentation is optional. Unusual constrained hosts retain the
        # functional prompt and native shell behavior without custom styling.
        Write-Warning "Automexia shell styling could not be loaded: $($_.Exception.Message)"
    }
    Remove-Variable psReadLineModule, configureEditorColors, candidateFormatPath, formatPath -ErrorAction SilentlyContinue
}

# CP1 completion is independently removable. Cached PowerShell provider scripts
# require a separate explicit native-override marker before this adapter loads
# them, because PowerShell has no supported read-only completer registry.
if ($global:AutomexiaShellIntegrationLoaded) {
    $automexiaCompletionAdapter = Join-Path $PSScriptRoot 'automexia-completion.ps1'
    if (-not (Test-Path -LiteralPath $automexiaCompletionAdapter -PathType Leaf)) {
        $automexiaCompletionAdapter = Join-Path (Split-Path -Parent $PSScriptRoot) 'completion\powershell\automexia-completion.ps1'
    }
    if (Test-Path -LiteralPath $automexiaCompletionAdapter -PathType Leaf) {
        . $automexiaCompletionAdapter
    }
    Remove-Variable automexiaCompletionAdapter -ErrorAction SilentlyContinue
}
# CP3.1 persistent aliases. Startup consumes one already-generated immutable
# generation; it never rewrites source state or invokes a completion provider.
if (-not $global:AutomexiaAliasLoaderInitialized) {
    $global:AutomexiaAliasLoaderInitialized = $true
    $script:AutomexiaAliasState = 'Uninitialized'
    $script:AutomexiaAliasReason = $null
    $script:AutomexiaAliasGeneration = $null
    $script:AutomexiaAliasLoadedPath = $null
    $script:AutomexiaAliasRecords = [Collections.Generic.List[object]]::new()
    $script:AutomexiaAliasCollisions = [Collections.Generic.List[string]]::new()
    $script:AutomexiaAliasConfigRoot = if ($env:AUTOMEXIA_CONFIG_HOME) {
        $env:AUTOMEXIA_CONFIG_HOME
    } elseif ($env:LOCALAPPDATA) {
        Join-Path $env:LOCALAPPDATA 'Automexia\Terminal'
    } else {
        $null
    }
    $script:AutomexiaAliasRoot = if ($script:AutomexiaAliasConfigRoot) {
        Join-Path $script:AutomexiaAliasConfigRoot 'generated\aliases'
    } else {
        $null
    }
    $script:AutomexiaAliasCurrentSid = try {
        [Security.Principal.WindowsIdentity]::GetCurrent().User
    } catch {
        $null
    }

    function script:Get-AutomexiaAliasSha256([string]$Path) {
        $stream = [IO.File]::OpenRead($Path)
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            return ([BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-', '').ToLowerInvariant()
        } finally {
            $sha.Dispose()
            $stream.Dispose()
        }
    }

    function script:Get-AutomexiaAliasTextSha256([string]$Text) {
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            $bytes = [Text.Encoding]::UTF8.GetBytes($Text)
            return ([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace('-', '').ToLowerInvariant()
        } finally {
            $sha.Dispose()
        }
    }

    function script:Test-AutomexiaAliasPrivateItem(
        [string]$Path,
        [bool]$Directory,
        [long]$Maximum = 0
    ) {
        if (-not (Test-Path -LiteralPath $Path)) { return $false }
        try {
            $item = Get-Item -LiteralPath $Path -Force -ErrorAction Stop
            if ($item.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint) -or
                $item.PSIsContainer -ne $Directory) {
                return $false
            }
            if (-not $Directory -and $item.Length -gt $Maximum) { return $false }
            if (-not $script:AutomexiaAliasCurrentSid) { return $false }
            $acl = [IO.FileSystemAclExtensions]::GetAccessControl($item)
            if (-not $acl.AreAccessRulesProtected) { return $false }
            $rules = @($acl.GetAccessRules(
                $true,
                $false,
                [Security.Principal.SecurityIdentifier]
            ))
            if ($rules.Count -ne 1) { return $false }
            return $rules[0].IdentityReference -eq $script:AutomexiaAliasCurrentSid -and
                $rules[0].AccessControlType -eq [Security.AccessControl.AccessControlType]::Allow
        } catch {
            return $false
        }
    }

    function script:Get-AutomexiaAliasDefinitionDigest(
        [ValidateSet('Alias','Function')][string]$Kind,
        [string]$Name
    ) {
        try {
            if ($Kind -eq 'Alias') {
                $alias = Get-Alias -Name $Name -ErrorAction Stop
                return Get-AutomexiaAliasTextSha256 "Alias|$($alias.Name)|$($alias.Definition)"
            }
            $function = Get-Item -LiteralPath "Function:\global:$Name" -ErrorAction Stop
            return Get-AutomexiaAliasTextSha256 "Function|$Name|$($function.ScriptBlock.ToString())"
        } catch {
            return $null
        }
    }

    function script:Test-AutomexiaAliasOwnedPublic([string]$Name) {
        $record = @($script:AutomexiaAliasRecords | Where-Object {
            $_.Kind -eq 'Alias' -and $_.Name -eq $Name
        } | Select-Object -First 1)
        if ($record.Count -ne 1) { return $false }
        return (Get-AutomexiaAliasDefinitionDigest Alias $Name) -eq $record[0].Digest
    }

    function script:Get-AutomexiaAliasRuntimeOwnerFingerprint([string]$Name) {
        $reserved = @(
            'begin','break','catch','class','continue','data','do','else','elseif',
            'end','exit','filter','finally','for','foreach','from','function','hidden',
            'if','in','param','process','return','static','switch','throw','trap','try',
            'until','using','var','while','workflow'
        )
        if ($reserved -contains $Name) {
            return Get-AutomexiaAliasTextSha256 "powershell|Builtin|$Name|shell-builtin"
        }
        $application = @(Get-Command -Name $Name -CommandType Application -All -ErrorAction SilentlyContinue |
            Select-Object -First 1)
        if ($application.Count -eq 1 -and
            (Test-Path -LiteralPath $application[0].Source -PathType Leaf)) {
            $item = Get-Item -LiteralPath $application[0].Source -Force
            if (-not $item.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint) -and
                $item.Length -le 512MB) {
                return Get-AutomexiaAliasSha256 $application[0].Source
            }
        }
        return $null
    }

    function script:Test-AutomexiaAliasNameExists([string]$Name) {
        if (Test-Path -LiteralPath "Alias:\$Name") { return $true }
        if (Test-Path -LiteralPath "Function:\$Name") { return $true }
        $reserved = @(
            'begin','break','catch','class','continue','data','do','else','elseif',
            'end','exit','filter','finally','for','foreach','from','function','hidden',
            'if','in','param','process','return','static','switch','throw','trap','try',
            'until','using','var','while','workflow'
        )
        if ($reserved -contains $Name) { return $true }
        return $null -ne (Get-Command -Name $Name -ErrorAction SilentlyContinue |
            Select-Object -First 1)
    }

    function script:Read-AutomexiaAliasCandidate {
        $script:AutomexiaAliasReason = $null
        $script:AutomexiaAliasCollisions.Clear()
        $script:AutomexiaAliasCandidateGeneration = $null
        $script:AutomexiaAliasCandidatePath = $null
        $script:AutomexiaAliasCandidateNames = @()
        $script:AutomexiaAliasCandidateOverrides = @{}

        if (-not $script:AutomexiaAliasConfigRoot -or
            $script:AutomexiaAliasConfigRoot -notmatch '^[A-Za-z]:[\\/]' -or
            [Text.Encoding]::UTF8.GetByteCount($script:AutomexiaAliasConfigRoot) -gt 4096) {
            $script:AutomexiaAliasState = 'UnsafePath'
            $script:AutomexiaAliasReason = 'config-root'
            return $false
        }
        foreach ($directory in @(
            (Join-Path $script:AutomexiaAliasConfigRoot 'generated'),
            $script:AutomexiaAliasRoot,
            (Join-Path $script:AutomexiaAliasRoot 'generations')
        )) {
            if (-not (Test-AutomexiaAliasPrivateItem $directory $true)) {
                $script:AutomexiaAliasState = 'UnsafePermissions'
                $script:AutomexiaAliasReason = 'directory'
                return $false
            }
        }

        $pointer = Join-Path $script:AutomexiaAliasRoot 'current'
        if (-not (Test-AutomexiaAliasPrivateItem $pointer $false 80)) {
            $script:AutomexiaAliasState = 'Uninitialized'
            $script:AutomexiaAliasReason = 'current'
            return $false
        }
        $pointerText = [IO.File]::ReadAllText($pointer)
        if (-not $pointerText.EndsWith("`n") -or $pointerText.Contains("`r")) {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'current-lines'
            return $false
        }
        $generation = $pointerText.Substring(0, $pointerText.Length - 1)
        if ($generation -eq 'disabled') {
            $script:AutomexiaAliasState = 'Disabled'
            return $false
        }
        if ($generation -notmatch '^[0-9a-f]{64}$') {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'current-format'
            return $false
        }

        return Read-AutomexiaAliasGeneration $generation
    }

    # The second half of reading a candidate. PowerShell compiles a function
    # the first time it runs, and a session without persistent aliases returns
    # before this point, so it never pays to compile the manifest checks.
    function script:Read-AutomexiaAliasGeneration([string]$generation) {
        $generationDirectory = Join-Path $script:AutomexiaAliasRoot "generations\$generation"
        if (-not (Test-AutomexiaAliasPrivateItem $generationDirectory $true)) {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'generation-directory'
            return $false
        }
        $manifest = Join-Path $generationDirectory 'generation.manifest'
        if (-not (Test-AutomexiaAliasPrivateItem $manifest $false 65536) -or
            (Get-AutomexiaAliasSha256 $manifest) -ne $generation) {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'manifest-digest'
            return $false
        }
        $manifestText = [IO.File]::ReadAllText($manifest)
        $lines = @([IO.File]::ReadAllLines($manifest))
        if (-not $manifestText.EndsWith("`n") -or $manifestText.Contains("`r") -or

            $lines.Count -ne 10 -or
            $lines[0] -ne 'automexia-alias-generation-v1' -or
            $lines[1] -ne 'schema=1' -or
            $lines[2] -notmatch '^source-revision=(0|[1-9][0-9]*)$' -or
            $lines[3] -notmatch '^source-digest=[0-9a-f]{64}$' -or
            $lines[4] -ne 'generator=automexia-devops/0.4.0' -or
            $lines[5] -notmatch '^shell=powershell\|' -or
            $lines[6] -notmatch '^shell=bash\|' -or
            $lines[7] -notmatch '^shell=zsh\|' -or
            $lines[8] -notmatch '^shell=fish\|' -or
            $lines[9] -notmatch '^shell=cmd\|') {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'manifest-header'
            return $false
        }
        $shellLines = @($lines | Where-Object { $_.StartsWith('shell=powershell|') })
        if ($shellLines.Count -ne 1) {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'manifest-shell'
            return $false
        }
        $fields = $shellLines[0].Split('|')
        if ($fields.Count -ne 8 -or
            $fields[0] -ne 'shell=powershell' -or
            $fields[1] -ne 'automexia-aliases.ps1' -or
            $fields[2] -notmatch '^[0-9a-f]{64}$' -or
            $fields[3] -notmatch '^[0-9a-f]{64}$' -or
            $fields[4] -notmatch '^[0-9]+$' -or
            $fields[5] -notmatch '^[0-9]+$') {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'manifest-shell'
            return $false
        }
        $names = if ($fields[6]) { @($fields[6].Split(',')) } else { @() }
        if ($names.Count -ne [int]$fields[4] -or
            @($names | Where-Object { $_ -notmatch '^[a-z][a-z0-9-]{1,31}$' }).Count -ne 0) {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'binding-count'
            return $false
        }
        if ($fields[7]) {
            foreach ($entry in $fields[7].Split(',')) {
                $parts = $entry.Split(':')
                if ($parts.Count -ne 2 -or $parts[0] -notmatch '^[a-z][a-z0-9-]{1,31}$' -or
                    $parts[1] -notmatch '^[0-9a-f]{64}$' -or $names -notcontains $parts[0] -or
                    $script:AutomexiaAliasCandidateOverrides.ContainsKey($parts[0])) {
                    $script:AutomexiaAliasState = 'Tampered'
                    $script:AutomexiaAliasReason = 'override'
                    return $false
                }
                $script:AutomexiaAliasCandidateOverrides[$parts[0]] = $parts[1]
            }
        }

        $shellDirectory = Join-Path $generationDirectory 'powershell'
        if (-not (Test-AutomexiaAliasPrivateItem $shellDirectory $true)) {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'shell-directory'
            return $false
        }
        $artifact = Join-Path $shellDirectory $fields[1]
        if (-not (Test-AutomexiaAliasPrivateItem $artifact $false 1114112) -or
            (Get-AutomexiaAliasSha256 $artifact) -ne $fields[2]) {
            $script:AutomexiaAliasState = 'Tampered'
            $script:AutomexiaAliasReason = 'artifact-digest'
            return $false
        }

        foreach ($name in $names) {
            if ((Test-AutomexiaAliasNameExists $name) -and
                -not (Test-AutomexiaAliasOwnedPublic $name)) {
                $actual = Get-AutomexiaAliasRuntimeOwnerFingerprint $name
                if (-not $script:AutomexiaAliasCandidateOverrides.ContainsKey($name) -or
                    -not $actual -or
                    $actual -ne $script:AutomexiaAliasCandidateOverrides[$name]) {
                    $script:AutomexiaAliasCollisions.Add($name)
                }
            }
        }
        if ($script:AutomexiaAliasCollisions.Count -ne 0) {
            $script:AutomexiaAliasState = 'Collision'
            $script:AutomexiaAliasReason = 'native-wins'
            return $false
        }

        $script:AutomexiaAliasCandidateGeneration = $generation
        $script:AutomexiaAliasCandidatePath = $artifact
        $script:AutomexiaAliasCandidateNames = $names
        return $true
    }

    function script:Enable-AutomexiaAliasCandidate {
        try {
            & {
                $ErrorActionPreference = 'Stop'
                . $script:AutomexiaAliasCandidatePath
            }
            $records = [Collections.Generic.List[object]]::new()
            foreach ($name in $script:AutomexiaAliasCandidateNames) {
                $alias = Get-Alias -Name $name -ErrorAction Stop
                $digest = Get-AutomexiaAliasDefinitionDigest Alias $name
                if (-not $digest) { throw "Alias activation did not create $name" }
                $records.Add([pscustomobject]@{
                    Kind = 'Alias'; Name = $name; Digest = $digest
                })
                if ($alias.Definition -match '^__AutomexiaCp3[0-9a-f]{16}$' -and
                    (Test-Path -LiteralPath "Function:\global:$($alias.Definition)")) {
                    $functionDigest = Get-AutomexiaAliasDefinitionDigest Function $alias.Definition
                    if (-not $functionDigest) { throw "Wrapper activation failed for $name" }
                    $records.Add([pscustomobject]@{
                        Kind = 'Function'; Name = $alias.Definition; Digest = $functionDigest
                    })
                }
            }
            $script:AutomexiaAliasRecords = $records
            $script:AutomexiaAliasGeneration = $script:AutomexiaAliasCandidateGeneration
            $script:AutomexiaAliasLoadedPath = $script:AutomexiaAliasCandidatePath
            $script:AutomexiaAliasState = 'Ready'
            $script:AutomexiaAliasReason = $null
            return $true
        } catch {
            $script:AutomexiaAliasReason = 'source'
            return $false
        }
    }

    function global:Reload-AutomexiaAliases {
        [CmdletBinding()]
        param()
        $oldGeneration = $script:AutomexiaAliasGeneration
        $oldPath = $script:AutomexiaAliasLoadedPath
        $oldRecords = $script:AutomexiaAliasRecords

        if (-not (Read-AutomexiaAliasCandidate)) {
            if ($oldGeneration) {
                $script:AutomexiaAliasReason = "reload-$($script:AutomexiaAliasState)-lkg"
            }
            return $false
        }
        if ($script:AutomexiaAliasCandidateGeneration -eq $oldGeneration) {
            $script:AutomexiaAliasState = 'Ready'
            return $true
        }
        foreach ($record in $oldRecords) {
            if ((Get-AutomexiaAliasDefinitionDigest $record.Kind $record.Name) -ne $record.Digest) {
                $script:AutomexiaAliasState = 'ReloadConflict'
                $script:AutomexiaAliasReason = 'definition-changed'
                return $false
            }
        }
        foreach ($record in $oldRecords) {
            if ($record.Kind -eq 'Alias') {
                Remove-Item -LiteralPath "Alias:\$($record.Name)" -Force
            } else {
                Remove-Item -LiteralPath "Function:\global:$($record.Name)" -Force
            }
        }
        if (Enable-AutomexiaAliasCandidate) { return $true }

        if ($oldPath -and (Test-AutomexiaAliasPrivateItem $oldPath $false 1114112)) {
            try { . $oldPath } catch {}
        }
        $script:AutomexiaAliasGeneration = $oldGeneration
        $script:AutomexiaAliasLoadedPath = $oldPath
        $script:AutomexiaAliasRecords = $oldRecords
        $script:AutomexiaAliasState = 'ReloadFailedLkg'
        $script:AutomexiaAliasReason = 'activation'
        return $false
    }

    function global:Get-AutomexiaAliasHealth {
        [CmdletBinding()]
        param()
        [pscustomobject]@{
            Shell = 'PowerShell'
            State = $script:AutomexiaAliasState
            Generation = $script:AutomexiaAliasGeneration
            Collisions = @($script:AutomexiaAliasCollisions)
            Reason = $script:AutomexiaAliasReason
        }
    }

    if (Read-AutomexiaAliasCandidate) {
        if (-not (Enable-AutomexiaAliasCandidate)) {
            $script:AutomexiaAliasState = 'ActivationFailed'
        }
    }
}
