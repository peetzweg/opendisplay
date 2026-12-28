# Makes the tray icons (assets\tray-*.ico) and the pictures of the tray
# icon's states for the README, from the Mac app's menu bar symbol. The app
# icon (assets\app.ico) comes from tools/icon/export.py, like every other
# app's icon:
#
#   tray-waiting-*.ico      the menu bar symbol, outline: waiting for a device
#   tray-active-*.ico       the same, filled: streaming
#   tray-warning.ico        the outline in amber: mirroring instead / a problem
#   sun.ico, sun-light.ico  the brightness button in the window, for a
#                           light and for a dark window
#
# "dark" is drawn white, for a dark taskbar; "light" dark, for a light one.
# The symbol's shapes are those of OpenDisplaySymbol.svg and
# OpenDisplaySymbolFilled.svg (19 x 15 points), drawn again here because
# Windows has no SVG renderer to hand.
#
# Run: powershell -File packaging\make_icons.ps1   (Windows PowerShell 5.1, no modules)

Add-Type -AssemblyName System.Drawing
$sender = Split-Path -Parent $PSScriptRoot
$assets = Join-Path $sender 'assets'
$images = Join-Path $sender 'docs\images'

function New-Bitmap([int]$n) {
    New-Object System.Drawing.Bitmap $n, $n, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
}

function ConvertTo-Png($bitmap) {
    $ms = New-Object System.IO.MemoryStream
    $bitmap.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    , ($ms.ToArray())
}

# A rectangle with its own corner radius on the left and on the right.
function New-RoundedRect($x0, $y0, $x1, $y1, $left, $right) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $p.AddArc($x0, $y0, 2 * $left, 2 * $left, 180, 90)
    $p.AddArc($x1 - 2 * $right, $y0, 2 * $right, 2 * $right, 270, 90)
    $p.AddArc($x1 - 2 * $right, $y1 - 2 * $right, 2 * $right, 2 * $right, 0, 90)
    $p.AddArc($x0, $y1 - 2 * $left, 2 * $left, 2 * $left, 90, 90)
    $p.CloseFigure()
    $p
}

# The symbol in a square of $n pixels, on the graphics $g at ($x, $y).
function Add-Symbol($g, [single]$x, [single]$y, [int]$n, [bool]$filled, [System.Drawing.Color]$color) {
    $state = $g.Save()
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $s = $n / 19.0
    $g.TranslateTransform($x, $y + ($n - 15.0 * $s) / 2.0)
    $g.ScaleTransform($s, $s)
    if ($filled) {
        $brush = New-Object System.Drawing.SolidBrush $color
        $g.FillPath($brush, (New-RoundedRect 1.5 1 8.75 12 0.75 1.45))
        $g.FillPath($brush, (New-RoundedRect 1.5 13 8.75 14 0.5 0.5))
        $g.FillPath($brush, (New-RoundedRect 9.75 4.5 17.5 14 1.45 0.75))
        $brush.Dispose()
    }
    else {
        # 1 point strokes; never thinner than a pixel and a bit.
        $width = if ($n -ge 32) { 1.0 } else { 1.15 / $s }
        $pen = New-Object System.Drawing.Pen $color, $width
        $pen.StartCap = 'Round'; $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
        $d = 1.9
        $laptop = New-Object System.Drawing.Drawing2D.GraphicsPath
        $laptop.AddLine(2, 1.5, 7.3, 1.5)
        $laptop.AddArc(8.25 - $d, 1.5, $d, $d, 270, 90)
        $laptop.AddLine(8.25, 2.45, 8.25, 10.55)
        $laptop.AddArc(8.25 - $d, 11.5 - $d, $d, $d, 0, 90)
        $laptop.AddLine(7.3, 11.5, 2, 11.5)
        $tablet = New-Object System.Drawing.Drawing2D.GraphicsPath
        $tablet.AddLine(17, 5, 11.2, 5)
        $tablet.AddArc(10.25, 5, $d, $d, 270, -90)
        $tablet.AddLine(10.25, 5.95, 10.25, 12.55)
        $tablet.AddArc(10.25, 13.5 - $d, $d, $d, 180, -90)
        $tablet.AddLine(11.2, 13.5, 17, 13.5)
        $g.DrawPath($pen, $laptop)
        $g.DrawLine($pen, 2, 13.5, 8.25, 13.5)
        $g.DrawPath($pen, $tablet)
        $pen.Dispose()
    }
    $g.Restore($state)
}

function New-Symbol([int]$n, [bool]$filled, [System.Drawing.Color]$color) {
    $bitmap = New-Bitmap $n
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    Add-Symbol $g 0 0 $n $filled $color
    $g.Dispose()
    $png = ConvertTo-Png $bitmap
    $bitmap.Dispose()
    , $png
}

# An .ico of PNG images, one for each size.
function Write-Ico([string]$path, [int[]]$sizes, [byte[][]]$pngs) {
    $ms = New-Object System.IO.MemoryStream
    $w = New-Object System.IO.BinaryWriter $ms
    $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    for ($i = 0; $i -lt $sizes.Count; $i++) {
        $side = if ($sizes[$i] -ge 256) { 0 } else { $sizes[$i] }
        $w.Write([byte]$side); $w.Write([byte]$side); $w.Write([byte]0); $w.Write([byte]0)
        $w.Write([uint16]1); $w.Write([uint16]32)
        $w.Write([uint32]$pngs[$i].Length); $w.Write([uint32]$offset)
        $offset += $pngs[$i].Length
    }
    foreach ($png in $pngs) { $w.Write($png) }
    $w.Flush()
    [System.IO.File]::WriteAllBytes($path, $ms.ToArray())
}

# The tray icons.
$white = [System.Drawing.Color]::White
$dark = [System.Drawing.Color]::FromArgb(255, 28, 28, 30)
$amber = [System.Drawing.Color]::FromArgb(255, 242, 165, 22)
$tray = 16, 20, 24, 32, 40, 48, 64
$icons = @(
    @('tray-waiting-dark', $false, $white), @('tray-active-dark', $true, $white),
    @('tray-waiting-light', $false, $dark), @('tray-active-light', $true, $dark),
    @('tray-warning', $false, $amber)
)
foreach ($icon in $icons) {
    $pngs = @()
    foreach ($n in $tray) { $pngs += , (New-Symbol $n $icon[1] $icon[2]) }
    Write-Ico (Join-Path $assets "$($icon[0]).ico") $tray $pngs
}

# The sun on the brightness button of a device's row: a disc and eight rays.
function New-Sun([int]$n, [System.Drawing.Color]$dark) {
    $bitmap = New-Bitmap $n
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $c = $n / 2.0
    $disc = $n * 0.21
    $brush = New-Object System.Drawing.SolidBrush $dark
    $g.FillEllipse($brush, [single]($c - $disc), [single]($c - $disc), [single](2 * $disc), [single](2 * $disc))
    $brush.Dispose()
    $pen = New-Object System.Drawing.Pen $dark, ([single][Math]::Max(1.2, $n / 13.0))
    $pen.StartCap = 'Round'; $pen.EndCap = 'Round'
    for ($i = 0; $i -lt 8; $i++) {
        $a = $i * [Math]::PI / 4
        $from = $n * 0.33; $to = $n * 0.46
        $g.DrawLine($pen, [single]($c + $from * [Math]::Cos($a)), [single]($c + $from * [Math]::Sin($a)),
            [single]($c + $to * [Math]::Cos($a)), [single]($c + $to * [Math]::Sin($a)))
    }
    $pen.Dispose(); $g.Dispose()
    $png = ConvertTo-Png $bitmap
    $bitmap.Dispose()
    , $png
}
foreach ($sun in @(@('sun', $dark), @('sun-light', $white))) {
    $pngs = @()
    foreach ($n in $tray) { $pngs += , (New-Sun $n $sun[1]) }
    Write-Ico (Join-Path $assets "$($sun[0]).ico") $tray $pngs
}

# The states for the README: the symbol on a tile like a dark taskbar.
$states = @(@('state-waiting', $false, $white), @('state-active', $true, $white), @('state-warning', $false, $amber))
foreach ($state in $states) {
    $tile = New-Bitmap 40
    $g = [System.Drawing.Graphics]::FromImage($tile)
    $g.SmoothingMode = 'AntiAlias'
    $brush = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 32, 32, 32))
    $g.FillPath($brush, (New-RoundedRect 0 0 40 40 8 8))
    $brush.Dispose()
    Add-Symbol $g 8 8 24 $state[1] $state[2]
    $g.Dispose()
    $tile.Save((Join-Path $images "$($state[0]).png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $tile.Dispose()
}
Write-Output "icons written to $assets, state pictures to $images"
