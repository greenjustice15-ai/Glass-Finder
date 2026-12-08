<#
.SYNOPSIS
    Builds glassfinder.ico and glassfinder-256.png from glassfinder.svg.

.DESCRIPTION
    Renders the SVG at 256 x 256 with Microsoft Edge in headless mode (part of
    Windows 10 and 11, so no extra tool is needed), scales it down with
    high-quality filtering for the smaller sizes, and writes a Windows icon
    with PNG images at 16, 20, 24, 32, 40, 48, 64, 128 and 256 pixels.

    Run it after changing the SVG and commit the results:

        powershell -ExecutionPolicy Bypass -File assets\icon\build-icon.ps1
#>
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$here = $PSScriptRoot
$svg = Join-Path $here 'glassfinder.svg'
$png256 = Join-Path $here 'glassfinder-256.png'
$ico = Join-Path $here 'glassfinder.ico'
$sizes = @(16, 20, 24, 32, 40, 48, 64, 128, 256)

$edge = @(
    "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
    "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw 'Microsoft Edge was not found; it renders the SVG.' }

$work = Join-Path ([IO.Path]::GetTempPath()) ("gf-icon-" + [Guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null
try {
    # 1. Render the SVG at 256 x 256 on a transparent background.
    $page = Join-Path $work 'icon.html'
    $svgUri = ([Uri]$svg).AbsoluteUri
    [IO.File]::WriteAllText($page, "<!DOCTYPE html><html><body style=`"margin:0;background:transparent`"><img src=`"$svgUri`" width=`"256`" height=`"256`" style=`"display:block`"></body></html>")
    $shot = Join-Path $work 'shot.png'
    # Edge reports progress on stderr; Windows PowerShell would turn that into
    # an error under 'Stop', so relax it for this one call.
    $ErrorActionPreference = 'Continue'
    & $edge --headless=new --disable-gpu --hide-scrollbars --allow-file-access-from-files `
        --default-background-color=00000000 --window-size=256,256 `
        "--screenshot=$shot" ([Uri]$page).AbsoluteUri 2>&1 | Out-Null
    $ErrorActionPreference = 'Stop'
    for ($i = 0; $i -lt 50 -and -not (Test-Path $shot); $i++) { Start-Sleep -Milliseconds 100 }
    if (-not (Test-Path $shot)) { throw 'Edge did not write the screenshot.' }

    $master = [System.Drawing.Bitmap]::FromFile($shot)
    try {
        if ($master.Width -lt 256 -or $master.Height -lt 256) {
            throw "Edge rendered $($master.Width) x $($master.Height), expected 256 x 256."
        }
        if ($master.GetPixel(0, 0).A -ne 0) { throw 'The background is not transparent.' }

        # 2. One PNG per size.
        $images = @()
        foreach ($size in $sizes) {
            $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
            $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
            $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
            $g.Clear([System.Drawing.Color]::Transparent)
            $g.DrawImage($master, (New-Object System.Drawing.Rectangle 0, 0, $size, $size), 0, 0, 256, 256, [System.Drawing.GraphicsUnit]::Pixel)
            $g.Dispose()
            $ms = New-Object IO.MemoryStream
            $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
            if ($size -eq 256) { $bmp.Save($png256, [System.Drawing.Imaging.ImageFormat]::Png) }
            $bmp.Dispose()
            $images += , @($size, $ms.ToArray())
        }
    } finally {
        $master.Dispose()
    }

    # 3. The .ico: header, one 16-byte entry per image, then the PNG data.
    $out = New-Object IO.MemoryStream
    $w = New-Object IO.BinaryWriter $out
    $w.Write([UInt16]0); $w.Write([UInt16]1); $w.Write([UInt16]$images.Count)
    $offset = 6 + 16 * $images.Count
    foreach ($img in $images) {
        $size = $img[0]; $data = $img[1]
        $dim = if ($size -ge 256) { 0 } else { $size }
        $w.Write([byte]$dim); $w.Write([byte]$dim); $w.Write([byte]0); $w.Write([byte]0)
        $w.Write([UInt16]1); $w.Write([UInt16]32)
        $w.Write([UInt32]$data.Length); $w.Write([UInt32]$offset)
        $offset += $data.Length
    }
    foreach ($img in $images) { $w.Write([byte[]]$img[1]) }
    $w.Flush()
    [IO.File]::WriteAllBytes($ico, $out.ToArray())
    Write-Host "Wrote $ico ($($out.Length) bytes, $($images.Count) sizes) and $png256"
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
