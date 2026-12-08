<#
.SYNOPSIS
    Builds the Glass Finder setup: target\installer\GlassFinderSetup-<version>.exe

.DESCRIPTION
    1. Finds Inno Setup 6 (ISCC.exe); installs it with winget for the current
       user when it is missing (winget shows its terms). Node.js (for the UI)
       is installed the same way when npm is missing.
    2. Builds the UI (ui\dist) and the programs in release mode: the desktop
       app GlassFinder.exe with the UI embedded, and gf.exe.
    3. Draws the wizard images from assets\icon\glassfinder-256.png.
    4. Compiles installer\glassfinder.iss.

        powershell -ExecutionPolicy Bypass -File installer\build-installer.ps1
#>
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if ((Test-Path $cargoBin) -and -not (($env:Path -split ';') -contains $cargoBin)) {
    $env:Path = "$cargoBin;$env:Path"
}

function Invoke-Native([string]$FilePath, [string[]]$ArgumentList) {
    & $FilePath @ArgumentList
    if ($LASTEXITCODE -ne 0) {
        throw "'$FilePath $($ArgumentList -join ' ')' failed with exit code $LASTEXITCODE."
    }
}

function Find-Iscc {
    $candidates = @(
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    )
    foreach ($key in 'HKCU:', 'HKLM:') {
        $item = Get-ItemProperty "$key\Software\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 6_is1" -ErrorAction SilentlyContinue
        if ($item -and $item.InstallLocation) { $candidates += Join-Path $item.InstallLocation 'ISCC.exe' }
    }
    $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}

# ----- 1. Inno Setup ------------------------------------------------------------

$iscc = Find-Iscc
if (-not $iscc) {
    Write-Host '==> Installing Inno Setup 6 with winget (needed to build the setup)' -ForegroundColor Cyan
    & winget install --id JRSoftware.InnoSetup --exact --source winget --scope user
    $iscc = Find-Iscc
    if (-not $iscc) { throw 'Inno Setup 6 was not found. Install it from https://jrsoftware.org/isdl.php and run this again.' }
}

# ----- 2. Programs --------------------------------------------------------------

if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
    Write-Host '==> Installing Node.js LTS with winget (needed to build the UI)' -ForegroundColor Cyan
    & winget install --id OpenJS.NodeJS.LTS --exact --source winget
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not (Get-Command npm -ErrorAction SilentlyContinue)) { throw 'npm was not found. Install Node.js from https://nodejs.org and run this again.' }
}

Push-Location (Join-Path $root 'ui')
try {
    Write-Host '==> Building the UI' -ForegroundColor Cyan
    Invoke-Native 'npm' @('ci', '--no-audit', '--no-fund')
    Invoke-Native 'npm' @('run', 'build')
} finally {
    Pop-Location
}

Push-Location $root
try {
    Write-Host '==> Building the programs (release)' -ForegroundColor Cyan
    Invoke-Native 'cargo' @('build', '--release', '--locked', '-p', 'gf-cli', '-p', 'glass-finder', '--features', 'glass-finder/custom-protocol')
    $metadata = & cargo metadata --format-version 1 --no-deps | ConvertFrom-Json
} finally {
    Pop-Location
}
$version = ($metadata.packages | Where-Object { $_.name -eq 'gf-cli' }).version
$target = $metadata.target_directory
$binDir = Join-Path $target 'release'
$outDir = Join-Path $target 'installer'
$wizardDir = Join-Path $outDir 'wizard'
New-Item -ItemType Directory -Force $wizardDir | Out-Null

# ----- 3. Wizard images ---------------------------------------------------------

$iconPng = [System.Drawing.Image]::FromFile((Join-Path $root 'assets\icon\glassfinder-256.png'))

function New-Graphics($bitmap) {
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
    $g
}

try {
    # Small image (top right of the inner pages): the icon alone.
    foreach ($size in 55, 110) {
        $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = New-Graphics $bmp
        $g.Clear([System.Drawing.Color]::Transparent)
        $g.DrawImage($iconPng, 0, 0, $size, $size)
        $g.Dispose()
        $bmp.Save((Join-Path $wizardDir "small-$size.png"), [System.Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
    }
    # Large image (welcome and finish pages): the tile's gradient with the
    # icon and the name.
    foreach ($scale in 1, 2) {
        $w = 164 * $scale; $h = 314 * $scale
        $bmp = New-Object System.Drawing.Bitmap $w, $h
        $g = New-Graphics $bmp
        $rect = New-Object System.Drawing.Rectangle 0, 0, $w, $h
        $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush $rect, ([System.Drawing.Color]::FromArgb(0x38, 0xbd, 0xf8)), ([System.Drawing.Color]::FromArgb(0x4f, 0x46, 0xe5)), 70.0
        $blend = New-Object System.Drawing.Drawing2D.ColorBlend 3
        $blend.Colors = @([System.Drawing.Color]::FromArgb(0x38, 0xbd, 0xf8), [System.Drawing.Color]::FromArgb(0x25, 0x63, 0xeb), [System.Drawing.Color]::FromArgb(0x4f, 0x46, 0xe5))
        $blend.Positions = @(0.0, 0.55, 1.0)
        $brush.InterpolationColors = $blend
        $g.FillRectangle($brush, $rect)
        $brush.Dispose()
        $icon = 96 * $scale
        $g.DrawImage($iconPng, [int](($w - $icon) / 2), 70 * $scale, $icon, $icon)
        $font = New-Object System.Drawing.Font 'Segoe UI Semibold', (15 * $scale), ([System.Drawing.FontStyle]::Regular), ([System.Drawing.GraphicsUnit]::Pixel)
        $format = New-Object System.Drawing.StringFormat
        $format.Alignment = [System.Drawing.StringAlignment]::Center
        $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
        $textRect = New-Object System.Drawing.RectangleF 0, (180 * $scale), $w, (30 * $scale)
        $g.DrawString('Glass Finder', $font, [System.Drawing.Brushes]::White, $textRect, $format)
        $font.Dispose()
        $g.Dispose()
        $bmp.Save((Join-Path $wizardDir "wizard-$w.png"), [System.Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
    }
} finally {
    $iconPng.Dispose()
}

# ----- 4. Setup -----------------------------------------------------------------

Write-Host "==> Compiling the setup with $iscc" -ForegroundColor Cyan
Invoke-Native $iscc @(
    '/Qp',
    "/DAppVersion=$version",
    "/DBinDir=$binDir",
    "/DOutputDir=$outDir",
    "/DWizardDir=$wizardDir",
    (Join-Path $PSScriptRoot 'glassfinder.iss')
)
$setup = Join-Path $outDir "GlassFinderSetup-$version.exe"
Write-Host ''
Write-Host "Setup: $setup" -ForegroundColor Green
