<#
Native Windows checks for `amx cd <place>` in the shells Windows runs natively.

Only a shell can change its own directory, so each integrated shell asks the
helper for the folder (`amx cd --print <place>`) and then changes directory
itself. The helper here is a stand-in batch file, so these checks cover the shell
side alone; place resolution has its own unit tests.

  * Windows PowerShell 5.1 and, when installed, PowerShell 7 run the real
    `amx` function from shell-integration/powershell/automexia.ps1.
  * Command Prompt loads the real shell-integration/cmd/automexia.cmd. A doskey
    macro exists only in a console, so the macro table is read back with
    `doskey /macros` and the listed macro text is replayed in a batch file with
    the one deliberate difference between a prompt and a batch file: the loop
    variable is written %%i there.

A missing PowerShell 7 is skipped and reported. Anything else that cannot run
fails: this script never reports a pass for a check it did not make.
#>
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$integration = Join-Path $root 'shell-integration'
$work = Join-Path ([IO.Path]::GetTempPath()) ('automexia-amx-cd-' + [guid]::NewGuid().ToString('N'))
$utf8 = New-Object Text.UTF8Encoding($false)
$mark = 'AMXCD|'
$macroNames = @('amx', 'amxcd', 'ls', 'll', 'automexia_aliases_health', 'automexia_aliases_reload')

function ConvertTo-NativeArgument([string]$Value) {
    if ($Value -eq '') { return '""' }
    if ($Value -notmatch '[\s"]') { return $Value }
    return '"' + (($Value -replace '(\\*)"', '$1$1\"') -replace '(\\+)$', '$1$1') + '"'
}

# Runs a program with exact arguments and returns its exit code and both streams.
function Invoke-Native([string]$Program, [string[]]$Arguments, [hashtable]$Environment = @{}) {
    $info = New-Object Diagnostics.ProcessStartInfo
    $info.FileName = $Program
    $info.Arguments = ($Arguments | ForEach-Object { ConvertTo-NativeArgument $_ }) -join ' '
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.CreateNoWindow = $true
    foreach ($name in $Environment.Keys) {
        if ($null -eq $Environment[$name]) {
            [void]$info.EnvironmentVariables.Remove($name)
        } else {
            $info.EnvironmentVariables[$name] = [string]$Environment[$name]
        }
    }
    $process = [Diagnostics.Process]::Start($info)
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(120000)) {
        $process.Kill()
        throw "timed out: $Program"
    }
    return [pscustomobject]@{
        ExitCode = $process.ExitCode
        Output = $stdout.Result
        Error = $stderr.Result
    }
}

function Assert-Equal($Actual, $Expected, [string]$What) {
    if ($Actual -ne $Expected) {
        throw "$What`n  expected: $Expected`n  actual:   $Actual"
    }
}

function Test-SamePath([string]$Left, [string]$Right) {
    $a = [IO.Path]::GetFullPath($Left).TrimEnd('\')
    $b = [IO.Path]::GetFullPath($Right).TrimEnd('\')
    return $a -ieq $b
}

# The `amx` function alone, so loading it has no prompt or terminal side effects.
function Get-AmxFunction {
    $source = [IO.File]::ReadAllText((Join-Path $integration 'powershell\automexia.ps1'), $utf8)
    $start = $source.IndexOf('function global:amx {')
    if ($start -lt 0) { throw 'the PowerShell amx function is missing' }
    $depth = 0
    for ($index = $start; $index -lt $source.Length; $index++) {
        if ($source[$index] -eq '{') { $depth++ }
        elseif ($source[$index] -eq '}') {
            $depth--
            if ($depth -eq 0) { return $source.Substring($start, $index - $start + 1) + "`r`n" }
        }
    }
    throw 'the PowerShell amx function has unbalanced braces'
}

# A user's session runs with the default preference, so the case does too: under
# Stop, Windows PowerShell 5.1 turns a native command's stderr text into a
# terminating error whenever its own stderr is redirected, as it is here.
$powerShellCase = @'
$ErrorActionPreference = 'Continue'
. $args[0]
$env:AUTOMEXIA_CLI = $args[1]
Set-Location -LiteralPath $args[2]
amx cd desktop
Write-Output ('AMXCD|entered|' + (Get-Location).Path)
Set-Location -LiteralPath $args[2]
amx cd gone 2>$null
Write-Output ('AMXCD|failed|' + $LASTEXITCODE + '|' + (Get-Location).Path)
amx cd
amx cd --print desktop
amx cd -x
amx google query
'@

$expectedCalls = @(
    'cd --print desktop',
    'cd --print gone',
    'cd',
    'cd --print desktop',
    'cd -x',
    'google query'
)

try {
    $bin = Join-Path $work 'bin'
    $desktop = Join-Path $work 'Desktop folder'
    $accent = Join-Path $work ('Caf' + [char]0x00E9 + ' folder')
    $elsewhere = Join-Path $work 'elsewhere'
    foreach ($directory in @($bin, $desktop, $accent, $elsewhere)) {
        [void](New-Item -ItemType Directory -Path $directory)
    }
    [IO.File]::WriteAllText((Join-Path $bin 'desktop.txt'), $desktop + "`r`n", $utf8)
    [IO.File]::WriteAllText((Join-Path $bin 'accent.txt'), $accent + "`r`n", $utf8)
    $helper = Join-Path $bin 'helper.cmd'
    $calls = Join-Path $bin 'calls.log'
    [IO.File]::WriteAllText($helper, (@(
        '@echo off',
        '>>"%~dp0calls.log" echo %*',
        'if /I "%~1"=="cd" if /I "%~2"=="--print" (',
        '  if /I "%~3"=="desktop" ( type "%~dp0desktop.txt" & exit /b 0 )',
        '  if /I "%~3"=="accent" ( type "%~dp0accent.txt" & exit /b 0 )',
        '  if /I "%~3"=="gone" ( echo that folder does not exist 1>&2 & exit /b 1 )',
        '  exit /b 2',
        ')',
        'echo forwarded: %*'
    ) -join "`r`n") + "`r`n", [Text.Encoding]::ASCII)

    # ---- PowerShell: the real amx function in each installed engine --------
    $function = Join-Path $work 'amx-function.ps1'
    $case = Join-Path $work 'case.ps1'
    [IO.File]::WriteAllText($function, (Get-AmxFunction), $utf8)
    [IO.File]::WriteAllText($case, $powerShellCase, $utf8)
    $engines = @(@{ Name = 'Windows PowerShell 5.1'; Program = (Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe') })
    $pwsh = Get-Command pwsh.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($pwsh) {
        $engines += @{ Name = 'PowerShell 7'; Program = $pwsh.Source }
    } else {
        Write-Host 'SKIP: PowerShell 7 is not installed'
    }
    foreach ($engine in $engines) {
        if (-not (Test-Path -LiteralPath $engine.Program)) { throw "$($engine.Name) is not installed" }
        if (Test-Path -LiteralPath $calls) { Remove-Item -LiteralPath $calls }
        # Another host's module path can break an engine that does not own it.
        $result = Invoke-Native $engine.Program @(
            '-NoLogo', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
            '-File', $case, $function, $helper, $elsewhere
        ) @{ PSModulePath = $null }
        $marks = @($result.Output -split "\r?\n" | Where-Object { $_.StartsWith($mark) })
        if ($marks.Count -ne 2) {
            throw "$($engine.Name): expected two result marks, got $($marks.Count)`n$($result.Output)`n$($result.Error)"
        }
        $entered = $marks[0].Split('|', 3)
        if ($entered[1] -ne 'entered' -or -not (Test-SamePath $entered[2] $desktop)) {
            throw "$($engine.Name): amx cd desktop did not enter the printed folder: $($marks[0])"
        }
        $failed = $marks[1].Split('|', 4)
        if ($failed[1] -ne 'failed' -or $failed[2] -eq '0' -or -not (Test-SamePath $failed[3] $elsewhere)) {
            throw "$($engine.Name): a failed lookup must keep the directory and return nonzero: $($marks[1])"
        }
        $forwarded = @(Get-Content -LiteralPath $calls | ForEach-Object { $_.Trim() })
        Assert-Equal ($forwarded -join ';') ($expectedCalls -join ';') "$($engine.Name): the helper saw different calls"
        if ($result.Output -notmatch 'forwarded: cd\s' -or $result.Output -notmatch 'forwarded: google query') {
            throw "$($engine.Name): listing and other commands must reach the helper unchanged`n$($result.Output)"
        }
        Write-Host "PASS: $($engine.Name) amx cd enters the printed folder, keeps the directory on failure and forwards everything else"
    }

    # ---- Command Prompt: the real integration file and its macro ------------
    $cmdRoot = Join-Path $work 'cmd'
    [void](New-Item -ItemType Directory -Path $cmdRoot)
    $generated = Join-Path $cmdRoot 'automexia.cmd'
    $source = [IO.File]::ReadAllText((Join-Path $integration 'cmd\automexia.cmd'), [Text.Encoding]::ASCII)
    $source = $source.Replace('__AUTOMEXIA_CMD_USER_BASE64__', [Convert]::ToBase64String($utf8.GetBytes('alice')))
    $source = $source.Replace('__AUTOMEXIA_CMD_PATH_BASE64__', [Convert]::ToBase64String($utf8.GetBytes('C:\AutomexiaFixtures\cmd.exe')))
    [IO.File]::WriteAllText($generated, ([regex]::Replace($source, "\r?\n", "`r`n")), [Text.Encoding]::ASCII)
    Copy-Item -LiteralPath (Join-Path $integration 'cmd\automexia-alias-loader.ps1') -Destination $cmdRoot
    $configHome = Join-Path $cmdRoot 'empty-config'
    $pathProgram = Join-Path $work 'path-program'
    [void](New-Item -ItemType Directory -Path $pathProgram)
    [IO.File]::WriteAllText((Join-Path $pathProgram 'amxcd.cmd'), "@echo mine`r`n", [Text.Encoding]::ASCII)

    # Macros live in the console, shared with the caller: clear first, load, list.
    function Get-CmdMacros([hashtable]$Settings) {
        $lines = @('@echo off', 'chcp 65001>nul')
        foreach ($name in $macroNames) { $lines += "doskey $name=" }
        foreach ($name in $Settings.Keys) {
            if ($null -ne $Settings[$name]) { $lines += ('set "{0}={1}"' -f $name, $Settings[$name]) }
        }
        $lines += 'set "TERM_PROGRAM=Automexia"'
        $lines += ('set "AUTOMEXIA_CONFIG_HOME={0}"' -f $configHome)
        $lines += 'set "AUTOMEXIA_CMD_REFERENCE_V1="'
        $lines += ('call "{0}"' -f $generated)
        # The integration writes identity bytes without a newline; start a fresh line.
        $lines += 'echo.'
        $lines += 'doskey /macros'
        $probe = Join-Path $cmdRoot 'probe.cmd'
        [IO.File]::WriteAllText($probe, ($lines -join "`r`n") + "`r`n", [Text.Encoding]::ASCII)
        $environment = @{ AUTOMEXIA_AMX = $null; AUTOMEXIA_CLI_CMD = $null }
        $result = Invoke-Native $env:ComSpec @('/d', '/c', $probe) $environment
        $macros = @{}
        foreach ($line in ($result.Output -split "\r?\n")) {
            $index = $line.IndexOf('=')
            if ($index -gt 0) { $macros[$line.Substring(0, $index)] = $line.Substring($index + 1) }
        }
        return $macros
    }

    $cli = @{ AUTOMEXIA_CLI_CMD = $helper }
    $default = Get-CmdMacros $cli
    $expectedMacro = 'for /f "usebackq delims=" %i in (`"' + $helper + '" cd --print $*`) do @cd /d "%i"'
    if (-not $default.ContainsKey('amxcd')) {
        throw "Command Prompt integration defined no amxcd macro (macro table: $($default.Keys -join ', '))"
    }
    Assert-Equal $default['amxcd'] $expectedMacro 'the amxcd macro text'
    Assert-Equal $default['amx'] ('"' + $helper + '" $*') 'the amx macro must still pass the line through once'
    Write-Host 'PASS: Command Prompt defines amxcd and leaves the amx macro as it was'

    $off = Get-CmdMacros @{ AUTOMEXIA_CLI_CMD = $helper; AUTOMEXIA_AMX = '0' }
    if ($off.ContainsKey('amxcd') -or $off.ContainsKey('amx')) {
        throw 'AUTOMEXIA_AMX=0 must define neither macro'
    }
    $none = Get-CmdMacros @{}
    if ($none.ContainsKey('amxcd')) { throw 'amxcd must not be defined without the helper path' }
    $existingExe = Get-CmdMacros @{ AUTOMEXIA_CLI_CMD = $helper; PATH = ($pathProgram + ';%PATH%') }
    if ($existingExe.ContainsKey('amxcd')) { throw 'an existing amxcd program must keep precedence' }
    Write-Host 'PASS: Command Prompt amxcd honors AUTOMEXIA_AMX=0, a missing helper and an existing program'

    # An existing user macro must survive the load: define it, then load.
    $preloadProbe = Join-Path $cmdRoot 'preload.cmd'
    $preloadLines = @('@echo off', 'chcp 65001>nul')
    foreach ($name in $macroNames) { $preloadLines += "doskey $name=" }
    $preloadLines += 'doskey amxcd=echo mine'
    $preloadLines += 'set "TERM_PROGRAM=Automexia"'
    $preloadLines += ('set "AUTOMEXIA_CLI_CMD={0}"' -f $helper)
    $preloadLines += ('set "AUTOMEXIA_CONFIG_HOME={0}"' -f $configHome)
    $preloadLines += ('call "{0}"' -f $generated)
    $preloadLines += 'echo.'
    $preloadLines += 'doskey /macros'
    [IO.File]::WriteAllText($preloadProbe, ($preloadLines -join "`r`n") + "`r`n", [Text.Encoding]::ASCII)
    $preload = Invoke-Native $env:ComSpec @('/d', '/c', $preloadProbe) @{ AUTOMEXIA_AMX = $null }
    $kept = @($preload.Output -split "\r?\n" | Where-Object { $_.StartsWith('amxcd=') })
    Assert-Equal ($kept -join ';') 'amxcd=echo mine' 'an existing amxcd macro must be kept'
    Write-Host 'PASS: Command Prompt keeps a macro the user already defined'

    # Replay the listed macro the way a prompt runs it, once per case.
    function Invoke-CmdMacro([string]$Arguments) {
        $body = $default['amxcd'].Replace('%i', '%%i').Replace('$*', $Arguments)
        $replay = Join-Path $cmdRoot 'replay.cmd'
        $cwd = Join-Path $cmdRoot 'cwd.txt'
        if (Test-Path -LiteralPath $cwd) { Remove-Item -LiteralPath $cwd }
        [IO.File]::WriteAllText($replay, (@(
            '@echo off',
            'for /f "tokens=2 delims=:" %%c in (''chcp'') do set "AMXCD_OLD_CP=%%c"',
            'chcp 65001>nul',
            ('cd /d "{0}"' -f $elsewhere),
            $body,
            ('>"{0}" echo %CD%' -f $cwd),
            'chcp %AMXCD_OLD_CP% >nul'
        ) -join "`r`n") + "`r`n", [Text.Encoding]::ASCII)
        $result = Invoke-Native $env:ComSpec @('/d', '/c', $replay)
        if (-not (Test-Path -LiteralPath $cwd)) {
            throw "replay of amxcd $Arguments did not finish`n$($result.Output)`n$($result.Error)"
        }
        return [IO.File]::ReadAllText($cwd, $utf8).Trim()
    }

    $entered = Invoke-CmdMacro 'desktop'
    if (-not (Test-SamePath $entered $desktop)) { throw "amxcd desktop did not enter the folder: $entered" }
    $entered = Invoke-CmdMacro 'accent'
    if (-not (Test-SamePath $entered $accent)) { throw "amxcd must enter a folder with accents under UTF-8: $entered" }
    $kept = Invoke-CmdMacro 'gone'
    if (-not (Test-SamePath $kept $elsewhere)) { throw "a failed lookup must keep the directory: $kept" }
    Write-Host 'PASS: Command Prompt amxcd enters a folder with spaces and accents and keeps the directory on failure'
} finally {
    # Leave the shared console as it was found.
    foreach ($name in $macroNames) { [void](Invoke-Native $env:ComSpec @('/d', '/c', "doskey $name=")) }
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue }
}

Write-Host 'PASS: amx cd native Windows shell checks'
