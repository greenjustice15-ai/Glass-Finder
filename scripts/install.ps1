<#
.SYNOPSIS
    Installs (or updates, or removes) Glass Finder with one command.

.DESCRIPTION
    From GitHub, in PowerShell:

        irm https://raw.githubusercontent.com/greenjustice15-ai/Everything_2.0/main/scripts/install.ps1 | iex

    From a clone:

        powershell -ExecutionPolicy Bypass -File scripts\install.ps1

    What it does:
      1. Installs what is missing to build Glass Finder: Git (only when it has
         to download the source), Rust (rustup), Node.js (for the UI) and the
         Microsoft C++ build tools. It uses winget, which shows each package's
         terms; the C++ build tools ask for administrator rights once.
      2. Gets the source: the clone it runs from (left as it is), or a copy in
         %LOCALAPPDATA%\GlassFinder\src (downloaded, or updated on later runs).
      3. Builds the UI (ui\dist) and a release build with the Rust version
         pinned in rust-toolchain.toml: the desktop app GlassFinder.exe (UI
         embedded) and the command-line client gf.exe.
      4. Copies the programs to %LOCALAPPDATA%\Programs\GlassFinder, adds a
         Glass Finder shortcut to your Start menu and adds that folder to your
         user PATH. A running Glass Finder is closed first.

    Run it again to update. Nothing else on the system is changed.

    Settings for the `irm ... | iex` form, which cannot take parameters, can be
    given as environment variables: GF_INSTALL_DIR, GF_SOURCE_DIR, GF_BRANCH,
    GF_NO_PATH=1, GF_UNINSTALL=1.

.PARAMETER Uninstall
    Removes the installed programs, the Start menu shortcut, the PATH entry
    and the downloaded source.
    Git, Rust, Node.js and the C++ build tools stay installed.

.PARAMETER InstallDir
    Where the programs go. Default: %LOCALAPPDATA%\Programs\GlassFinder.

.PARAMETER SourceDir
    Where the source is downloaded and built. Default: the clone this script
    runs from, else %LOCALAPPDATA%\GlassFinder\src.

.PARAMETER Branch
    Branch to download. Default: main.

.PARAMETER NoPath
    Do not change the user PATH (portable use).

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    [switch]$Uninstall,
    [string]$InstallDir,
    [string]$SourceDir,
    [string]$Branch,
    [switch]$NoPath
)

# Everything runs inside this script block, so `irm | iex` leaves no helper
# functions or preference changes behind in the caller's session, and an error
# never closes the window (no `exit`).
& {
    $ErrorActionPreference = 'Stop'

    $RepoUrl = 'https://github.com/greenjustice15-ai/Everything_2.0.git'
    # Cargo packages to build and the programs they produce. The service joins
    # here in a later milestone.
    $Packages = @('gf-cli', 'glass-finder')
    $Features = @('glass-finder/custom-protocol')
    $Binaries = @('GlassFinder.exe', 'gf.exe')
    $Shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Glass Finder.lnk'

    if (-not $InstallDir) { $InstallDir = $env:GF_INSTALL_DIR }
    if (-not $InstallDir) { $InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\GlassFinder' }
    if (-not $SourceDir) { $SourceDir = $env:GF_SOURCE_DIR }
    if (-not $Branch) { $Branch = $env:GF_BRANCH }
    if (-not $Branch) { $Branch = 'main' }
    if ($env:GF_NO_PATH -eq '1') { $NoPath = $true }
    if ($env:GF_UNINSTALL -eq '1') { $Uninstall = $true }
    $ManagedSource = Join-Path $env:LOCALAPPDATA 'GlassFinder\src'

    function Write-Step([string]$Message) {
        Write-Host "==> $Message" -ForegroundColor Cyan
    }

    function Test-Command([string]$Name) {
        [bool](Get-Command $Name -ErrorAction SilentlyContinue)
    }

    # Runs a program and fails when it does.
    function Invoke-Native([string]$FilePath, [string[]]$ArgumentList) {
        & $FilePath @ArgumentList
        if ($LASTEXITCODE -ne 0) {
            throw "'$FilePath $($ArgumentList -join ' ')' failed with exit code $LASTEXITCODE."
        }
    }

    function Get-NormalPath([string]$Path) {
        [Environment]::ExpandEnvironmentVariables($Path).TrimEnd('\')
    }

    # Adds the machine and user PATH (for example after winget installed
    # something) and Cargo's folder to this session's PATH.
    function Sync-SessionPath {
        $dirs = @()
        foreach ($scope in 'Machine', 'User') {
            $value = [Environment]::GetEnvironmentVariable('Path', $scope)
            if ($value) { $dirs += $value -split ';' }
        }
        $dirs += Join-Path $env:USERPROFILE '.cargo\bin'
        $current = @($env:Path -split ';' | Where-Object { $_ } | ForEach-Object { Get-NormalPath $_ })
        foreach ($dir in $dirs) {
            if (-not $dir) { continue }
            $normal = Get-NormalPath $dir
            if (($current -notcontains $normal) -and (Test-Path $normal)) {
                $env:Path = "$env:Path;$normal"
                $current += $normal
            }
        }
    }

    function Install-WithWinget([string]$Id, [string]$What, [string[]]$Extra) {
        if (-not (Test-Command 'winget')) {
            throw "$What is missing, and winget (App Installer) is not available to install it. Install $What, then run this again."
        }
        Write-Step "Installing $What with winget"
        $arguments = @('install', '--id', $Id, '--exact', '--source', 'winget') + $Extra
        & winget @arguments
        # winget's exit code does not say reliably whether the package is now
        # there; the caller checks again.
        Sync-SessionPath
    }

    function Install-Git {
        if (Test-Command 'git') { return }
        Install-WithWinget 'Git.Git' 'Git' @()
        if (-not (Test-Command 'git')) {
            throw 'Git was installed but is not on PATH yet. Open a new terminal and run this again.'
        }
    }

    function Get-VcTools {
        $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        if (-not (Test-Path $vswhere)) { return $null }
        $path = & $vswhere -latest -products '*' -requires 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64' -property installationPath
        if ($path) { return $path }
        return $null
    }

    # The user PATH as stored: unexpanded (so %USERPROFILE%-style entries stay)
    # and with empty entries kept, so removing our entry restores it exactly.
    function Get-UserPathEntry {
        $key = Get-Item 'HKCU:\Environment'
        $raw = $key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        if (-not $raw) { return @() }
        @($raw -split ';')
    }

    function Set-UserPathEntry([string[]]$Entries) {
        $value = $Entries -join ';'
        New-ItemProperty -Path 'HKCU:\Environment' -Name 'Path' -Value $value -PropertyType ExpandString -Force | Out-Null
        # Setting a user variable through .NET broadcasts WM_SETTINGCHANGE, so
        # terminals opened from now on see the new PATH without signing out.
        [Environment]::SetEnvironmentVariable('GLASSFINDER_PATH_REFRESH', '1', 'User')
        [Environment]::SetEnvironmentVariable('GLASSFINDER_PATH_REFRESH', $null, 'User')
    }

    function Test-SamePath([string]$A, [string]$B) {
        (Get-NormalPath $A) -eq (Get-NormalPath $B)
    }

    # Closes a Glass Finder started from the install folder (it keeps running
    # in the tray), so its file can be replaced or removed.
    function Stop-InstalledApp {
        $exe = Join-Path $InstallDir 'GlassFinder.exe'
        $running = @(Get-Process -Name 'GlassFinder' -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -and (Test-SamePath $_.Path $exe) })
        if ($running.Count -gt 0) {
            Write-Step 'Closing the running Glass Finder'
            $running | Stop-Process -Force
            $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
        }
    }

    # ----- uninstall ---------------------------------------------------------

    if ($Uninstall) {
        Write-Step "Removing Glass Finder from $InstallDir"
        Stop-InstalledApp
        if (Test-Path $Shortcut) { Remove-Item -Force $Shortcut }
        foreach ($b in $Binaries) {
            $file = Join-Path $InstallDir $b
            if (Test-Path $file) { Remove-Item -Force $file }
        }
        # Only our own files are deleted; the folder goes when it is empty.
        if ((Test-Path $InstallDir) -and -not (Get-ChildItem -Force $InstallDir)) {
            Remove-Item -Force $InstallDir
        }
        $entries = Get-UserPathEntry
        $kept = @($entries | Where-Object { -not (Test-SamePath $_ $InstallDir) })
        if ($kept.Count -ne $entries.Count) {
            Write-Step 'Removing it from your user PATH'
            Set-UserPathEntry $kept
        }
        $dataDir = Join-Path $env:LOCALAPPDATA 'GlassFinder'
        $webView = Join-Path $dataDir 'WebView2'
        if (Test-Path $webView) {
            Write-Step "Removing the window's WebView data in $webView"
            Remove-Item -Recurse -Force $webView
        }
        $index = Join-Path $dataDir 'Default'
        if (Test-Path $index) {
            Write-Step "Removing the saved index in $index"
            Remove-Item -Recurse -Force $index
        }
        if (Test-Path $ManagedSource) {
            Write-Step "Removing the downloaded source in $ManagedSource"
            Remove-Item -Recurse -Force $ManagedSource
        }
        if ((Test-Path $dataDir) -and -not (Get-ChildItem -Force $dataDir)) { Remove-Item -Force $dataDir }
        Write-Host ''
        Write-Host 'Glass Finder is uninstalled. Git, Rust, Node.js and the C++ build tools stay installed;'
        Write-Host 'remove them in Settings > Apps if you no longer need them.'
        return
    }

    # ----- source ------------------------------------------------------------

    $fromClone = $false
    if (-not $SourceDir -and $PSScriptRoot) {
        $candidate = Split-Path -Parent $PSScriptRoot
        if (Test-Path (Join-Path $candidate 'cli\Cargo.toml')) {
            $SourceDir = $candidate
            $fromClone = $true
        }
    }
    if (-not $SourceDir) { $SourceDir = $ManagedSource }

    if ($fromClone) {
        Write-Step "Using the source in $SourceDir (left as it is)"
    } elseif (Test-Path (Join-Path $SourceDir '.git')) {
        Install-Git
        Write-Step "Updating the source in $SourceDir"
        Invoke-Native 'git' @('-C', $SourceDir, 'pull', '--ff-only')
    } else {
        Install-Git
        Write-Step "Downloading the source to $SourceDir"
        New-Item -ItemType Directory -Force (Split-Path -Parent $SourceDir) | Out-Null
        Invoke-Native 'git' @('clone', '--branch', $Branch, $RepoUrl, $SourceDir)
    }

    # ----- build tools -------------------------------------------------------

    Sync-SessionPath
    if (-not (Test-Command 'rustup')) {
        Install-WithWinget 'Rustlang.Rustup' 'Rust (rustup)' @()
        if (-not (Test-Command 'rustup')) {
            throw 'Rust was installed but rustup is not on PATH yet. Open a new terminal and run this again.'
        }
    }
    if (-not (Test-Command 'npm')) {
        Install-WithWinget 'OpenJS.NodeJS.LTS' 'Node.js' @()
        if (-not (Test-Command 'npm')) {
            throw 'Node.js was installed but npm is not on PATH yet. Open a new terminal and run this again.'
        }
    }
    if (-not (Get-VcTools)) {
        Install-WithWinget 'Microsoft.VisualStudio.2022.BuildTools' 'the Microsoft C++ build tools' @(
            '--override', '--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
        )
        if (-not (Get-VcTools)) {
            throw 'The Microsoft C++ build tools are still missing. Install "Desktop development with C++" from https://visualstudio.microsoft.com/visual-cpp-build-tools/ and run this again.'
        }
    }

    # ----- build -------------------------------------------------------------

    Push-Location $SourceDir
    try {
        Write-Step 'Installing the pinned Rust toolchain'
        & rustup toolchain install
        if ($LASTEXITCODE -ne 0) {
            # rustup before 1.28 cannot read the toolchain file this way;
            # `rustup show` installs it there.
            Invoke-Native 'rustup' @('show')
        }
        Write-Step 'Building the UI'
        Push-Location (Join-Path $SourceDir 'ui')
        try {
            Invoke-Native 'npm' @('ci', '--no-audit', '--no-fund')
            Invoke-Native 'npm' @('run', 'build')
        } finally {
            Pop-Location
        }
        Write-Step 'Building Glass Finder (release; the first build takes a few minutes)'
        $cargoArgs = @('build', '--release', '--locked')
        foreach ($p in $Packages) { $cargoArgs += @('-p', $p) }
        foreach ($f in $Features) { $cargoArgs += @('--features', $f) }
        Invoke-Native 'cargo' $cargoArgs
        $metadata = & cargo metadata --format-version 1 --no-deps | ConvertFrom-Json
        $release = Join-Path $metadata.target_directory 'release'
    } finally {
        Pop-Location
    }

    # ----- install -----------------------------------------------------------

    Write-Step "Installing to $InstallDir"
    New-Item -ItemType Directory -Force $InstallDir | Out-Null
    Stop-InstalledApp
    foreach ($b in $Binaries) {
        Copy-Item -Force (Join-Path $release $b) $InstallDir
    }

    Write-Step 'Adding Glass Finder to your Start menu'
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($Shortcut)
    $link.TargetPath = Join-Path $InstallDir 'GlassFinder.exe'
    $link.WorkingDirectory = $InstallDir
    $link.Description = 'Find files and folders by name instantly'
    $link.Save()

    if (-not $NoPath) {
        $entries = Get-UserPathEntry
        if (-not ($entries | Where-Object { Test-SamePath $_ $InstallDir })) {
            Write-Step 'Adding it to your user PATH'
            Set-UserPathEntry ($entries + $InstallDir)
        }
        Sync-SessionPath
    }

    Write-Host ''
    Write-Host 'Glass Finder is installed.' -ForegroundColor Green
    Write-Host "  Programs: $InstallDir"
    Write-Host '  Update:   run the same install command again.'
    Write-Host '  Remove:   set GF_UNINSTALL=1 and run it again, or pass -Uninstall to the script.'
    Write-Host ''
    Write-Host 'Start it from the Start menu ("Glass Finder"). It indexes your local drives at'
    Write-Host 'each start and stays in the notification area; Ctrl+Alt+Space shows the window.'
    Write-Host 'The command-line client `gf` does not search yet (docs/PLAN.md, M3.8).'
}
