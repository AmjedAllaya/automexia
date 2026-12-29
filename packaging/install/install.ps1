<#
.SYNOPSIS
Installs Automexia Terminal on Windows from its published releases.

.DESCRIPTION
From PowerShell:

    irm https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.ps1 | iex

To pass options to the one-line form, run it as a script block:

    & ([scriptblock]::Create((irm https://raw.githubusercontent.com/AmjedAllaya/automexia/main/packaging/install/install.ps1))) -Portable

Every download is checked against the release's SHA256SUMS, and against its
minisign signature when minisign is installed. See docs/INSTALLATION.md.

.PARAMETER Version
Install this release (X.Y.Z or X.Y.Z-alpha) instead of the newest one.

.PARAMETER Portable
Install for your account only, without administrator rights.

.PARAMETER Uninstall
Remove Automexia Terminal. Settings are kept.

.PARAMETER DryRun
Show what would be installed and change nothing.

.PARAMETER Quiet
Run Windows Installer without its progress window.

.PARAMETER NoPath
With -Portable, do not add Automexia to your PATH.

.PARAMETER RequireSignature
Stop unless minisign verifies the release signature.
#>
[CmdletBinding()]
param(
    [string]$Version = $env:AUTOMEXIA_VERSION,
    [switch]$Portable,
    [switch]$Uninstall,
    [switch]$DryRun,
    [switch]$Quiet,
    [switch]$NoPath,
    [switch]$RequireSignature
)

# The whole installer is one block, so a partial download runs nothing. It never
# calls "exit", which would close the window when it is piped to iex.
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    # The one-line form cannot pass switches, so these can come from the environment.
    $Portable = [bool]($Portable -or $env:AUTOMEXIA_PORTABLE -eq '1')
    $RequireSignature = [bool]($RequireSignature -or $env:AUTOMEXIA_REQUIRE_SIGNATURE -eq '1')

    $repository = 'AmjedAllaya/automexia'
    # The public half of the release signing key, the same key the publisher checks.
    $releaseKey = 'RWTO3NFbh6cxrzSTATcR6SBkp/bHhwCdR48B+G7IS83pkW8XPqVDrNkN'
    $displayName = 'Automexia Terminal'
    $publisher = 'Automexia Contributors'
    $marker = '.automexia-installed'
    $versionPattern = '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-alpha)?$'
    # Overridable so that a mirror, a proxy or a test can serve the same files.
    $apiBase = if ($env:AUTOMEXIA_API_BASE) { $env:AUTOMEXIA_API_BASE } else { 'https://api.github.com' }
    $downloadBase = if ($env:AUTOMEXIA_DOWNLOAD_BASE) { $env:AUTOMEXIA_DOWNLOAD_BASE } else { "https://github.com/$repository/releases/download" }

    function Get-NativeArchitecture {
        # The process architecture is wrong under emulation; the registry is not.
        $key = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
        $processor = $null
        $entry = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
        if ($entry) { $processor = $entry.PROCESSOR_ARCHITECTURE }
        if (-not $processor) { $processor = $env:PROCESSOR_ARCHITECTURE }
        if ($processor -eq 'AMD64') { return 'x64' }
        if ($processor -eq 'ARM64') { return 'arm64' }
        throw "Automexia has no published package for the $processor processor."
    }

    # Every release is a prerelease today, so GitHub's "latest" endpoint does not
    # name one. Take the newest version that is published and not withdrawn.
    function Resolve-ReleaseVersion {
        if ($Version) {
            $requested = $Version -replace '^v', ''
            if ($requested -notmatch $versionPattern) {
                throw "A version looks like 1.2.3 or 1.2.3-alpha, not '$requested'."
            }
            return $requested
        }
        try {
            $releases = Invoke-RestMethod -UseBasicParsing -Uri "$apiBase/repos/$repository/releases?per_page=30"
        } catch {
            throw 'Could not list the releases (GitHub rate limit or no network). Pass -Version X.Y.Z-alpha.'
        }
        $newest = $null
        $newestKey = ''
        foreach ($release in $releases) {
            if ($release.draft) { continue }
            if ("$($release.body)".Contains('Withdrawn, do not install')) { continue }
            if (-not ("$($release.tag_name)" -match '^v(\d+)\.(\d+)\.(\d+)(-alpha)?$')) { continue }
            $stable = if ($Matches[4]) { 0 } else { 1 }
            $key = '{0:D6}{1:D6}{2:D6}{3}' -f [int]$Matches[1], [int]$Matches[2], [int]$Matches[3], $stable
            if ([string]::CompareOrdinal($key, $newestKey) -gt 0) {
                $newestKey = $key
                $newest = $release.tag_name.Substring(1)
            }
        }
        if (-not $newest) { throw 'No published release was found. Pass -Version X.Y.Z-alpha.' }
        return $newest
    }

    function Get-AssetName([string]$Release, [string]$Architecture) {
        if ($Portable) { return "automexia-$Release-windows-$Architecture-portable.zip" }
        return "automexia-$Release-windows-$Architecture-installer.msi"
    }

    function Save-Url([string]$Url, [string]$Path) {
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Path
    }

    function Test-ReleaseSignature([string]$Release, [string]$Directory) {
        $minisign = Get-Command minisign -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $minisign) {
            if ($RequireSignature) { throw 'minisign is not installed, so the signature cannot be checked.' }
            Write-Host 'note: minisign is not installed, so only the checksum is checked (install minisign to check the signature too).'
            return
        }
        $signature = Join-Path $Directory 'SHA256SUMS.minisig'
        try { Save-Url "$downloadBase/v$Release/SHA256SUMS.minisig" $signature }
        catch { throw "Release v$Release has no checksum signature." }
        & $minisign.Path -V -P $releaseKey -m (Join-Path $Directory 'SHA256SUMS') -x $signature | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'The release signature does not verify. Nothing was installed.' }
        Write-Host 'Signature verified.'
    }

    function Get-VerifiedPackage([string]$Release, [string]$Asset, [string]$Directory) {
        Write-Host "Downloading $Asset"
        $sums = Join-Path $Directory 'SHA256SUMS'
        try { Save-Url "$downloadBase/v$Release/SHA256SUMS" $sums }
        catch { throw "Release v$Release has no SHA256SUMS. Check the version." }
        Test-ReleaseSignature $Release $Directory
        $pattern = '^([0-9a-fA-F]{64})\s+\*?' + [regex]::Escape($Asset) + '$'
        $expected = @(Get-Content -LiteralPath $sums | ForEach-Object { if ($_ -match $pattern) { $Matches[1] } })
        if ($expected.Count -ne 1) { throw "Release v$Release does not list $Asset." }
        $package = Join-Path $Directory $Asset
        try { Save-Url "$downloadBase/v$Release/$Asset" $package }
        catch { throw "Could not download $Asset." }
        if ((Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash -ne $expected[0]) {
            throw "$Asset does not match the release checksum. Nothing was installed."
        }
        Write-Host 'Checksum verified.'
        return $package
    }

    function Test-Administrator {
        $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
        $principal = New-Object Security.Principal.WindowsPrincipal($identity)
        return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    }

    # Runs Windows Installer, asking for administrator approval when needed.
    function Invoke-WindowsInstaller([string]$Action, [string]$Target) {
        $log = Join-Path ([IO.Path]::GetTempPath()) 'automexia-install.log'
        $display = if ($Quiet) { '/qn' } else { '/passive' }
        $options = @{
            FilePath     = 'msiexec.exe'
            ArgumentList = @($Action, "`"$Target`"", $display, '/norestart', '/l*v', "`"$log`"")
            Wait         = $true
            PassThru     = $true
        }
        if (-not (Test-Administrator)) { $options.Verb = 'RunAs' }
        try { $process = Start-Process @options }
        catch { throw "Windows Installer did not start: $($_.Exception.Message) To install without administrator rights, use -Portable." }
        $code = $process.ExitCode
        if ($code -eq 0) { return }
        if ($code -eq 3010 -or $code -eq 1641) { Write-Host 'Restart Windows to finish.'; return }
        if ($code -eq 1602) { throw 'Windows Installer was cancelled.' }
        if ($code -eq 1638) { throw 'Another build of this version is installed. Run this again with -Uninstall first.' }
        throw "Windows Installer failed with exit code $code. Log: $log"
    }

    function Get-PortableDirectory {
        return Join-Path (Join-Path $env:LOCALAPPDATA 'Programs') 'Automexia'
    }

    function Get-ShortcutPath {
        return Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Automexia Terminal.lnk'
    }

    function Test-Inside([string]$Path, [string]$Directory) {
        return [bool]$Path -and $Path.StartsWith("$Directory\", [StringComparison]::OrdinalIgnoreCase)
    }

    function Assert-NotRunning([string]$Directory) {
        $running = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { Test-Inside $_.Path $Directory })
        if ($running.Count -gt 0) { throw "Automexia is running from $Directory. Close it, then run this again." }
    }

    function Remove-Tree([string]$Path) {
        if (Test-Path -LiteralPath $Path) { Remove-Item -LiteralPath $Path -Recurse -Force }
    }

    # Adds or removes one folder in the account's PATH and keeps everything else.
    function Set-UserPath([string]$Directory, [bool]$Present) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        try {
            $current = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $entries = @($current -split ';')
            $listed = @($entries | Where-Object { $_.TrimEnd('\') -eq $Directory }).Count -gt 0
            if ($listed -eq $Present) { return }
            if ($Present) {
                $updated = ($current.TrimEnd(';') + ';' + $Directory).TrimStart(';')
            } else {
                $updated = @($entries | Where-Object { $_.TrimEnd('\') -ne $Directory }) -join ';'
            }
            $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
            if ($key.GetValueNames() -contains 'Path') { $kind = $key.GetValueKind('Path') }
            $key.SetValue('Path', $updated, $kind)
        } finally {
            $key.Close()
        }
        # Changing any variable this way tells running programs to reload them.
        [Environment]::SetEnvironmentVariable('AUTOMEXIA_PATH_CHANGED', '1', 'User')
        [Environment]::SetEnvironmentVariable('AUTOMEXIA_PATH_CHANGED', $null, 'User')
    }

    function Install-Portable([string]$Release, [string]$Package) {
        $directory = Get-PortableDirectory
        if ((Test-Path -LiteralPath $directory) -and -not (Test-Path -LiteralPath (Join-Path $directory $marker))) {
            throw "$directory exists but was not created by this installer. Move it, then run this again."
        }
        Assert-NotRunning $directory
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $directory) | Out-Null
        $stage = "$directory.new"
        $old = "$directory.old"
        Remove-Tree $stage
        Remove-Tree $old
        Expand-Archive -LiteralPath $Package -DestinationPath $stage -Force
        foreach ($program in 'automexia.exe', 'amx.exe') {
            if (-not (Test-Path -LiteralPath (Join-Path $stage $program))) { throw "The package is missing $program." }
        }
        Set-Content -LiteralPath (Join-Path $stage $marker) -Value $Release -Encoding ASCII
        if (Test-Path -LiteralPath $directory) {
            # A rename either moves the whole folder or nothing.
            try { [IO.Directory]::Move($directory, $old) }
            catch { throw "Could not replace $directory. Close Automexia, then run this again." }
        }
        [IO.Directory]::Move($stage, $directory)
        Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue

        $shortcutPath = Get-ShortcutPath
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $shortcutPath) | Out-Null
        $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcutPath)
        if ((Test-Path -LiteralPath $shortcutPath) -and -not (Test-Inside $shortcut.TargetPath $directory)) {
            Write-Host "note: the shortcut $shortcutPath points elsewhere and was left alone."
        } else {
            $shortcut.TargetPath = Join-Path $directory 'automexia.exe'
            $shortcut.WorkingDirectory = $env:USERPROFILE
            $shortcut.Save()
        }

        if (-not $NoPath) {
            Set-UserPath $directory $true
            if (@($env:Path -split ';') -notcontains $directory) { $env:Path = "$env:Path;$directory" }
        }
        Write-Host "Installed in $directory"
    }

    function Get-InstalledProduct {
        $roots = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
        'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
        Get-ItemProperty -Path $roots -ErrorAction SilentlyContinue | Where-Object {
            $_.DisplayName -eq $displayName -and $_.Publisher -eq $publisher -and $_.PSChildName -match '^\{[0-9A-Fa-f-]{36}\}$'
        }
    }

    function Uninstall-Automexia {
        $found = $false
        $directory = Get-PortableDirectory
        if (Test-Path -LiteralPath (Join-Path $directory $marker)) {
            Assert-NotRunning $directory
            $shortcutPath = Get-ShortcutPath
            if (Test-Path -LiteralPath $shortcutPath) {
                $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcutPath)
                if (Test-Inside $shortcut.TargetPath $directory) { Remove-Item -LiteralPath $shortcutPath -Force }
            }
            Set-UserPath $directory $false
            Remove-Item -LiteralPath $directory -Recurse -Force
            Write-Host "Removed $directory"
            $found = $true
        }
        if (-not $Portable) {
            foreach ($product in @(Get-InstalledProduct)) {
                Invoke-WindowsInstaller '/x' $product.PSChildName
                Write-Host "Removed $displayName $($product.DisplayVersion)"
                $found = $true
            }
        }
        if (-not $found) { Write-Host 'Automexia Terminal was not found.' }
        Write-Host 'Your settings were kept.'
    }

    if ($env:OS -ne 'Windows_NT') { throw 'This installer is for Windows. On Linux or macOS, use install.sh.' }
    # Windows PowerShell 5.1 does not offer TLS 1.2 by default on every system.
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    if ($Uninstall) {
        if ($DryRun) { throw '-DryRun cannot be combined with -Uninstall.' }
        Uninstall-Automexia
        return
    }

    $architecture = Get-NativeArchitecture
    $release = Resolve-ReleaseVersion
    $asset = Get-AssetName $release $architecture
    $method = if ($Portable) { 'portable' } else { 'msi' }
    if ($DryRun) {
        Write-Host "version: $release"
        Write-Host "method: $method"
        Write-Host "asset: $asset"
        return
    }

    Write-Host "Installing $displayName $release ($method, $architecture)."
    $work = Join-Path ([IO.Path]::GetTempPath()) ('automexia-install-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        $package = Get-VerifiedPackage $release $asset $work
        if ($Portable) {
            Install-Portable $release $package
        } else {
            Write-Host 'Starting Windows Installer (administrator approval is needed).'
            Invoke-WindowsInstaller '/i' $package
            Write-Host 'This alpha is not code signed yet, so Windows may name an unknown publisher.'
        }
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Host "$displayName $release is installed. Start it from the Start menu, or open a new terminal and run: automexia"
}
