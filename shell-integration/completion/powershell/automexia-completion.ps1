# Automexia CP1 PowerShell completion adapter. PowerShell exposes no supported
# read-only registry for native argument completers, so cached scripts load only
# after the user records an explicit native-override decision during refresh.
if (-not $global:AutomexiaCompletionAdapterLoaded) {
    $global:AutomexiaCompletionAdapterLoaded = $true
    $script:AutomexiaCompletionLoaded = [Collections.Generic.List[string]]::new()
    $script:AutomexiaCompletionSkipped = [Collections.Generic.List[string]]::new()
    function script:Get-AutomexiaCompletionFileSha256([string]$Path) {
        # Avoid optional module auto-loading on the shell startup path.
        $stream = [IO.File]::OpenRead($Path)
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            return ([BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-', '').ToLowerInvariant()
        } finally {
            $sha.Dispose()
            $stream.Dispose()
        }
    }

    $configRoot = if ($env:AUTOMEXIA_CONFIG_HOME) {
        $env:AUTOMEXIA_CONFIG_HOME
    } elseif ($env:LOCALAPPDATA) {
        Join-Path $env:LOCALAPPDATA 'Automexia\Terminal'
    } else {
        $null
    }
    $script:AutomexiaCompletionRoot = if ($configRoot) {
        Join-Path $configRoot 'generated\completion'
    } else {
        $null
    }

    function Test-AutomexiaCompletionDirectorySafe {
        if (-not $configRoot -or -not $script:AutomexiaCompletionRoot) { return $false }
        # Cached completion is local-only; a UNC root would perform network I/O at startup.
        if ($configRoot -notmatch '^[A-Za-z]:[\\/]') { return $false }
        if ([Text.Encoding]::UTF8.GetByteCount($configRoot) -gt 4096) {
            return $false
        }
        foreach ($candidate in @(
            $configRoot,
            (Join-Path $configRoot 'generated'),
            $script:AutomexiaCompletionRoot,
            (Join-Path $script:AutomexiaCompletionRoot 'powershell')
        )) {
            # Most sessions have no generated completion at all. Reading the
            # attributes of a missing path throws, and the first exception a
            # PowerShell session raises costs several milliseconds, so ask
            # whether the directory exists first: one probe and no exception.
            # A missing entry is fine; an entry that is not a directory is not.
            if (-not [IO.Directory]::Exists($candidate)) {
                if ([IO.File]::Exists($candidate)) { return $false }
                continue
            }
            try {
                # File.GetAttributes is one direct local filesystem probe. The
                # provider-based Test-Path/Get-Item pair doubled shell-startup
                # I/O and made the completion adapter miss its 50 ms budget.
                $attributes = [IO.File]::GetAttributes($candidate)
            } catch {
                return $false
            }
            if (($attributes -band [IO.FileAttributes]::Directory) -eq 0 -or
                ($attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
                return $false
            }
        }
        return $true
    }
    $script:AutomexiaCompletionPathSafe = Test-AutomexiaCompletionDirectorySafe
    if (-not $script:AutomexiaCompletionPathSafe) {
        $script:AutomexiaCompletionSkipped.Add('state:unsafe-path')
    }

    # Nothing can load unless the generated powershell directory exists, so a
    # session without one skips the per-file probes below.
    if ($script:AutomexiaCompletionPathSafe -and
        $env:AUTOMEXIA_COMPLETION_DISABLED -ne '1' -and
        -not [IO.File]::Exists((Join-Path $script:AutomexiaCompletionRoot '.disabled')) -and
        [IO.Directory]::Exists((Join-Path $script:AutomexiaCompletionRoot 'powershell'))) {
        foreach ($target in @('kubectl', 'oc', 'helm')) {
            $file = Join-Path $script:AutomexiaCompletionRoot "powershell\$target.ps1"
            $digestPath = "$file.sha256"
            $overridePath = "$file.allow-override"
            $fileItem = [IO.FileInfo]::new($file)
            $fileItem.Refresh()
            if (-not $fileItem.Exists) {
                continue
            }
            $digestItem = [IO.FileInfo]::new($digestPath)
            $digestItem.Refresh()
            if (-not $digestItem.Exists) {
                continue
            }
            $overrideItem = [IO.FileInfo]::new($overridePath)
            $overrideItem.Refresh()
            if (-not $overrideItem.Exists) {
                continue
            }
            if (($fileItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or
                ($digestItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or
                ($overrideItem.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
                $script:AutomexiaCompletionSkipped.Add("${target}:link")
                continue
            }
            if ($fileItem.Length -gt 1114112 -or $digestItem.Length -gt 192 -or
                $overrideItem.Length -gt 64 -or
                ([IO.File]::ReadAllText($overridePath)).Trim() -ne 'explicit-native-override-v1') {
                $script:AutomexiaCompletionSkipped.Add("${target}:bounds")
                continue
            }
            $digestText = [IO.File]::ReadAllText($digestPath)
            $expectedDigests = @($digestText.TrimEnd("`n").Split("`n"))
            $invalidDigest = $false
            foreach ($expectedDigest in $expectedDigests) {
                if ($expectedDigest -notmatch '^[0-9a-f]{64}$') {
                    $invalidDigest = $true
                    break
                }
            }
            if (-not $digestText.EndsWith("`n") -or
                $expectedDigests.Count -lt 1 -or $expectedDigests.Count -gt 2 -or
                $invalidDigest) {
                $script:AutomexiaCompletionSkipped.Add("${target}:digest")
                continue
            }
            $actual = Get-AutomexiaCompletionFileSha256 $file
            if ($expectedDigests -notcontains $actual) {
                $script:AutomexiaCompletionSkipped.Add("${target}:tampered")
                continue
            }
            . $file
            $script:AutomexiaCompletionLoaded.Add($target)
        }
    }

    # Tab after `amx connect`: names, lists, tags and options, as `amx` itself
    # knows them. No file is loaded for it, so it needs no override decision.
    if ($env:AUTOMEXIA_COMPLETION_DISABLED -ne '1' -and
        (-not $configRoot -or ($script:AutomexiaCompletionPathSafe -and
            -not [IO.File]::Exists((Join-Path $script:AutomexiaCompletionRoot '.disabled'))))) {
        Register-ArgumentCompleter -Native -CommandName amx -ScriptBlock {
            param($wordToComplete, $commandAst, $cursorPosition)
            $typed = ''
            $words = [Collections.Generic.List[string]]::new()
            foreach ($element in $commandAst.CommandElements) {
                $extent = $element.Extent
                if ($extent.StartOffset -ge $cursorPosition) { break }
                if ($extent.EndOffset -ge $cursorPosition) {
                    $typed = $extent.Text.Substring(0, $cursorPosition - $extent.StartOffset)
                } else {
                    $words.Add($extent.Text.Trim([char[]]@('"', "'")))
                }
            }
            if ($words.Count -lt 2 -or $words[1] -cne 'connect') { return }
            # PowerShell replaces only what follows the last comma, except in a
            # quoted word.
            $kept = ''
            if ($typed -match '^["'']') {
                $typed = $typed.Trim([char[]]@('"', "'"))
            } else {
                $typed = $typed -replace '\s', ''
                $kept = $typed.Substring(0, $typed.LastIndexOf(',') + 1)
            }
            $words.Add($typed)
            $asked = @($words | Select-Object -Skip 2 | ForEach-Object { "=$_" })
            amx connect list --complete @asked 2>$null | ForEach-Object {
                if (-not $_.StartsWith($kept, [StringComparison]::Ordinal)) { return }
                $answer = $_.Substring($kept.Length)
                $text = $answer
                if ($answer -notmatch '^[\w.-][\w.:@%+/-]*$') {
                    $text = "'" + [Management.Automation.Language.CodeGeneration]::EscapeSingleQuotedStringContent($answer) + "'"
                }
                [Management.Automation.CompletionResult]::new($text, $answer, 'ParameterValue', $answer)
            }
        }
    }

    function global:Get-AutomexiaCompletionHealth {
        [CmdletBinding()]
        param()
        [pscustomobject]@{
            Shell = 'PowerShell'
            Version = $PSVersionTable.PSVersion.ToString()
            State = if (-not $script:AutomexiaCompletionPathSafe) {
                'UnsafePath/NativeFallback'
            } elseif ($env:AUTOMEXIA_COMPLETION_DISABLED -eq '1' -or
                ($script:AutomexiaCompletionRoot -and [IO.File]::Exists((Join-Path $script:AutomexiaCompletionRoot '.disabled')))) {
                'Disabled'
            } else { 'Enabled' }
            Loaded = @($script:AutomexiaCompletionLoaded)
            Skipped = @($script:AutomexiaCompletionSkipped)
            NativeOverrideRequired = $true
        }
    }
}
