$ErrorActionPreference = 'Stop'

# Cargo can inherit PowerShell 7's PSModulePath when launching Windows
# PowerShell 5.1. Resolve the ACL cmdlet from this host's bundled module so
# auto-loading cannot import incompatible Security type data from another host.
Import-Module (Join-Path $PSHOME 'Modules\Microsoft.PowerShell.Security\Microsoft.PowerShell.Security.psd1') -ErrorAction Stop

function Test-AutomexiaEquivalentFileAccess([string]$Expected, [string]$Actual) {
    # File.Replace can mark an unchanged inherited DACL as auto-inherited.
    # Compare every descriptor bit and ACE except that bookkeeping flag;
    # protection, inheritance rules, order, identities and rights must survive.
    # https://learn.microsoft.com/windows/win32/secauthz/security-descriptor-control
    $descriptors = foreach ($sddl in @($Expected, $Actual)) {
        $descriptor = [Security.AccessControl.RawSecurityDescriptor]::new($sddl)
        $flags = [int]$descriptor.ControlFlags -band
            (-bnot [int][Security.AccessControl.ControlFlags]::DiscretionaryAclAutoInherited)
        $descriptor.SetFlags([Security.AccessControl.ControlFlags]$flags)
        $bytes = New-Object byte[] $descriptor.BinaryLength
        $descriptor.GetBinaryForm($bytes, 0)
        [Convert]::ToBase64String($bytes)
    }
    return $descriptors[0] -ceq $descriptors[1]
}

$accessFixture = 'D:(A;ID;FA;;;BA)(A;ID;FR;;;BU)'
if (-not (Test-AutomexiaEquivalentFileAccess $accessFixture 'D:AI(A;ID;FA;;;BA)(A;ID;FR;;;BU)')) {
    throw 'ACL preservation comparison rejected only the auto-inherited bookkeeping flag'
}
foreach ($changedAccess in @(
    'D:(A;ID;FA;;;BA)(A;ID;FW;;;BU)', # Changed rights.
    'D:(A;ID;FA;;;BA)', # Removed ACE.
    'D:(A;ID;FR;;;BU)(A;ID;FA;;;BA)', # Reordered ACEs.
    'D:P(A;ID;FA;;;BA)(A;ID;FR;;;BU)', # Changed DACL protection.
    'D:(A;;FA;;;BA)(A;ID;FR;;;BU)', # Changed inheritance.
    'D:(D;ID;FA;;;BA)(A;ID;FR;;;BU)', # Changed allow/deny type.
    'D:(A;ID;FA;;;SY)(A;ID;FR;;;BU)', # Changed identity.
    'D:AR(A;ID;FA;;;BA)(A;ID;FR;;;BU)' # Changed inheritance request.
)) {
    if (Test-AutomexiaEquivalentFileAccess $accessFixture $changedAccess) {
        throw 'ACL preservation comparison accepted changed access semantics'
    }
}
if (Test-AutomexiaEquivalentFileAccess 'O:SYG:SY' 'O:SYG:SYD:') {
    throw 'ACL preservation comparison ignored DACL presence'
}

$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$integration = Join-Path $root 'shell-integration\powershell\automexia.ps1'
$integrationSource = Get-Content -LiteralPath $integration -Raw
$env:TERM_PROGRAM = 'Automexia'

# Exercise the real accepted-line wrapper without reading from a console. The
# prompt must emit D only after this input owner returns a line, not on redraw.
Import-Module PSReadLine -ErrorAction Stop
function global:PSConsoleHostReadLine { return 'fixture accepted line' }

function Remove-AutomexiaAnsiFormatting {
    param([AllowNull()][string]$Text)

    if ([string]::IsNullOrEmpty($Text)) {
        return $Text
    }

    # Formatting tests compare semantic text, not presentation bytes. PowerShell 7
    # can preserve ANSI depending on $PSStyle.OutputRendering, while Windows
    # PowerShell 5.1 has different redirection behavior. Strip CSI/SGR sequences
    # before assertions so the contract is stable across supported hosts.
    $esc = [char]27
    return [regex]::Replace($Text, "$esc\[[0-9;?]*[ -/]*[@-~]", '')
}

. $integration
$firstPrompt = (Get-Command prompt).ScriptBlock.ToString()
. $integration
$secondPrompt = (Get-Command prompt).ScriptBlock.ToString()

if (-not $global:AutomexiaShellIntegrationLoaded) { throw 'integration guard was not set' }
if ($firstPrompt -ne $secondPrompt) { throw 'second source changed the prompt handler' }
if ($secondPrompt -notmatch '\[char\]0x03BB') { throw 'prompt does not generate lambda from U+03BB' }
if ($secondPrompt -match 'alias docker|alias kubectl|function ax|function kgp') { throw 'integration adds forbidden commands' }
if ($integrationSource -match 'function\s+(global:)?ls\b|Set-Alias\s+ls') { throw 'PowerShell integration replaces native ls semantics' }
if ($integrationSource -notmatch 'function global:Invoke-AutomexiaCmd' -or
    $integrationSource -notmatch 'Set-Alias -Name cmd' -or
    $integrationSource -match '(?im)^\s*Start-Process\b') {
    throw 'PowerShell does not keep an interactive CMD launch inside the existing Automexia PTY'
}
if ([Environment]::OSVersion.Platform -eq [PlatformID]::Win32NT) {
    if ($script:AutomexiaOsName -ne 'V2luZG93cw==' -or
        $script:AutomexiaOsDistro -ne '' -or $script:AutomexiaOsVersion -ne '') {
        throw 'Native PowerShell must publish Windows and clear guest WSL identity'
    }
}
foreach ($identityField in @('automexia_os_name', 'automexia_distro', 'automexia_os_version')) {
    if ((Get-Command Publish-AutomexiaPowerShellIdentity).ScriptBlock.ToString() -notmatch [regex]::Escape("SetUserVar=$identityField=")) {
        throw "PowerShell does not replay cached identity field: $identityField"
    }
}
if ($integrationSource -notmatch 'SetUserVar=automexia_shell_name=UG93ZXJTaGVsbA==') { throw 'PowerShell does not publish its real shell name' }
if ($integrationSource -notmatch 'SetUserVar=automexia_shell_user=') { throw 'PowerShell does not publish its explicit user identity' }
if ($integrationSource -notmatch 'SetUserVar=automexia_shell_path=') { throw 'PowerShell does not publish its executable path' }
if ($integrationSource -notmatch 'function script:Publish-AutomexiaPowerShellIdentity' -or
    $firstPrompt -notmatch 'Publish-AutomexiaPowerShellIdentity') {
    throw 'PowerShell does not restore parent identity on every prompt after a nested shell exits'
}
if ($integrationSource -notmatch '133;P;k=c;aid=') { throw 'PowerShell prompt has no terminal-owned semantic-row marker' }
if ($integrationSource -match 'Get-AutomexiaGitSegment|gitSegment') { throw 'PowerShell still duplicates Git context on the editable path row' }
$global:LASTEXITCODE = 73
$emittedFirst = & prompt
$emittedSecond = & prompt
if ($script:AutomexiaPromptGeneration -ne 2) { throw 'PowerShell prompt identity does not advance once per prompt' }
if ($emittedFirst -notmatch [char]0x03BB) { throw 'PowerShell editable row has no lambda prompt' }
if ($emittedFirst -notmatch '133;B') { throw 'PowerShell editable row has no OSC 133 input marker' }
if ($emittedFirst -match [regex]::Escape((Get-Location).Path)) { throw 'PowerShell path is still owned by the PSReadLine prompt' }
if ($integrationSource -notmatch '\$continuation\s*\+\s*\$pathPrompt\s*\+\s*"`r`n"\s*\+\s*\$continuation') { throw 'PowerShell does not emit a terminal-owned complete-path row' }
if ($integrationSource -notmatch 'return\s+\$lambda\s*\+\s*\$input' -or $integrationSource -match 'return\s+\$pathPrompt') { throw 'PowerShell does not limit PSReadLine ownership to the editable lambda row' }
if ($integrationSource -match '\.\.\.[\\/]') { throw 'PowerShell prompt still truncates the current path' }
if ($global:LASTEXITCODE -ne 73) { throw 'PowerShell prompt changed LASTEXITCODE' }
# A directory name is attacker-controlled on Unix-like hosts. It must never end
# an OSC sequence early, so the location report is percent-encoded and control
# characters never reach the window title or the prompt path row.
$escapeCharacter = [char]27
$bellCharacter = [char]7
$hostileDirectory = "C:/x$escapeCharacter]52;c;SGVsbG8=${bellCharacter}y;a?b#c%20 Z$([char]0x00EB)"
$expectedOsc7Path = 'C:/x%1B%5D52%3Bc%3BSGVsbG8%3D%07y%3Ba%3Fb%23c%2520%20Z%C3%AB'
if ((ConvertTo-AutomexiaOsc7Path -Path $hostileDirectory) -cne $expectedOsc7Path) {
    throw 'PowerShell does not percent-encode a hostile directory name in OSC 7'
}
if ((ConvertTo-AutomexiaOsc7Path -Path 'C:/Users/plain-name_1/src.d') -cne 'C:/Users/plain-name_1/src.d') {
    throw 'PowerShell changed a directory name that needs no encoding'
}
if ((Remove-AutomexiaControlCharacters -Text "a${escapeCharacter}b$([char]0x0085)c$bellCharacter") -cne 'abc') {
    throw 'PowerShell does not remove control characters from window-title text'
}
if ((Remove-AutomexiaControlCharacters -Text "a${escapeCharacter}b$bellCharacter" -Replacement '?') -cne 'a?b?') {
    throw 'PowerShell does not replace control characters in the prompt path'
}
$styledHostilePath = Format-AutomexiaPromptPath -Path "C:/x${escapeCharacter}]52;c;y${bellCharacter}z/leaf"
if ($styledHostilePath -match "${bellCharacter}" -or
    ($styledHostilePath -replace "$escapeCharacter\[[0-9;]*m", '').Contains([string]$escapeCharacter)) {
    throw 'PowerShell prompt path row still carries a raw control character from the directory name'
}
$previousConsoleOut = [Console]::Out
$redrawConsoleOut = New-Object System.IO.StringWriter
try {
    [Console]::SetOut($redrawConsoleOut)
    $null = & prompt
} finally {
    [Console]::SetOut($previousConsoleOut)
}
if ($redrawConsoleOut.ToString().Contains('133;D')) {
    throw 'PowerShell redraw emitted a command result without an accepted line'
}
$redrawConsoleOut.Dispose()
# A shell-only failure must not inherit a stale successful native exit code.
# The prompt may read LASTEXITCODE but must not change this user-owned value.
$global:LASTEXITCODE = 0
$failureConsoleOut = New-Object System.IO.StringWriter
try {
    [Console]::SetOut($failureConsoleOut)
    if ((PSConsoleHostReadLine) -cne 'fixture accepted line') {
        throw 'PowerShell accepted-line wrapper did not return the fixture input'
    }
    Write-Error 'AUTOMEXIA_SEMANTIC_FAILURE_PROBE' -ErrorAction SilentlyContinue
    $emittedFailure = & prompt
} finally {
    [Console]::SetOut($previousConsoleOut)
}
$failureLifecycle = $failureConsoleOut.ToString()
$failureConsoleOut.Dispose()
if ($failureLifecycle -notmatch [regex]::Escape("$([char]27)]133;D;1$([char]7)")) {
    throw 'PowerShell shell-only failure was misclassified by stale LASTEXITCODE'
}
if ($global:LASTEXITCODE -ne 0) {
    throw 'PowerShell failure classification changed user-owned LASTEXITCODE'
}

$cmdAlias = Get-Command cmd -ErrorAction Stop
$cmdExeAlias = Get-Command cmd.exe -ErrorAction Stop
if ($cmdAlias.CommandType -ne 'Alias' -or $cmdAlias.Definition -ne 'Invoke-AutomexiaCmd' -or
    $cmdExeAlias.CommandType -ne 'Alias' -or $cmdExeAlias.Definition -ne 'Invoke-AutomexiaCmd') {
    throw 'PowerShell cmd/cmd.exe entry points do not resolve to the in-pane launcher'
}

# Replace only the executable with a harmless command and prove a truly bare
# invocation selects /D /K integration. This catches PowerShell's subtle null
# pipeline behavior without opening an interactive CMD child.
$previousCmdExecutable = $script:AutomexiaCmdExecutable
$previousCmdIntegration = $script:AutomexiaCmdIntegration
$previousCmdReferenceVersion = $env:AUTOMEXIA_CMD_REFERENCE_V1
$previousCmdUser = $env:AUTOMEXIA_CMD_USER_BASE64
try {
    $script:AutomexiaCmdExecutable = 'Write-Output'
    $script:AutomexiaCmdIntegration = $integration
    $bareCmdArguments = @(& Invoke-AutomexiaCmd)
    if ($bareCmdArguments.Count -ne 3 -or
        $bareCmdArguments[0] -ne '/D' -or
        $bareCmdArguments[1] -ne '/K' -or
        $bareCmdArguments[2] -notmatch '^chcp 65001>nul & set "AUTOMEXIA_CMD_PROMPT_GLYPH=.+?" & call "') {
        throw 'Bare cmd was mistaken for an explicit empty argument and skipped integration'
    }
    # New applications advertise the bounded reference wire format. A nested
    # launch must supply both fields and the matching token, then restore its
    # caller's environment even when the child reports failure.
    function global:Test-AutomexiaCmdIdentity {
        param([Parameter(ValueFromRemainingArguments = $true)][object[]]$NativeArgs)
        $referenceHash = [Security.Cryptography.SHA256]::Create()
        try {
            $identity = [Environment]::UserName + [char]0 + 'Test-AutomexiaCmdIdentity'
            $expected = ([BitConverter]::ToString($referenceHash.ComputeHash([Text.Encoding]::UTF8.GetBytes($identity)))).Replace('-', '').Substring(0, 32).ToLowerInvariant()
        } finally { $referenceHash.Dispose() }
        if ($env:AUTOMEXIA_CMD_REFERENCE -ne $expected -or
            [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($env:AUTOMEXIA_CMD_REFERENCE_BASE64)) -ne $expected -or
            [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($env:AUTOMEXIA_CMD_PATH_BASE64)) -ne 'Test-AutomexiaCmdIdentity') {
            throw 'Nested CMD identity reference does not match its launch identity'
        }
        $global:LASTEXITCODE = 7
    }
    $env:AUTOMEXIA_CMD_REFERENCE_V1 = '1'
    $env:AUTOMEXIA_CMD_USER_BASE64 = 'Zml4dHVyZS1wYXJlbnQ='
    $script:AutomexiaCmdExecutable = 'Test-AutomexiaCmdIdentity'
    Invoke-AutomexiaCmd
    if ($env:AUTOMEXIA_CMD_USER_BASE64 -ne 'Zml4dHVyZS1wYXJlbnQ=' -or $script:AutomexiaWrappedNativeExitCode -ne 7) {
        throw 'Nested CMD reference launch leaked environment or lost native exit status'
    }
} finally {
    $script:AutomexiaCmdExecutable = $previousCmdExecutable
    $script:AutomexiaCmdIntegration = $previousCmdIntegration
    [Environment]::SetEnvironmentVariable('AUTOMEXIA_CMD_REFERENCE_V1', $previousCmdReferenceVersion, 'Process')
    [Environment]::SetEnvironmentVariable('AUTOMEXIA_CMD_USER_BASE64', $previousCmdUser, 'Process')
    Remove-Item Function:Test-AutomexiaCmdIdentity -ErrorAction SilentlyContinue
}

# A wrapped native command must publish its exact exit status. PowerShell
# otherwise reports a function invocation itself as successful even when the
# native child failed, which would paint a false-success result boundary.
$nativeFailureConsoleOut = New-Object System.IO.StringWriter
try {
    [Console]::SetOut($nativeFailureConsoleOut)
    if ((PSConsoleHostReadLine) -cne 'fixture accepted line') {
        throw 'PowerShell accepted-line wrapper did not return the fixture input'
    }
    & cmd /D /C 'exit /b 7'
    $emittedNativeFailure = & prompt
} finally {
    [Console]::SetOut($previousConsoleOut)
}
$nativeFailureLifecycle = $nativeFailureConsoleOut.ToString()
$nativeFailureConsoleOut.Dispose()
if ($nativeFailureLifecycle -notmatch [regex]::Escape("$([char]27)]133;D;7$([char]7)")) {
    throw 'PowerShell wrapped native failure did not preserve its exact exit status'
}
if ($global:LASTEXITCODE -ne 7) {
    throw 'PowerShell wrapped native failure changed user-owned LASTEXITCODE'
}

$nativeCmdResult = (& cmd /D /C 'echo AUTOMEXIA_CMD_NATIVE_OK' | Out-String).Trim()
if ($nativeCmdResult -ne 'AUTOMEXIA_CMD_NATIVE_OK') {
    throw 'Explicit cmd /c behavior was changed by Automexia integration'
}

# keep-shell-prompt leaves the person's own prompt in place. The integration
# loads once per process, so a fresh host of the same kind runs this.
$keptPromptScript = Join-Path ([IO.Path]::GetTempPath()) "automexia-kept-prompt-$PID.ps1"
@'
param([string]$Integration)
$ErrorActionPreference = 'Stop'
$env:TERM_PROGRAM = 'Automexia'
function global:prompt { "OWN[$?]> " }
$captured = New-Object System.IO.StringWriter
$original = [Console]::Out
try {
    [Console]::SetOut($captured)
    . $Integration
    Get-Item -LiteralPath (Join-Path $Integration 'missing') -ErrorAction SilentlyContinue
    $failed = prompt
    $null = 1
    $succeeded = prompt
} finally {
    [Console]::SetOut($original)
}
$esc = [char]27
$bel = [char]7
$expectedFailed = [regex]::Escape("$esc]133;A;aid=1$($bel)OWN[False]> $esc]133;B")
$expectedSucceeded = [regex]::Escape("$esc]133;A;aid=2$($bel)OWN[True]> $esc]133;B")
if ($failed -notmatch "^$expectedFailed") { throw "kept prompt after a failure: $failed" }
if ($succeeded -notmatch "^$expectedSucceeded") { throw "kept prompt after success: $succeeded" }
if (-not $captured.ToString().Contains("SetUserVar=semantic_prompt_style=b3du$bel")) {
    throw 'the kept prompt was not reported to the terminal'
}
'@ | Set-Content -LiteralPath $keptPromptScript -Encoding UTF8
$hostExecutable = (Get-Process -Id $PID).Path
try {
    $env:AUTOMEXIA_KEEP_PROMPT = '1'
    & $hostExecutable -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File $keptPromptScript $integration
    if ($LASTEXITCODE -ne 0) { throw 'PowerShell did not keep the user''s own prompt' }
} finally {
    Remove-Item Env:AUTOMEXIA_KEEP_PROMPT -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $keptPromptScript -Force -ErrorAction SilentlyContinue
}

$samplePath = "D:\cloud project\$([char]0x00E9)\automexia-terminal"
$styledPath = Format-AutomexiaPromptPath -Path $samplePath
$escape = [char]27
$plainStyledPath = [regex]::Replace($styledPath, "$escape\[[0-9;]*m", '')
if ($plainStyledPath -cne $samplePath) {
    throw 'PowerShell semantic path coloring changed the literal copied path'
}
$expectedStyledPath =
    "$escape[34mD:" +
    "$escape[90m\" +
    "$escape[36mcloud project" +
    "$escape[90m\" +
    "$escape[35m$([char]0x00E9)" +
    "$escape[90m\" +
    "$escape[32mautomexia-terminal" +
    "$escape[0m"
if ($styledPath -cne $expectedStyledPath) {
    throw 'PowerShell path roles are not root/parent/separator/current-directory ordered'
}
if ((Format-AutomexiaPromptPath -Path $samplePath) -cne $styledPath) {
    throw 'PowerShell path-color cache is not stable for an unchanged directory'
}

$formatPath = Join-Path $root 'shell-integration\powershell\automexia.format.ps1xml'
if (-not (Test-Path -LiteralPath $formatPath)) { throw 'PowerShell filesystem icon view is missing' }
$formatSource = Get-Content -LiteralPath $formatPath -Raw
if ($formatSource -notmatch 'ReparsePoint' -or $formatSource -notmatch '0xF481') {
    throw 'PowerShell filesystem view has no differentiated symlink icon'
}
foreach ($categoryContract in @(
    @{ Pattern = 'secret\|secrets\|private'; Glyph = '0xF0250'; Color = '31' },
    @{ Pattern = 'config\|configs\|configuration'; Glyph = '0xF107F'; Color = '33' },
    @{ Pattern = 'logs\?\|logfiles'; Glyph = '0xF0C82'; Color = '93' },
    @{ Pattern = 'apps\?\|src\|source'; Glyph = '0xF19F6'; Color = '36' },
    @{ Pattern = 'docs\?\|documentation'; Glyph = '0xF10B7'; Color = '32' },
    @{ Pattern = 'tests\?\|specs'; Glyph = '0xF197E'; Color = '35' },
    @{ Pattern = 'target\|build\|dist'; Glyph = '0xF0D0B'; Color = '91' },
    @{ Pattern = 'data\|db\|database'; Glyph = '0xF12E3'; Color = '34' }
)) {
    if ($formatSource -notmatch $categoryContract.Pattern -or
        $formatSource -notmatch $categoryContract.Glyph -or
        $formatSource -notmatch "ansiColor = '$($categoryContract.Color)'") {
        throw "PowerShell filesystem taxonomy is missing $($categoryContract.Pattern)"
    }
}
if ($formatSource -notmatch 'PSVersionTable\.PSVersion\.Major -ge 7') {
    throw 'PowerShell category colors do not protect Windows PowerShell 5 table width'
}
if ($formatSource -notmatch '\[Console\]::IsOutputRedirected' -or
    $formatSource -notmatch 'WindowSize\.Width -ge 96' -or
    $formatSource -notmatch '\$\{ansiColor\}m') {
    throw 'Windows PowerShell 5 does not use the width-safe direct-VT category palette'
}
# Listing colors name ANSI palette entries so they follow the active theme.
if ($formatSource -match '38;[25];') {
    throw 'PowerShell category colors bypass the terminal theme with fixed values'
}
$formatDeadline = [DateTime]::UtcNow.AddSeconds(2)
do {
    $formatView = (Get-FormatData -TypeName System.IO.FileInfo).FormatViewDefinition |
        Where-Object Name -eq 'AutomexiaFileSystem'
    if (-not $formatView) { Start-Sleep -Milliseconds 25 }
} while (-not $formatView -and [DateTime]::UtcNow -lt $formatDeadline)
if (-not $formatView) { throw 'PowerShell filesystem icon view was not loaded' }
if ($integrationSource -match '(?m)^\s*Register-EngineEvent\b' -or
    $integrationSource -match '\[System\.Timers\.Timer\]') {
    throw 'PowerShell presentation setup must not run from an asynchronous event callback'
}
if ($integrationSource -match 'Set-PSReadLineOption\s+-AddToHistoryHandler' -or
    $integrationSource -notmatch 'function global:PSConsoleHostReadLine' -or
    $integrationSource -notmatch 'AutomexiaOriginalPSConsoleHostReadLine') {
    throw 'PowerShell command-start integration does not preserve the PSReadLine history handler'
}
if ($integrationSource -notmatch '\$script:AutomexiaEsc\[0J') {
    throw 'PowerShell command acceptance must clear stale editor cells below the cursor'
}
$lsAlias = Get-Alias ls -ErrorAction SilentlyContinue
if (-not $lsAlias -or $lsAlias.Definition -ne 'Get-ChildItem') { throw 'PowerShell ls no longer resolves to Get-ChildItem' }
$folder = Get-Item -LiteralPath (Join-Path $root 'apps')
$rustFile = Get-Item -LiteralPath (Join-Path $root 'apps\automexia-terminal\src\lib.rs')
$filesystemObjects = @($folder, $rustFile)
if ($filesystemObjects[0] -isnot [System.IO.DirectoryInfo] -or $filesystemObjects[1] -isnot [System.IO.FileInfo]) {
    throw 'PowerShell icon view changed filesystem object types'
}
$formattedFilesystem = $filesystemObjects | Format-Table | Out-String -Width 180
$folderGlyph = [char]0xF07B
$sourceFolderGlyph = [char]::ConvertFromUtf32(0xF19F6)
$rustGlyph = [char]0xE7A8
$dockerGlyph = [char]0xF308
$kubernetesGlyph = [char]::ConvertFromUtf32(0xF10FE)
$terraformGlyph = [char]::ConvertFromUtf32(0xF1062)
$imageGlyph = [char]0xF1C5
$archiveGlyph = [char]0xF410
if ($formattedFilesystem -match '(?m)^\s*Icon(?:\s|$)') { throw 'PowerShell listing still exposes a standalone Icon column' }
if ($formattedFilesystem -notmatch '(?m)^Mode\s+Last Modified\s+Size\s+Name\s*$') {
    throw 'PowerShell listing headers are not Mode, Last Modified, Size, and Name'
}
if ($formattedFilesystem -notmatch [regex]::Escape("$sourceFolderGlyph apps\")) {
    throw 'PowerShell source-folder icon is not immediately before apps\ in the Name column'
}
if ($formattedFilesystem -notmatch [regex]::Escape("$rustGlyph lib.rs")) {
    throw 'PowerShell Rust icon is not immediately before lib.rs in the Name column'
}
if ($PSVersionTable.PSVersion.Major -lt 7 -and
    [Console]::IsOutputRedirected -and
    $formattedFilesystem.Contains([string][char]27)) {
    throw 'Redirected Windows PowerShell output unexpectedly contains category ANSI bytes'
}

$fixtureRoot = Join-Path ([IO.Path]::GetTempPath()) ("automexia-listing-{0}" -f [Guid]::NewGuid().ToString('N'))
try {
    $null = New-Item -ItemType Directory -Path $fixtureRoot
    $unicodeFolderName = 'folder space-é'
    $unicodeRustName = 'résumé space.rs'
    $longRustName = 'this is a very long Unicode-é-Rust-source-file-name.rs'
    $specialRustName = 'literal [x] $value.rs'
    $devopsNames = @('docker-compose.yml', 'Chart.yaml', 'main.tf', 'diagram.png', 'bundle.zip')
    $categoryFileNames = @('.env.production', 'service.log', 'state.db', 'settings.json', 'README.md', 'deploy.ps1', 'main.py')
    $categoryFolders = @('secret', 'config', 'logs', 'src', 'docs', 'tests', 'target', 'assets', 'packages', 'tools', 'data', 'cache', 'infra', 'packaging')
    $null = New-Item -ItemType Directory -Path (Join-Path $fixtureRoot $unicodeFolderName)
    foreach ($name in $categoryFolders) {
        $null = New-Item -ItemType Directory -Path (Join-Path $fixtureRoot $name)
    }
    $null = New-Item -ItemType File -Path (Join-Path $fixtureRoot $unicodeRustName)
    $null = New-Item -ItemType File -Path (Join-Path $fixtureRoot $longRustName)
    [IO.File]::WriteAllText((Join-Path $fixtureRoot $specialRustName), '')
    foreach ($name in $devopsNames) {
        $null = New-Item -ItemType File -Path (Join-Path $fixtureRoot $name)
    }
    foreach ($name in $categoryFileNames) {
        [IO.File]::WriteAllText((Join-Path $fixtureRoot $name), 'classification must use names only')
    }

    $cmdRoot = Join-Path $root 'shell-integration\cmd'
    $cmdIntegrationPath = Join-Path $cmdRoot 'automexia.cmd'
    $cmdListingPath = Join-Path $cmdRoot 'automexia-ls.ps1'
    $cmdLauncherPath = Join-Path $cmdRoot 'automexia-ls.cmd'
    $cmdAliasLoaderPath = Join-Path $cmdRoot 'automexia-alias-loader.ps1'
    foreach ($requiredCmdFile in @(
        $cmdIntegrationPath, $cmdListingPath, $cmdLauncherPath, $cmdAliasLoaderPath
    )) {
        if (-not (Test-Path -LiteralPath $requiredCmdFile)) {
            throw "CMD integration file is missing: $requiredCmdFile"
        }
    }
    $cmdSource = [IO.File]::ReadAllText($cmdIntegrationPath, [Text.Encoding]::UTF8)
    if ($cmdSource.ToCharArray() | Where-Object { [int]$_ -gt 127 } | Select-Object -First 1) {
        throw 'CMD integration source is not ASCII-safe and can be corrupted by the active console code page'
    }
    foreach ($contract in @(
        'SetUserVar=automexia_shell_name=Q01E',
        'SetUserVar=automexia_shell_user=%AUTOMEXIA_CMD_USER_BASE64%',
        'SetUserVar=automexia_shell_path=%AUTOMEXIA_CMD_PATH_BASE64%',
        'SetUserVar=automexia_distro=',
        'set "AUTOMEXIA_CMD_IDENTITY=',
        'set "AUTOMEXIA_CMD_DONE=%AUTOMEXIA_ESC%]133;D%AUTOMEXIA_ESC%\',
        'PROMPT=%AUTOMEXIA_CMD_IDENTITY%',
        'AUTOMEXIA_CMD_PROMPT_GLYPH',
        ']7;file:///$P',
        ']133;D',
        ']133;A',
        ']133;P;k=c',
        ']133;B',
        '[34m$P',
        'doskey ls=call',
        'doskey ll=call'
    )) {
        if ($cmdSource -notmatch [regex]::Escape($contract)) {
            throw "CMD integration is missing contract: $contract"
        }
    }
    if ($cmdSource -match 'doskey dir=') {
        throw 'CMD integration replaces the native DIR command'
    }

    $cmdListing = & $cmdListingPath -la $fixtureRoot | Out-String -Width 240
    if ($cmdListing -notmatch [regex]::Escape("$([char]::ConvertFromUtf32(0xF0250)) secret\") -or
        $cmdListing -notmatch [regex]::Escape("$rustGlyph $unicodeRustName")) {
        throw 'CMD ls helper does not retain Automexia category/file icons beside names'
    }

    # Generate the same account-specific batch installed by install-windows.ps1
    # and execute it inside a child CMD. This verifies prompt/identity state
    # without opening a window or depending on the caller's persistent profile.
    $cmdProbeRoot = Join-Path $fixtureRoot 'cmd-probe'
    $null = New-Item -ItemType Directory -Path $cmdProbeRoot
    $generatedCmd = Join-Path $cmdProbeRoot 'automexia.cmd'
    # The generated batch needs stable identity bytes, not the contributor's
    # account or executable path. Fictional values prove the same wire contract.
    $fixtureUser = 'alice'
    $fixtureShellPath = 'C:\AutomexiaFixtures\cmd.exe'
    $generatedSource = $cmdSource.Replace(
        '__AUTOMEXIA_CMD_USER_BASE64__',
        [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($fixtureUser))
    )
    $generatedSource = $generatedSource.Replace(
        '__AUTOMEXIA_CMD_PATH_BASE64__',
        [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($fixtureShellPath))
    )
    $generatedSource = [regex]::Replace($generatedSource, "\r?\n", "`r`n")
    [IO.File]::WriteAllText($generatedCmd, $generatedSource, [Text.Encoding]::ASCII)
    Copy-Item -LiteralPath $cmdAliasLoaderPath -Destination $cmdProbeRoot
    $probePath = Join-Path $cmdProbeRoot 'probe.cmd'
    $probeSource = "@echo off`r`ncall `"$generatedCmd`"`r`necho AUTOMEXIA_CMD_LOADED=%AUTOMEXIA_CMD_INTEGRATION_LOADED%`r`necho AUTOMEXIA_ALIAS_STATE=%AUTOMEXIA_ALIAS_STATE%`r`necho AUTOMEXIA_CMD_PROMPT=%PROMPT%`r`n"
    [IO.File]::WriteAllText($probePath, $probeSource, [Text.Encoding]::ASCII)
    $previousCmdPromptGlyph = $env:AUTOMEXIA_CMD_PROMPT_GLYPH
    $previousCmdConfigHome = $env:AUTOMEXIA_CONFIG_HOME
    $previousProbeReferenceVersion = $env:AUTOMEXIA_CMD_REFERENCE_V1
    try {
        # This existing generated-resource probe intentionally covers legacy
        # fallback. test_cmd_prompt.py owns native reference-v1 expansion.
        Remove-Item Env:AUTOMEXIA_CMD_REFERENCE_V1 -ErrorAction SilentlyContinue
        $env:AUTOMEXIA_CMD_PROMPT_GLYPH = [char]0x03BB
        $env:AUTOMEXIA_CONFIG_HOME = Join-Path $cmdProbeRoot 'empty-config'
        $cmdProbe = & $env:ComSpec /D /C $probePath | Out-String
    } finally {
        [Environment]::SetEnvironmentVariable('AUTOMEXIA_CMD_REFERENCE_V1', $previousProbeReferenceVersion, 'Process')
        if ($null -eq $previousCmdPromptGlyph) {
            Remove-Item Env:AUTOMEXIA_CMD_PROMPT_GLYPH -ErrorAction SilentlyContinue
        } else {
            $env:AUTOMEXIA_CMD_PROMPT_GLYPH = $previousCmdPromptGlyph
        }
        if ($null -eq $previousCmdConfigHome) {
            Remove-Item Env:AUTOMEXIA_CONFIG_HOME -ErrorAction SilentlyContinue
        } else {
            $env:AUTOMEXIA_CONFIG_HOME = $previousCmdConfigHome
        }
    }
    if ($cmdProbe -notmatch 'AUTOMEXIA_CMD_LOADED=1' -or
        $cmdProbe -notmatch 'AUTOMEXIA_ALIAS_STATE=UNSAFE_PERMISSIONS' -or
        $cmdProbe -notmatch [regex]::Escape('SetUserVar=automexia_shell_name=Q01E') -or
        $cmdProbe -notmatch [regex]::Escape(
            'SetUserVar=automexia_shell_user=' +
            [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($fixtureUser))) -or
        $cmdProbe -notmatch [regex]::Escape(
            'SetUserVar=automexia_shell_path=' +
            [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($fixtureShellPath))) -or
        $cmdProbe -notmatch [regex]::Escape(']7;file:///$P') -or
        $cmdProbe -notmatch [regex]::Escape('SetUserVar=automexia_prompt_active=MQ==') -or
        $cmdProbe -notmatch [regex]::Escape([char]0x03BB)) {
        throw 'Native CMD startup did not install repeatable identity, prompt, and UTF-8 metadata in-process'
    }

    $pipelineObjects = @(Get-ChildItem -LiteralPath $fixtureRoot |
        Where-Object Name -in @($unicodeFolderName, $unicodeRustName) |
        Sort-Object Name)
    if ($pipelineObjects.Count -ne 2 -or
        $pipelineObjects[0] -isnot [System.IO.DirectoryInfo] -or
        $pipelineObjects[1] -isnot [System.IO.FileInfo]) {
        throw 'PowerShell sorting or filtering no longer emits native DirectoryInfo/FileInfo values'
    }

    $unicodeListing = $pipelineObjects | Format-Table | Out-String -Width 240
    if ($unicodeListing -notmatch [regex]::Escape("$folderGlyph $unicodeFolderName\")) {
        throw 'PowerShell listing damaged a folder name containing spaces or Unicode'
    }

    $categoryListing = Get-ChildItem -LiteralPath $fixtureRoot |
        Where-Object Name -in $categoryFolders | Sort-Object Name |
        Format-Table | Out-String -Width 240
    foreach ($expectation in @(
        @{ Glyph = [char]::ConvertFromUtf32(0xF0250); Name = 'secret' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF107F); Name = 'config' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF0C82); Name = 'logs' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF19F6); Name = 'src' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF10B7); Name = 'docs' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF197E); Name = 'tests' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF0D0B); Name = 'target' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF024F); Name = 'assets' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF0253); Name = 'packages' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF19FC); Name = 'tools' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF12E3); Name = 'data' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF0ABA); Name = 'cache' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF0870); Name = 'infra' },
        @{ Glyph = [char]::ConvertFromUtf32(0xF06EB); Name = 'packaging' }
    )) {
        if ($categoryListing -notmatch [regex]::Escape("$($expectation.Glyph) $($expectation.Name)\")) {
            throw "PowerShell listing did not categorize the $($expectation.Name) folder"
        }
    }

    $categoryFileListing = Get-ChildItem -LiteralPath $fixtureRoot -Force |
        Where-Object Name -in $categoryFileNames | Sort-Object Name |
        Format-Table | Out-String -Width 240
    foreach ($expectation in @(
        @{ Glyph = [char]0xF023; Name = '.env.production' },
        @{ Glyph = [char]0xF15C; Name = 'service.log' },
        @{ Glyph = [char]0xF1C0; Name = 'state.db' },
        @{ Glyph = [char]0xE60B; Name = 'settings.json' },
        @{ Glyph = [char]0xE73E; Name = 'README.md' },
        @{ Glyph = [char]0xE86C; Name = 'deploy.ps1' },
        @{ Glyph = [char]0xF121; Name = 'main.py' }
    )) {
        if ($categoryFileListing -notmatch [regex]::Escape("$($expectation.Glyph) $($expectation.Name)")) {
            throw "PowerShell listing did not categorize the $($expectation.Name) file"
        }
    }
    if ($unicodeListing -notmatch [regex]::Escape("$rustGlyph $unicodeRustName")) {
        throw 'PowerShell listing damaged a Rust filename containing spaces or Unicode'
    }

    $specialListing = Get-Item -LiteralPath (Join-Path $fixtureRoot $specialRustName) |
        Format-Table | Out-String -Width 180
    if ($specialListing -notmatch [regex]::Escape("$rustGlyph $specialRustName")) {
        throw 'PowerShell listing damaged brackets, dollar signs, or spaces in a filename'
    }

    $devopsListing = Get-ChildItem -LiteralPath $fixtureRoot |
        Where-Object Name -in $devopsNames | Sort-Object Name |
        Format-Table | Out-String -Width 240
    foreach ($expectation in @(
        @{ Glyph = $dockerGlyph; Name = 'docker-compose.yml' },
        @{ Glyph = $kubernetesGlyph; Name = 'Chart.yaml' },
        @{ Glyph = $terraformGlyph; Name = 'main.tf' },
        @{ Glyph = $imageGlyph; Name = 'diagram.png' },
        @{ Glyph = $archiveGlyph; Name = 'bundle.zip' }
    )) {
        if ($devopsListing -notmatch [regex]::Escape("$($expectation.Glyph) $($expectation.Name)")) {
            throw "PowerShell listing did not use the differentiated icon for $($expectation.Name)"
        }
    }

    # PowerShell table formatting owns truncation once the row is narrower than
    # the declared columns. At very small widths it may preserve the first glyph
    # in the Name cell and replace the entire remaining filename with an ellipsis
    # (for example: "<rust-glyph> ..."). That is valid native truncation and is
    # different from placing the glyph in a standalone Icon column.
    #
    # Keep two contracts separate:
    #   1. At a normal width the Name cell must be "icon + complete filename".
    #   2. At width 62 the icon must remain in the same Name cell and be followed
    #      either by a visible filename prefix or by PowerShell's ellipsis. The
    #      complete long filename must not leak through the constrained layout.
    #
    # Normalize ANSI first so Windows PowerShell 5.1 / PowerShell 7+ rendering
    # differences and $PSStyle.OutputRendering cannot change the assertion.
    $longRustFile = Get-Item -LiteralPath (Join-Path $fixtureRoot $longRustName)
    $rustGlyphText = [string]$rustGlyph

    $wideLongListing = $longRustFile | Format-Table | Out-String -Width 240
    $wideLongComparable = Remove-AutomexiaAnsiFormatting $wideLongListing
    if ($wideLongComparable -notmatch [regex]::Escape("$rustGlyphText $longRustName")) {
        throw "PowerShell normal-width formatting does not keep the Rust icon immediately before the complete filename.`nRendered output:`n$wideLongComparable"
    }

    $narrowListing = $longRustFile | Format-Table | Out-String -Width 62
    $narrowComparable = Remove-AutomexiaAnsiFormatting $narrowListing
    $narrowRowsWithGlyph = @(
        $narrowComparable -split "\r?\n" |
            Where-Object { $_.Contains($rustGlyphText) }
    )
    if ($narrowRowsWithGlyph.Count -ne 1) {
        throw "Narrow PowerShell formatting did not keep exactly one Rust icon in the file row.`nRendered output:`n$narrowComparable"
    }

    $narrowRow = $narrowRowsWithGlyph[0]
    $glyphIndex = $narrowRow.IndexOf($rustGlyphText, [StringComparison]::Ordinal)
    $afterGlyph = $narrowRow.Substring($glyphIndex + $rustGlyphText.Length)
    $firstFilenameCharacter = $longRustName.Substring(0, 1)
    $hasVisiblePrefix = $afterGlyph -match ('^\s+' + [regex]::Escape($firstFilenameCharacter))
    $hasNativeEllipsis = $afterGlyph -match '^\s+(?:\.\.\.|…)(?:\s|$)'
    if (-not $hasVisiblePrefix -and -not $hasNativeEllipsis) {
        throw "Narrow PowerShell formatting detached the Rust icon from both the filename and the native truncation marker.`nRendered row: <$narrowRow>"
    }
    if ($narrowComparable -match [regex]::Escape($longRustName)) {
        throw 'Narrow PowerShell formatting did not constrain the filename presentation'
    }
} finally {
    if (Test-Path -LiteralPath $fixtureRoot) {
        Remove-Item -LiteralPath $fixtureRoot -Recurse -Force
    }
}
if ($integrationSource -notmatch 'AUTOMEXIA_PLAIN_LS') { throw 'PowerShell icon listing has no explicit opt-out' }

$bashIntegration = Get-Content (Join-Path $root 'shell-integration\bash\automexia.bash') -Raw
$zshIntegration = Get-Content (Join-Path $root 'shell-integration\zsh\automexia.zsh') -Raw
$fishIntegration = Get-Content (Join-Path $root 'shell-integration\fish\automexia.fish') -Raw
if ($bashIntegration -notmatch '133;A;aid=%s.*\\n' -or $bashIntegration -notmatch '__automexia_print_colored_path "\$PWD"' -or $bashIntegration -notmatch "PS1=.*xCE.*133;B") { throw 'Bash does not keep a colored terminal-owned complete-path row plus a Readline-owned lambda row' }
if ($zshIntegration -notmatch '133;A;aid=%s.*\\n' -or $zshIntegration -notmatch '__automexia_print_colored_path "\$PWD"' -or $zshIntegration -notmatch "PROMPT=.*xCE.*133;B") { throw 'Zsh does not keep a colored terminal-owned complete-path row plus a ZLE-owned lambda row' }
if ($bashIntegration -notmatch '133;D;%s') { throw 'Bash does not publish command exit status' }
if ($zshIntegration -notmatch '133;D;%s') { throw 'Zsh does not publish command exit status' }
if ($fishIntegration -notmatch '133;A;aid=%s' -or
    $fishIntegration -notmatch 'SetUserVar=automexia_prompt_active=MQ==' -or
    $fishIntegration -notmatch '133;A;aid=%s.*\\n' -or
    $fishIntegration -notmatch '133;P;k=c;aid=%s' -or
    $fishIntegration -notmatch 'SetUserVar=automexia_prompt_active=MA==' -or
    $fishIntegration -notmatch 'fish_preexec' -or
    $fishIntegration -notmatch '133;C' -or
    $fishIntegration -notmatch 'fish_postexec' -or
    $fishIntegration -notmatch 'fish_posterror') { throw 'Fish does not publish its prompt and complete command lifecycle' }
if ($bashIntegration -notmatch 'automexia_shell_name=YmFzaA==') { throw 'Bash does not publish its real shell name' }
if ($zshIntegration -notmatch 'automexia_shell_name=enNo') { throw 'Zsh does not publish its real shell name' }
if ($bashIntegration -notmatch 'automexia_shell_user' -or $bashIntegration -notmatch 'automexia_shell_path') { throw 'Bash does not publish clone-safe user and shell-path metadata' }
if ($zshIntegration -notmatch 'automexia_shell_user' -or $zshIntegration -notmatch 'automexia_shell_path') { throw 'Zsh does not publish clone-safe user and shell-path metadata' }
if ($bashIntegration -notmatch '"\$PWD"' -or $bashIntegration -match 'PROMPT_DIRTRIM') { throw 'Bash integration does not emit the complete current path' }
if ($zshIntegration -notmatch '"\$PWD"' -or $zshIntegration -match '%[0-9]*~') { throw 'Zsh integration does not emit the complete current path' }
if ($bashIntegration -match '__automexia_git_segment' -or $zshIntegration -match '__automexia_git_segment') { throw 'POSIX prompts still duplicate Git context on the editable path row' }
foreach ($source in @($bashIntegration, $zshIntegration)) {
    # Theme palette indexes, so every built-in theme colours the path.
    foreach ($pathColor in @(
        "root_color=`$'\e[34m'", "parent_cyan=`$'\e[36m'", "parent_violet=`$'\e[35m'",
        "parent_blue=`$'\e[94m'", "leaf_color=`$'\e[32m'", "separator_color=`$'\e[90m'"
    )) {
        if (-not $source.Contains($pathColor)) { throw "POSIX prompt path is missing semantic color $pathColor" }
    }
    if ($source -notmatch 'function ls \{ __automexia_eza') { throw 'POSIX integration does not enable icon-aware ls through eza' }
    if ($source -notmatch 'function ll \{ __automexia_eza -lah --git') { throw 'POSIX integration does not enable the detailed Git-aware listing' }
    if ($source -notmatch '--header --group --time-style=long-iso') { throw 'POSIX long listing does not provide separated labeled columns' }
    if ($source -notmatch 'AUTOMEXIA_PLAIN_LS') { throw 'POSIX icon listing has no explicit opt-out' }
    if ($source -notmatch 'EZA_COLORS') { throw 'POSIX icon listing does not define the mockup-aligned metadata palette' }
    if ($source -notmatch '__automexia_run_eza' -or
        $source -notmatch 'automexia-eza-filter\.pl' -or
        $source -notmatch '-t 1' -or
        $source -notmatch '--width="\$\{COLUMNS:-80\}"') {
        throw 'POSIX icon listing does not apply category folder badges only on interactive output'
    }
    if ($source -notmatch 'hd=1;94') { throw 'POSIX listing headers are not visually emphasized' }
    if ($source -notmatch 'ur=36' -or $source -notmatch 'uw=93' -or $source -notmatch 'ux=32') { throw 'POSIX permission roles are not color-separated' }
    if ($source -notmatch 'ex=39') { throw 'WSL executable metadata is not neutralized for DrvFs listings' }
    foreach ($categoryColor in @(
        '*secret=1;31', '*config=33', '*logs=93',
        '*src=36', '*docs=32', '*tests=35',
        '*target=91', '*assets=95', '*data=34',
        '*cache=90', '*infra=34', '*packaging=33'
    )) {
        if ($source -notmatch [regex]::Escape($categoryColor)) {
            throw "POSIX icon listing is missing category color $categoryColor"
        }
    }
}
$bashEzaPalette = [regex]::Match($bashIntegration, "export EZA_COLORS='([^']+)'").Groups[1].Value
$zshEzaPalette = [regex]::Match($zshIntegration, "typeset -gx EZA_COLORS='([^']+)'").Groups[1].Value
if (-not $bashEzaPalette -or $bashEzaPalette -cne $zshEzaPalette) {
    throw 'Bash and Zsh folder/file category palettes have drifted apart'
}

$ezaFilterPath = Join-Path $root 'shell-integration\posix\automexia-eza-filter.pl'
if (-not (Test-Path -LiteralPath $ezaFilterPath)) {
    throw 'POSIX eza category-folder compatibility filter is missing'
}
$ezaFilter = Get-Content -LiteralPath $ezaFilterPath -Raw
foreach ($folderBadge in @(
    '0xF0250', '0xF107F', '0xF0C82', '0xF19F6', '0xF10B7',
    '0xF197E', '0xF0D0B', '0xF024F', '0xF0253', '0xE5FB',
    '0xF19FC', '0xF12E3', '0xF0ABA', '0xF0870', '0xF06EB'
)) {
    if ($ezaFilter -notmatch [regex]::Escape($folderBadge)) {
        throw "POSIX eza filter is missing composite folder badge $folderBadge"
    }
}
if ($ezaFilter -notmatch 'generic_folder' -or $ezaFilter -notmatch 'Filenames and non-interactive output') {
    throw 'POSIX eza filter does not constrain rewriting to generic interactive folder presentation'
}

$installerSource = Get-Content (Join-Path $root 'shell-integration\install-windows.ps1') -Raw
$pathSafetyPath = Join-Path $root 'shell-integration\windows-path-safety.ps1'
if (-not (Test-Path -LiteralPath $pathSafetyPath -PathType Leaf)) {
    throw 'Windows profile reparse-point safety helper is missing'
}
$wslTransportPath = Join-Path $root 'shell-integration\windows-wsl.ps1'
if (-not (Test-Path -LiteralPath $wslTransportPath -PathType Leaf)) {
    throw 'Windows WSL stdin transport helper is missing'
}
$pathSafetySource = Get-Content -LiteralPath $pathSafetyPath -Raw
$wslTransportSource = Get-Content -LiteralPath $wslTransportPath -Raw
if ($installerSource -notmatch 'windows-path-safety\.ps1' -or
    $installerSource -match 'Get-FileHash' -or
    $pathSafetySource -notmatch 'Get-AutomexiaFileSha256' -or
    $pathSafetySource -notmatch 'Security\.Cryptography\.SHA256' -or
    $pathSafetySource -notmatch 'GetFileInformationByHandleEx' -or
    $pathSafetySource -notmatch 'AutomexiaCloudReparseTagMask' -or
    $pathSafetySource -notmatch 'AutomexiaNameSurrogateReparseTagMask') {
    throw 'Windows installer does not classify cloud and name-surrogate reparse tags precisely'
}
if ($wslTransportSource -notmatch 'AutomexiaWslPayloadBytesLimit' -or
    $wslTransportSource -notmatch 'RedirectStandardInput' -or
    $wslTransportSource -notmatch '--exec sh -s' -or
    $wslTransportSource -match 'base64 -d|sh -c|Invoke-AutomexiaWslBase64Script') {
    throw 'Windows WSL transport is not bounded, raw UTF-8 stdin, and fixed-command'
}
. $pathSafetyPath
. $wslTransportPath
& (Join-Path $PSScriptRoot 'test_windows_wsl_transport.ps1')
$unsafeDistributionRejected = $false
try {
    Invoke-AutomexiaWslScript $pathSafetyPath 'unsafe distribution' 'printf ok' | Out-Null
} catch {
    if ($_.Exception.Message -notmatch 'Unsafe WSL distribution name') { throw }
    $unsafeDistributionRejected = $true
}
if (-not $unsafeDistributionRejected) { throw 'WSL transport accepted an unsafe distribution token' }
$malformedPayloadRejected = $false
try {
    Invoke-AutomexiaWslScript $pathSafetyPath 'fixture' ([string][char]0) | Out-Null
} catch {
    if ($_.Exception.Message -notmatch 'null byte') { throw }
    $malformedPayloadRejected = $true
}
if (-not $malformedPayloadRejected) { throw 'WSL transport accepted a malformed payload' }
$wslExecutable = Get-Command wsl.exe -ErrorAction SilentlyContinue
if ($wslExecutable) {
    $rawDistributions = @(& $wslExecutable.Source --list --quiet 2>$null)
    if ($LASTEXITCODE -eq 0) {
        $installedDistributions = @(
            $rawDistributions |
                ForEach-Object { ([string]$_).Replace([string][char]0, '').Trim() } |
                Where-Object { $_ -and $_ -notmatch '^(?i:docker-desktop(?:-data)?)$' }
        )
        $smokeDistribution = $env:AUTOMEXIA_TEST_WSL_DISTRO
        if ($smokeDistribution) {
            if ($smokeDistribution -notin $installedDistributions) { throw 'Requested WSL transport distro is not installed' }
            $smokeScript = "printf 'AUTOMEXIA_WSL_TRANSPORT_OK\n'"
            $smokeResult = Invoke-AutomexiaWslScript `
                $wslExecutable.Source $smokeDistribution $smokeScript
            if ($smokeResult.ExitCode -ne 0 -or
                $smokeResult.Stdout -notmatch 'AUTOMEXIA_WSL_TRANSPORT_OK') {
                throw "Windows WSL stdin transport smoke failed for $smokeDistribution"
            }
        } else {
            Write-Output 'EXTERNAL: native WSL transport requires an explicitly selected AUTOMEXIA_TEST_WSL_DISTRO'
        }
    } elseif ($env:AUTOMEXIA_TEST_WSL_DISTRO) {
        throw 'Requested native WSL transport inventory failed'
    }
} elseif ($env:AUTOMEXIA_TEST_WSL_DISTRO) {
    throw 'Requested native WSL transport requires wsl.exe'
}
$cloudTags = @('9000001A', '9000601A', '9000F01A') |
    ForEach-Object { [Convert]::ToUInt32($_, 16) }
foreach ($tag in $cloudTags) {
    if (-not (Test-AutomexiaCloudReparseTag $tag) -or
        (Test-AutomexiaNameSurrogateReparseTag $tag)) {
        throw ('Cloud reparse tag 0x{0:X8} was classified unsafely' -f $tag)
    }
    Assert-AutomexiaSupportedProfileReparsePoint 'cloud-profile-fixture' $tag
}
foreach ($tagText in @('A0000003', 'A000000C')) {
    $tag = [Convert]::ToUInt32($tagText, 16)
    if (-not (Test-AutomexiaNameSurrogateReparseTag $tag) -or
        (Test-AutomexiaCloudReparseTag $tag)) {
        throw ('Linked reparse tag 0x{0:X8} was classified unsafely' -f $tag)
    }
    $rejected = $false
    try {
        Assert-AutomexiaSupportedProfileReparsePoint 'linked-profile-fixture' $tag
    } catch {
        if ($_.Exception.Message -notmatch 'Refusing linked PowerShell profile path') { throw }
        $rejected = $true
    }
    if (-not $rejected) { throw ('Linked reparse tag 0x{0:X8} was accepted' -f $tag) }
}
# Some native hosts have no current-user profile path. The isolated profile,
# cloud-tag, reparse-point and installer fixtures remain mandatory below/above;
# this ambient directory metadata probe needs an actual host-provided path.
$actualProfilePath = [string]$PROFILE.CurrentUserCurrentHost
if ([string]::IsNullOrWhiteSpace($actualProfilePath)) {
    Write-Host 'EXTERNAL: native PowerShell profile-directory metadata unavailable (no host profile path).'
} else {
    $actualProfileDirectory = Split-Path -Parent $actualProfilePath
    if (Test-Path -LiteralPath $actualProfileDirectory -PathType Container) {
        $actualProfileItem = Get-Item -LiteralPath $actualProfileDirectory -Force
        if ($actualProfileItem.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) {
            $actualProfileTag = Get-AutomexiaReparseTag $actualProfileDirectory
            if (Test-AutomexiaCloudReparseTag $actualProfileTag) {
                Assert-AutomexiaSafeProfilePathChain $actualProfileDirectory
            }
        }
    }
}
if ($installerSource -notmatch '\.TrimEnd\(\[char\[\]\]"`r`n"\)') { throw 'WSL installer does not normalize here-document terminators deterministically' }
if ($installerSource -notmatch 'automexia\.format\.ps1xml') { throw 'Windows installer does not deploy the PowerShell icon view' }
if ($installerSource -notmatch 'automexia-eza-filter\.pl' -or
    $installerSource -notmatch 'AUTOMEXIA_EZA_FILTER_EOF') {
    throw 'Windows installer does not deploy the POSIX composite-folder filter'
}
# These are exact source-code contracts, not regular-expression contracts.
# Keep the WSL distribution argument assertion literal so Windows PowerShell 5.1
# cannot interpolate `$Distribution` or leave a dangling regex escape. Splitting
# the checks also makes failures identify the precise missing contract.
if (-not $installerSource.Contains('DetectedWslDistributions')) {
    throw 'Windows installer does not track detected WSL distributions'
}
if (-not $installerSource.Contains('docker-desktop')) {
    throw 'Windows installer does not explicitly account for Docker Desktop WSL distributions'
}
$expectedWslDistributionArgument = 'Arguments = ''--distribution '' + $Distribution'
if (-not $wslTransportSource.Contains($expectedWslDistributionArgument)) {
    throw @(
        'Windows WSL helper is missing the safe distribution argument construction.',
        'Expected exact source fragment:',
        $expectedWslDistributionArgument
    ) -join [Environment]::NewLine
}
if ($installerSource -notmatch 'Invoke-AutomexiaWslScript' -or
    $installerSource -match 'payloadBase64|base64 -d|sh -c') {
    throw 'Windows installer does not stream its bounded raw WSL payload outside the command line'
}
if ($installerSource -notmatch 'automexia\.cmd' -or
    $installerSource -notmatch '__AUTOMEXIA_CMD_USER_BASE64__' -or
    $installerSource -notmatch '__AUTOMEXIA_CMD_PATH_BASE64__') {
    throw 'Windows installer does not deploy account-specific CMD integration metadata'
}
if ($installerSource -notmatch '\[switch\]\$Quiet' -or
    $installerSource -notmatch '\[switch\]\$Force' -or
    $installerSource -notmatch 'install-state\.json' -or
    $installerSource -notmatch 'Get-SourceFingerprint' -or
    $installerSource -notmatch 'Test-StampedInstall') {
    throw 'Windows launch-time installer is not source-aware, quiet, forceable, and idempotent'
}
if ($installerSource -notmatch '\[IO\.File\]::Replace\(' -or
    $installerSource -notmatch '\[IO\.File\]::Move\(') {
    throw 'Windows launch-time installer does not publish staged files atomically'
}
if ($installerSource.Contains('.automexia-$PID.tmp') -or
    $installerSource.Contains('.automexia-`$$.tmp') -or
    $installerSource -notmatch 'FileMode\]::CreateNew' -or
    $installerSource -notmatch 'mktemp -d') {
    throw 'Windows or WSL installer lacks exclusive random same-directory staging'
}

$installerFixture = Join-Path ([IO.Path]::GetTempPath()) ("automexia-installer-{0}" -f [Guid]::NewGuid().ToString('N'))
$previousLocalAppData = $env:LOCALAPPDATA
$previousConfigHome = $env:AUTOMEXIA_CONFIG_HOME
try {
    $env:LOCALAPPDATA = $installerFixture
    $env:AUTOMEXIA_CONFIG_HOME = Join-Path $installerFixture 'Automexia\Terminal'
    $installerPath = Join-Path $root 'shell-integration\install-windows.ps1'
    $uninstallerPath = Join-Path $root 'shell-integration\uninstall-windows.ps1'
    $profilePath = Join-Path $installerFixture 'OneDrive\Documents\WindowsPowerShell\Microsoft.PowerShell_profile.ps1'
    $null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $profilePath)
    [IO.File]::WriteAllText($profilePath, "# existing profile`r`n", [Text.UTF8Encoding]::new($false))
    $unicodeProfile = Join-Path $installerFixture 'OneDrive\Documents\WindowsPowerShell\Unicode_profile.ps1'
    [IO.File]::WriteAllText($unicodeProfile, "# existing unicode`r`n", [Text.Encoding]::Unicode)
    $unicodeAcl = (Get-Acl -LiteralPath $unicodeProfile).GetSecurityDescriptorSddlForm(
        [Security.AccessControl.AccessControlSections]::Access)
    # A profile with its own rule next to the inherited ones must keep exactly both.
    $ownRuleAcl = Get-Acl -LiteralPath $profilePath
    $ownRuleAcl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        [Security.Principal.SecurityIdentifier]::new('S-1-5-32-545'), 'Read', 'Allow'))
    Set-Acl -LiteralPath $profilePath -AclObject $ownRuleAcl
    $profileAcl = (Get-Acl -LiteralPath $profilePath).GetSecurityDescriptorSddlForm(
        [Security.AccessControl.AccessControlSections]::Access)
    # A profile that an earlier install left with a copy of every inherited rule.
    $copiedProfile = Join-Path $installerFixture 'OneDrive\Documents\WindowsPowerShell\Copied_profile.ps1'
    [IO.File]::WriteAllText($copiedProfile, "# existing copied`r`n", [Text.UTF8Encoding]::new($false))
    $copiedAcl = Get-Acl -LiteralPath $copiedProfile
    $inheritedOnly = $copiedAcl.GetSecurityDescriptorSddlForm(
        [Security.AccessControl.AccessControlSections]::Access)
    foreach ($rule in @($copiedAcl.GetAccessRules($false, $true, [Security.Principal.SecurityIdentifier]))) {
        $copiedAcl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
            $rule.IdentityReference, $rule.FileSystemRights, $rule.AccessControlType))
    }
    Set-Acl -LiteralPath $copiedProfile -AclObject $copiedAcl
    # A signed profile is only read: any edit would break its signature.
    $signedProfile = Join-Path $installerFixture 'OneDrive\Documents\WindowsPowerShell\Signed_profile.ps1'
    $signature = "# SIG # Begin signature block`r`n# fixture`r`n# SIG # End signature block`r`n"
    [IO.File]::WriteAllText($signedProfile, "# existing signed`r`n$signature", [Text.UTF8Encoding]::new($false))
    $signedBytes = [Convert]::ToBase64String([IO.File]::ReadAllBytes($signedProfile))
    $installerArguments = @{
        SkipWsl = $true
        Quiet = $true
        PowerShellProfilePathOverride = @($profilePath, $unicodeProfile, $copiedProfile, $signedProfile)
    }
    & $installerPath @installerArguments
    $installedRoot = Join-Path $installerFixture 'Automexia\shell-integration'
    $installedCmd = Join-Path $installedRoot 'automexia.cmd'
    $installState = Join-Path $installedRoot 'install-state.json'
    if (-not (Test-Path -LiteralPath $installedCmd) -or
        -not (Test-Path -LiteralPath $installState) -or
        -not (Test-Path -LiteralPath $profilePath)) {
        throw 'Windows automatic installer did not publish shell integration, its state stamp, and its profile hook'
    }
    $profileText = Get-Content -LiteralPath $profilePath -Raw
    if ($profileText -notmatch [regex]::Escape('# existing profile') -or
        ([regex]::Matches($profileText, [regex]::Escape('# >>> AUTOMEXIA SHELL INTEGRATION >>>'))).Count -ne 1 -or
        ([regex]::Matches($profileText, [regex]::Escape('# <<< AUTOMEXIA SHELL INTEGRATION <<<'))).Count -ne 1) {
        throw 'Windows automatic installer did not preserve the isolated profile and add exactly one managed hook'
    }
    if ([Convert]::ToBase64String([IO.File]::ReadAllBytes($signedProfile)) -cne $signedBytes) {
        throw 'Windows installer changed a signed PowerShell profile'
    }
    $currentWarnings = @(& $installerPath @installerArguments 3>&1)
    if (($currentWarnings -join "`n") -match 'signed') {
        throw 'Windows installer treated an installation with a signed profile as stale'
    }
    $signedWarnings = @(& $installerPath @installerArguments -Force 3>&1) -join "`n"
    if (-not $signedWarnings.Contains($signedProfile) -or
        -not $signedWarnings.Contains('# >>> AUTOMEXIA SHELL INTEGRATION >>>') -or
        -not $signedWarnings.Contains('automexia.ps1') -or
        [Convert]::ToBase64String([IO.File]::ReadAllBytes($signedProfile)) -cne $signedBytes) {
        throw 'Windows installer did not leave a signed profile alone and say how to add the hook'
    }
    # The owner adds the printed lines and signs the profile again.
    $block = [regex]::Match($profileText,
        '(?ms)^# >>> AUTOMEXIA SHELL INTEGRATION >>>\r?\n.*?^# <<< AUTOMEXIA SHELL INTEGRATION <<<\r?\n').Value
    [IO.File]::WriteAllText($signedProfile, "# existing signed`r`n$block$signature", [Text.UTF8Encoding]::new($false))
    $signedBytes = [Convert]::ToBase64String([IO.File]::ReadAllBytes($signedProfile))
    $hookedWarnings = @(& $installerPath @installerArguments -Force 3>&1)
    if (($hookedWarnings -join "`n") -match 'signed' -or
        [Convert]::ToBase64String([IO.File]::ReadAllBytes($signedProfile)) -cne $signedBytes) {
        throw 'Windows installer did not accept a signed profile that already has the hook'
    }
    $unicodeBytes = [IO.File]::ReadAllBytes($unicodeProfile)
    if ($unicodeBytes.Length -lt 2 -or $unicodeBytes[0] -ne 0xFF -or
        $unicodeBytes[1] -ne 0xFE -or
        [IO.File]::ReadAllText($unicodeProfile, [Text.Encoding]::Unicode) -notmatch '# existing unicode' -or
        -not (Test-AutomexiaEquivalentFileAccess $unicodeAcl (
            (Get-Acl -LiteralPath $unicodeProfile).GetSecurityDescriptorSddlForm(
                [Security.AccessControl.AccessControlSections]::Access)))) {
        throw 'Windows installer did not preserve UTF-16 profile encoding and ACL'
    }
    if (-not (Test-AutomexiaEquivalentFileAccess $profileAcl (
            (Get-Acl -LiteralPath $profilePath).GetSecurityDescriptorSddlForm(
                [Security.AccessControl.AccessControlSections]::Access)))) {
        throw 'Windows installer did not preserve a profile rule of its own'
    }
    if (-not (Test-AutomexiaEquivalentFileAccess $inheritedOnly (
            (Get-Acl -LiteralPath $copiedProfile).GetSecurityDescriptorSddlForm(
                [Security.AccessControl.AccessControlSections]::Access)))) {
        throw 'Windows installer did not repair copied profile rules'
    }
    $installedCmdBytes = [IO.File]::ReadAllBytes($installedCmd)
    if (($installedCmdBytes | Where-Object { $_ -gt 127 } | Select-Object -First 1) -or
        ($installedCmdBytes.Length -ge 3 -and
         $installedCmdBytes[0] -eq 0xEF -and
         $installedCmdBytes[1] -eq 0xBB -and
         $installedCmdBytes[2] -eq 0xBF)) {
        throw 'Windows installer did not deploy CMD integration as BOM-free ASCII'
    }
    $firstState = Get-Content -LiteralPath $installState -Raw
    $firstProfile = Get-Content -LiteralPath $profilePath -Raw
    & $installerPath @installerArguments
    if ((Get-Content -LiteralPath $installState -Raw) -cne $firstState) {
        throw 'Windows automatic installer rewrote a current installation'
    }
    if ((Get-Content -LiteralPath $profilePath -Raw) -cne $firstProfile) {
        throw 'Windows automatic installer rewrote a current PowerShell profile hook'
    }
    $staleProfile = [regex]::Replace(
        $firstProfile,
        '(?ms)(^# >>> AUTOMEXIA SHELL INTEGRATION >>>\r?\n).*?(\r?\n# <<< AUTOMEXIA SHELL INTEGRATION <<<)',
        '${1}stale-owned-source-line${2}'
    )
    [IO.File]::WriteAllText($profilePath, $staleProfile, [Text.UTF8Encoding]::new($false))
    & $installerPath @installerArguments
    $repairedProfile = Get-Content -LiteralPath $profilePath -Raw
    if ($repairedProfile -match 'stale-owned-source-line' -or
        $repairedProfile -notmatch [regex]::Escape('# existing profile') -or
        ([regex]::Matches($repairedProfile, [regex]::Escape('# >>> AUTOMEXIA SHELL INTEGRATION >>>'))).Count -ne 1 -or
        $repairedProfile -notmatch [regex]::Escape(". '$installedRoot\automexia.ps1'")) {
        throw 'Windows automatic installer did not repair the exact managed profile body in place'
    }
    Add-Content -LiteralPath $installedCmd -Value 'locally altered'
    $oldInstallTemporary = "$installedCmd.automexia-$PID.tmp"
    [IO.File]::WriteAllText($oldInstallTemporary, 'temporary-sentinel')
    & $installerPath @installerArguments
    if (-not (Test-Path -LiteralPath $oldInstallTemporary -PathType Leaf) -or
        [IO.File]::ReadAllText($oldInstallTemporary) -cne 'temporary-sentinel') {
        throw 'Windows installer reused a precreated PID temporary file'
    }
    Remove-Item -LiteralPath $oldInstallTemporary -Force
    if ((Get-Content -LiteralPath $installedCmd -Raw) -match 'locally altered') {
        throw 'Windows automatic installer did not repair an altered installed integration'
    }

    $configRoot = $env:AUTOMEXIA_CONFIG_HOME
    $aliasRoot = Join-Path $configRoot 'generated\aliases'
    $generation = 'a' * 64
    $generationRoot = Join-Path $aliasRoot "generations\$generation"
    $shellFiles = @{
        powershell = 'automexia-aliases.ps1'
        bash = 'automexia-aliases.bash'
        zsh = 'automexia-aliases.zsh'
        fish = 'automexia-aliases.fish'
        cmd = 'automexia-aliases.doskey'
    }
    foreach ($shell in $shellFiles.Keys) {
        $shellRoot = Join-Path $generationRoot $shell
        $null = New-Item -ItemType Directory -Force -Path $shellRoot
        [IO.File]::WriteAllText(
            (Join-Path $shellRoot $shellFiles[$shell]),
            "fixture`n",
            [Text.UTF8Encoding]::new($false)
        )
    }
    [IO.File]::WriteAllText(
        (Join-Path $generationRoot 'generation.manifest'),
        "fixture`n",
        [Text.UTF8Encoding]::new($false)
    )
    [IO.File]::WriteAllText(
        (Join-Path $aliasRoot 'current'),
        "$generation`n",
        [Text.UTF8Encoding]::new($false)
    )
    $actionsRoot = Join-Path $configRoot 'actions'
    $null = New-Item -ItemType Directory -Force -Path $actionsRoot
    $savedActions = Join-Path $actionsRoot 'actions.toml'
    [IO.File]::WriteAllText(
        $savedActions,
        "schema_version = 1`nrevision = 7`n",
        [Text.UTF8Encoding]::new($false)
    )

    $junctionTarget = Join-Path $installerFixture 'junction-target'
    $junctionProfileDirectory = Join-Path $installerFixture 'linked-profile-directory'
    $null = New-Item -ItemType Directory -Force -Path $junctionTarget
    $null = New-Item -ItemType Junction -Path $junctionProfileDirectory -Target $junctionTarget
    $junctionRejected = $false
    try {
        & $installerPath -SkipWsl -Quiet -Force -PowerShellProfilePathOverride @(
            (Join-Path $junctionProfileDirectory 'Microsoft.PowerShell_profile.ps1')
        )
    } catch {
        if ($_.Exception.Message -notmatch 'Refusing linked PowerShell profile path') { throw }
        $junctionRejected = $true
    } finally {
        Remove-Item -LiteralPath $junctionProfileDirectory -Force -ErrorAction SilentlyContinue
    }
    if (-not $junctionRejected) {
        throw 'Windows automatic installer accepted a junction-backed PowerShell profile directory'
    }

    $outsideConfig = Join-Path $installerFixture 'outside-config'
    $linkedConfig = Join-Path $installerFixture 'linked-config'
    $null = New-Item -ItemType Directory -Force -Path $outsideConfig
    [IO.File]::WriteAllText((Join-Path $outsideConfig 'sentinel'), 'outside-sentinel')
    $null = New-Item -ItemType Junction -Path $linkedConfig -Target $outsideConfig
    $env:AUTOMEXIA_CONFIG_HOME = $linkedConfig
    $uninstallJunctionRejected = $false
    try {
        & $uninstallerPath -SkipWsl -PowerShellProfilePathOverride @($profilePath)
    } catch {
        if ($_.Exception.Message -notmatch 'Refusing linked or non-directory managed path') { throw }
        $uninstallJunctionRejected = $true
    }
    if (-not $uninstallJunctionRejected -or
        -not (Test-Path -LiteralPath (Join-Path $outsideConfig 'sentinel') -PathType Leaf) -or
        (Get-Content -LiteralPath $profilePath -Raw) -notmatch 'AUTOMEXIA SHELL INTEGRATION') {
        throw 'Windows uninstaller mutated state before rejecting a linked config root'
    }
    [IO.Directory]::Delete($linkedConfig)
    $env:AUTOMEXIA_CONFIG_HOME = Join-Path $installerFixture 'Automexia\Terminal'

    $oldUninstallTemporary = "$profilePath.automexia-$PID.tmp"
    [IO.File]::WriteAllText($oldUninstallTemporary, 'temporary-sentinel')
    $uninstallWarnings = @(& $uninstallerPath -SkipWsl -PowerShellProfilePathOverride @($profilePath) 3>&1) -join "`n"
    if (-not $uninstallWarnings.Contains($signedProfile) -or
        [Convert]::ToBase64String([IO.File]::ReadAllBytes($signedProfile)) -cne $signedBytes) {
        throw 'Windows uninstaller changed a signed PowerShell profile or did not report it'
    }
    if (-not (Test-Path -LiteralPath $oldUninstallTemporary -PathType Leaf) -or
        [IO.File]::ReadAllText($oldUninstallTemporary) -cne 'temporary-sentinel') {
        throw 'Windows uninstaller reused a precreated PID temporary file'
    }
    $profileAfterUninstall = Get-Content -LiteralPath $profilePath -Raw
    if ($profileAfterUninstall -notmatch [regex]::Escape('# existing profile') -or
        $profileAfterUninstall -match 'AUTOMEXIA SHELL INTEGRATION') {
        throw 'Windows uninstaller did not remove only the managed block from the isolated profile'
    }
    $unicodeBytes = [IO.File]::ReadAllBytes($unicodeProfile)
    if ($unicodeBytes.Length -lt 2 -or $unicodeBytes[0] -ne 0xFF -or
        $unicodeBytes[1] -ne 0xFE -or
        [IO.File]::ReadAllText($unicodeProfile, [Text.Encoding]::Unicode) -notmatch '# existing unicode' -or
        [IO.File]::ReadAllText($unicodeProfile, [Text.Encoding]::Unicode) -match 'AUTOMEXIA SHELL INTEGRATION' -or
        -not (Test-AutomexiaEquivalentFileAccess $unicodeAcl (
            (Get-Acl -LiteralPath $unicodeProfile).GetSecurityDescriptorSddlForm(
                [Security.AccessControl.AccessControlSections]::Access)))) {
        throw 'Windows uninstaller did not preserve UTF-16 profile encoding and ACL'
    }
    if (-not (Test-AutomexiaEquivalentFileAccess $profileAcl (
            (Get-Acl -LiteralPath $profilePath).GetSecurityDescriptorSddlForm(
                [Security.AccessControl.AccessControlSections]::Access)))) {
        throw 'Windows uninstaller did not preserve a profile rule of its own'
    }
    if (Test-Path -LiteralPath $installedRoot) {
        throw 'Windows uninstaller did not remove the isolated managed installation root'
    }
    if (Test-Path -LiteralPath $aliasRoot) {
        throw 'Windows uninstaller did not remove the exact generated alias state'
    }
    if (-not (Test-Path -LiteralPath $savedActions -PathType Leaf) -or
        (Get-Content -LiteralPath $savedActions -Raw) -notmatch 'revision = 7') {
        throw 'Windows uninstaller removed or changed canonical saved actions'
    }
} finally {
    $env:LOCALAPPDATA = $previousLocalAppData
    if ($null -eq $previousConfigHome) {
        Remove-Item Env:AUTOMEXIA_CONFIG_HOME -ErrorAction SilentlyContinue
    } else {
        $env:AUTOMEXIA_CONFIG_HOME = $previousConfigHome
    }
    if (Test-Path -LiteralPath $installerFixture) {
        Remove-Item -LiteralPath $installerFixture -Recurse -Force
    }
}

$completionFixture = Join-Path ([IO.Path]::GetTempPath()) ("automexia-cp1-{0}" -f [Guid]::NewGuid().ToString('N'))
$previousConfigHome = $env:AUTOMEXIA_CONFIG_HOME
$completionAdapter = Join-Path $root 'shell-integration\completion\powershell\automexia-completion.ps1'
try {
    $env:AUTOMEXIA_CONFIG_HOME = $completionFixture
    $completionDirectory = Join-Path $completionFixture 'generated\completion\powershell'
    $null = New-Item -ItemType Directory -Force -Path $completionDirectory
    $artifact = Join-Path $completionDirectory 'kubectl.ps1'
    $digest = "$artifact.sha256"
    $override = "$artifact.allow-override"
    [IO.File]::WriteAllText($artifact, '$global:AutomexiaCp1FixtureLoaded = $true', [Text.UTF8Encoding]::new($false))
    $artifactDigest = Get-AutomexiaFileSha256 $artifact
    # Simulate an interrupted refresh where the candidate is the second digest.
    [IO.File]::WriteAllText($digest, (('0' * 64) + "`n$artifactDigest`n"), [Text.UTF8Encoding]::new($false))

    Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
    Remove-Variable AutomexiaCp1FixtureLoaded -Scope Global -ErrorAction SilentlyContinue
    . $completionAdapter
    if ($global:AutomexiaCp1FixtureLoaded) { throw 'PowerShell completion loaded without explicit native-override consent' }

    [IO.File]::WriteAllText($override, "explicit-native-override-v1`n", [Text.UTF8Encoding]::new($false))
    Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
    . $completionAdapter
    if (-not $global:AutomexiaCp1FixtureLoaded -or
        (Get-AutomexiaCompletionHealth).Loaded -notcontains 'kubectl') {
        throw 'PowerShell completion did not load a bounded digest-verified explicitly approved artifact'
    }

    # Tab after `amx connect` asks amx for the answers, and only there.
    $previousAmx = Get-Item -LiteralPath Function:\amx -ErrorAction SilentlyContinue
    function global:amx {
        $global:AutomexiaAmxWords = $args -join '|'
        'web-01'
        'Front $(door)'
    }
    try {
        $line = 'amx connect we'
        $answers = @((TabExpansion2 -inputScript $line -cursorColumn $line.Length).CompletionMatches |
                ForEach-Object CompletionText)
        if ($global:AutomexiaAmxWords -cne 'connect|list|--complete|=we' -or
            $answers[0] -cne 'web-01' -or $answers[1] -cne "'Front `$(door)'") {
            throw "PowerShell Tab after amx connect failed: $global:AutomexiaAmxWords; $answers"
        }
        $global:AutomexiaAmxWords = $null
        $line = 'amx cd we'
        $null = TabExpansion2 -inputScript $line -cursorColumn $line.Length
        if ($global:AutomexiaAmxWords) { throw 'PowerShell asked amx about a word outside connect' }
    } finally {
        Remove-Item -LiteralPath Function:\amx -ErrorAction SilentlyContinue
        if ($previousAmx) { Set-Item -LiteralPath Function:\global:amx -Value $previousAmx.ScriptBlock }
        Remove-Variable AutomexiaAmxWords -Scope Global -ErrorAction SilentlyContinue
    }

    $adapterSamples = for ($iteration = 1; $iteration -le 25; $iteration++) {
        Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
        Remove-Variable AutomexiaCp1FixtureLoaded -Scope Global -ErrorAction SilentlyContinue
        $stopwatch = [Diagnostics.Stopwatch]::StartNew()
        . $completionAdapter
        $stopwatch.Stop()
        if ($iteration -gt 5) { $stopwatch.Elapsed.TotalMilliseconds }
    }
    $sortedAdapterSamples = @($adapterSamples | Sort-Object)
    $powerShellAdapterP95 = $sortedAdapterSamples[18]
    if ($powerShellAdapterP95 -gt 50) {
        throw "PowerShell completion adapter p95 exceeded 50 ms: $powerShellAdapterP95 ms"
    }
    Write-Output ("PASS: PowerShell completion adapter p95={0:N2}ms" -f $powerShellAdapterP95)

    [IO.File]::AppendAllText($artifact, "`n# tampered", [Text.UTF8Encoding]::new($false))
    Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
    Remove-Variable AutomexiaCp1FixtureLoaded -Scope Global -ErrorAction SilentlyContinue
    . $completionAdapter
    if ($global:AutomexiaCp1FixtureLoaded -or
        (Get-AutomexiaCompletionHealth).Skipped -notcontains 'kubectl:tampered') {
        throw 'PowerShell completion did not fail closed on digest tamper'
    }

    $null = New-Item -ItemType File -Force -Path (Join-Path $completionFixture 'generated\completion\.disabled')
    Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
    . $completionAdapter
    if ((Get-AutomexiaCompletionHealth).State -ne 'Disabled') {
        throw 'PowerShell managed-completion disable marker did not preserve native fallback'
    }

    Remove-Item -LiteralPath (Join-Path $completionFixture 'generated\completion\.disabled') -Force
    $outsideCompletion = Join-Path $completionFixture 'outside-powershell'
    $null = New-Item -ItemType Directory -Force -Path $outsideCompletion
    $outsideArtifact = Join-Path $outsideCompletion 'kubectl.ps1'
    [IO.File]::WriteAllText($outsideArtifact, '$global:AutomexiaCp1FixtureLoaded = $true', [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText("$outsideArtifact.sha256", ((Get-AutomexiaFileSha256 $outsideArtifact) + "`n"), [Text.UTF8Encoding]::new($false))
    [IO.File]::WriteAllText("$outsideArtifact.allow-override", "explicit-native-override-v1`n", [Text.UTF8Encoding]::new($false))
    Remove-Item -LiteralPath $completionDirectory -Recurse -Force
    $null = New-Item -ItemType Junction -Path $completionDirectory -Target $outsideCompletion
    Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
    Remove-Variable AutomexiaCp1FixtureLoaded -Scope Global -ErrorAction SilentlyContinue
    . $completionAdapter
    if ($global:AutomexiaCp1FixtureLoaded -or
        (Get-AutomexiaCompletionHealth).State -ne 'UnsafePath/NativeFallback') {
        throw 'PowerShell completion did not reject a substituted parent-directory junction'
    }

    $env:AUTOMEXIA_CONFIG_HOME = 'relative-config-root'
    Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
    . $completionAdapter
    if ((Get-AutomexiaCompletionHealth).State -ne 'UnsafePath/NativeFallback') {
        throw 'PowerShell completion did not reject a relative persistence root'
    }

    $env:AUTOMEXIA_CONFIG_HOME = '\\server\share\automexia'
    Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
    . $completionAdapter
    if ((Get-AutomexiaCompletionHealth).State -ne 'UnsafePath/NativeFallback') {
        throw 'PowerShell completion did not reject a remote persistence root'
    }

    $env:AUTOMEXIA_CONFIG_HOME = 'C:\' + ('x' * 4097)
    Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
    . $completionAdapter
    if ((Get-AutomexiaCompletionHealth).State -ne 'UnsafePath/NativeFallback') {
        throw 'PowerShell completion did not reject an overlong persistence root'
    }
} finally {
    if ($null -eq $previousConfigHome) {
        Remove-Item Env:AUTOMEXIA_CONFIG_HOME -ErrorAction SilentlyContinue
    } else {
        $env:AUTOMEXIA_CONFIG_HOME = $previousConfigHome
    }
    Remove-Variable AutomexiaCompletionAdapterLoaded -Scope Global -ErrorAction SilentlyContinue
    Remove-Variable AutomexiaCp1FixtureLoaded -Scope Global -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $completionFixture) {
        Remove-Item -LiteralPath $completionFixture -Recurse -Force
    }
}

$uninstall = Get-Content (Join-Path $root 'shell-integration\uninstall-windows.ps1') -Raw
if ($uninstall -notmatch 'AUTOMEXIA SHELL INTEGRATION') { throw 'uninstall marker cleanup is missing' }
if ($uninstall.Contains('.automexia-$PID.tmp') -or
    $uninstall.Contains('.automexia-$$.tmp') -or
    $uninstall -notmatch 'FileMode\]::CreateNew' -or
    $uninstall -notmatch 'mktemp -d') {
    throw 'Windows or WSL uninstaller lacks exclusive random same-directory staging'
}
if ($uninstall -notmatch '\[IO\.File\]::Replace\(') {
    throw 'Windows uninstaller does not replace an existing profile atomically'
}

function Assert-StageCleanupDoesNotDeleteReplacement([string]$ScriptText) {
    $tokens = $null
    $parseErrors = $null
    $scriptAst = [Management.Automation.Language.Parser]::ParseInput(
        $ScriptText, [ref]$tokens, [ref]$parseErrors)
    if ($parseErrors.Count -ne 0) { throw 'Windows installer script did not parse' }
    $cleanupAst = $scriptAst.Find({
        param($node)
        $node -is [Management.Automation.Language.FunctionDefinitionAst] -and
        $node.Name -eq 'Remove-AutomexiaStage'
    }, $true)
    if ($null -eq $cleanupAst) { throw 'Windows staging cleanup function is missing' }
    . ([scriptblock]::Create($cleanupAst.Extent.Text))

    $stageFixture = Join-Path ([IO.Path]::GetTempPath()) (
        'automexia-stage-replacement-{0}' -f [Guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $stageFixture
    try {
        $stagePath = Join-Path $stageFixture 'stage.tmp'
        # Simulate publication closing/removing our stage, then another regular
        # file taking its name before the finally cleanup runs.
        [IO.File]::WriteAllText($stagePath, 'replacement belongs to another owner')
        Remove-AutomexiaStage @{ Path = $stagePath; Stream = $null }
        if ([IO.File]::ReadAllText($stagePath) -cne 'replacement belongs to another owner') {
            throw 'Windows installer cleanup deleted a replacement regular file'
        }
    } finally {
        Remove-Item -LiteralPath $stageFixture -Recurse -Force
    }
}

Assert-StageCleanupDoesNotDeleteReplacement $installerSource
Assert-StageCleanupDoesNotDeleteReplacement $uninstall
Write-Output 'PASS: Windows shell-integration checks and transport fixtures completed; native WSL coverage is reported separately'
