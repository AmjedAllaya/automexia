<#
.SYNOPSIS
Shows where the time goes while PowerShell loads the Automexia integration.

.DESCRIPTION
`measure_shell_startup.py` reports what loading costs in total. This script
answers the next question: which statements. It parses the integration script,
puts a stopwatch reading after each top-level statement of its `if` blocks, runs
that copy in the current session with the script's own folder standing in for
`$PSScriptRoot`, and prints the slowest statements. Nothing is written to disk
and the repository is only read. Run it in a fresh session, for example
`pwsh -NoProfile -File tools/ci/profile_powershell_load.ps1`; a session that has
already run the integration reports nothing useful.

The first command lookup of a session is paid once by whatever command comes
first, so it is timed on its own before the script runs, as an interactive
session pays it before the first prompt. A statement that merely moved that
cost is not an integration cost.
#>
[CmdletBinding()]
param(
    [string]$ScriptPath,
    [ValidateRange(1, 100)][int]$Top = 12,
    [string]$Summary = $env:GITHUB_STEP_SUMMARY
)
$ErrorActionPreference = 'Stop'
# The default is worked out here and not in the parameter block: Windows
# PowerShell 5.1 leaves $PSScriptRoot empty in a parameter default when the
# script runs with -File, which turned the default into a relative path.
if (-not $ScriptPath) {
    $here = if ($PSScriptRoot) { $PSScriptRoot } else { Split-Path -Parent $MyInvocation.MyCommand.Path }
    $ScriptPath = [IO.Path]::Combine($here, '..', '..', 'shell-integration', 'powershell', 'automexia.ps1')
}
# The very first command of a session pays for command lookup. Take that cost
# here, alone and timed, so no later statement is charged for it.
$clock = [Diagnostics.Stopwatch]::StartNew()
$null = Test-Path -LiteralPath .
$firstLookup = $clock.Elapsed.TotalMilliseconds
# The console host imports PSReadLine before the first prompt whether or not the
# integration exists, so it is not an integration cost either.
$clock.Restart()
$null = Import-Module PSReadLine -ErrorAction SilentlyContinue
$editorImport = $clock.Elapsed.TotalMilliseconds
$env:TERM_PROGRAM = 'Automexia'
$env:AUTOMEXIA_SHELL_INTEGRATION = '1'

function Format-Literal([string]$Text) { "'" + $Text.Replace("'", "''") + "'" }

$resolved = (Resolve-Path -LiteralPath $ScriptPath).Path
$directory = Split-Path -Parent $resolved
$text = [IO.File]::ReadAllText($resolved)
$tokens = $null
$errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseInput($text, [ref]$tokens, [ref]$errors)
if ($errors.Count -gt 0) { throw "The integration script has $($errors.Count) parse errors." }

# Offsets of the end of every statement inside the bodies of the top-level `if`
# blocks, inside the `if` and `try` blocks nested in them, and inside function
# bodies, down to four levels. Loops are left alone: they run a data-dependent
# number of times. A statement inside a function body is only timed while the
# load calls the function, and then it is charged to the statement that ran it.
# Marks are sorted by position, so a block's own mark is the small remainder
# after its last inner statement.
$marks = [Collections.Generic.List[object]]::new()
function Add-Marks($Statements, [int]$Depth) {
    foreach ($statement in $Statements) {
        if ($Depth -lt 4) {
            if ($statement -is [System.Management.Automation.Language.IfStatementAst]) {
                foreach ($clause in $statement.Clauses) { Add-Marks $clause.Item2.Statements ($Depth + 1) }
                if ($null -ne $statement.ElseClause) { Add-Marks $statement.ElseClause.Statements ($Depth + 1) }
            } elseif ($statement -is [System.Management.Automation.Language.TryStatementAst]) {
                Add-Marks $statement.Body.Statements ($Depth + 1)
            } elseif ($statement -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
                      $null -ne $statement.Body.EndBlock) {
                Add-Marks $statement.Body.EndBlock.Statements ($Depth + 1)
            }
        }
        $marks.Add([pscustomobject]@{ End = $statement.Extent.EndOffset; Statement = $statement })
    }
}
Add-Marks $ast.EndBlock.Statements 0
$marks = @($marks | Sort-Object End)

$builder = [Text.StringBuilder]::new()
$cursor = 0
$index = 0
foreach ($mark in $marks) {
    if ($mark.End -lt $cursor) { continue }
    [void]$builder.Append($text.Substring($cursor, $mark.End - $cursor))
    [void]$builder.Append("`n`$global:AutomexiaProfileMarks.Add([pscustomobject]@{ Index = $index; Elapsed = `$global:AutomexiaProfileClock.Elapsed.TotalMilliseconds })`n")
    $cursor = $mark.End
    $index++
}
[void]$builder.Append($text.Substring($cursor))
# A scriptblock has no file, so name the folder where the script looks for its
# companions.
$instrumented = $builder.ToString().Replace('$PSScriptRoot', (Format-Literal -Text $directory))

$clock.Restart()
$block = [scriptblock]::Create($instrumented)
$compile = $clock.Elapsed.TotalMilliseconds

$global:AutomexiaProfileMarks = [Collections.Generic.List[object]]::new()
$global:AutomexiaProfileClock = [Diagnostics.Stopwatch]::StartNew()
# Dot-source so definitions land where the real load puts them. The terminal
# sequences the script writes are discarded: only timings matter here.
# The integration reports its own recoverable problems as non-terminating errors
# and goes on, so this run must not turn them into a stop.
$console = [Console]::Out
[Console]::SetOut([IO.TextWriter]::Null)
$ErrorActionPreference = 'Continue'
try { . $block 2>$null } finally { [Console]::SetOut($console) }
$ErrorActionPreference = 'Stop'
$total = $global:AutomexiaProfileClock.Elapsed.TotalMilliseconds

# Each mark is a reading of the stopwatch taken after a statement, in the order
# the statements ran, so the time since the previous reading belongs to that
# statement. A statement that runs more than once is summed.
$byIndex = @{}
$previous = 0.0
for ($i = 0; $i -lt $global:AutomexiaProfileMarks.Count; $i++) {
    $mark = $global:AutomexiaProfileMarks[$i]
    $elapsed = $mark.Elapsed - $previous
    $previous = $mark.Elapsed
    if ($byIndex.ContainsKey($mark.Index)) {
        $row = $byIndex[$mark.Index]
        $row.Milliseconds += $elapsed
        $row.Runs += 1
        continue
    }
    $statement = $marks[$mark.Index].Statement
    $label = ($statement.Extent.Text -split "`r?`n")[0].Trim()
    if ($label.Length -gt 72) { $label = $label.Substring(0, 72) + '...' }
    $byIndex[$mark.Index] = [pscustomobject]@{
        Milliseconds = $elapsed
        Runs         = 1
        Line         = $statement.Extent.StartLineNumber
        Statement    = $label
    }
}
$rows = @($byIndex.Values)

$slowest = @($rows | Sort-Object Milliseconds -Descending | Select-Object -First $Top)
$lines = [Collections.Generic.List[string]]::new()
$lines.Add("### PowerShell integration load, by statement ($($PSVersionTable.PSEdition) $($PSVersionTable.PSVersion))")
$lines.Add('')
$lines.Add(('Not integration costs: first command lookup {0:N1} ms, PSReadLine import {1:N1} ms. Parse and compile: {2:N1} ms. Running the script: {3:N1} ms.' -f $firstLookup, $editorImport, $compile, $total))
$lines.Add('')
$lines.Add('| ms | Runs | Line | Statement |')
$lines.Add('| ---: | ---: | ---: | --- |')
foreach ($row in $slowest) {
    $lines.Add(('| {0:N1} | {1} | {2} | `{3}` |' -f $row.Milliseconds, $row.Runs, $row.Line, $row.Statement.Replace('|', '\|').Replace('`', "'")))
}
$lines.Add('')
$report = $lines -join "`n"
Write-Output $report
if ($Summary) { Add-Content -LiteralPath $Summary -Value $report -Encoding utf8 }
