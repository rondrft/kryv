# Draws the images of the installer from the logo of the application. Needs nothing but Windows:
#   powershell -ExecutionPolicy Bypass -File app\installer\images.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationCore, WindowsBase

$logo = Get-Content -Raw (Join-Path $PSScriptRoot '..\..\ui\src\components\Logo.svelte')
$paths = [regex]::Matches($logo, '<path ([^>]+)/>') | ForEach-Object {
    $path = @{}
    [regex]::Matches($_.Groups[1].Value, '([\w-]+)="([^"]+)"') | ForEach-Object {
        $path[$_.Groups[1].Value] = $_.Groups[2].Value
    }
    $path
}

function Get-Brush([string] $color) {
    New-Object Windows.Media.SolidColorBrush ([Windows.Media.ColorConverter]::ConvertFromString($color))
}

# A circle of light that fades out, stretched to an ellipse.
function Get-Glow([string] $color, [double] $x, [double] $y, [double] $width, [double] $height) {
    $from = [Windows.Media.ColorConverter]::ConvertFromString($color)
    $to = [Windows.Media.Color]::FromArgb(0, $from.R, $from.G, $from.B)
    $glow = New-Object Windows.Media.RadialGradientBrush $from, $to
    $glow.MappingMode = 'Absolute'
    $glow.Center = $glow.GradientOrigin = New-Object Windows.Point $x, $y
    $glow.RadiusX = $width
    $glow.RadiusY = $height
    $glow
}

function Add-Logo($context, [double] $x, [double] $y, [double] $size) {
    $context.PushTransform((New-Object Windows.Media.TranslateTransform $x, $y))
    $context.PushTransform((New-Object Windows.Media.ScaleTransform ($size / 125), ($size / 125)))
    $square = New-Object Windows.Rect 0, 0, 125, 125
    $context.PushClip((New-Object Windows.Media.RectangleGeometry $square, 27.5, 27.5))
    foreach ($path in $paths) {
        $fill = if ($path.fill -ne 'none') { Get-Brush $path.fill }
        $pen = $null
        if ($path.stroke) {
            $pen = New-Object Windows.Media.Pen (Get-Brush $path.stroke), ([double] $path['stroke-width'])
            $pen.LineJoin = 'Round'
            $pen.StartLineCap = $pen.EndLineCap = 'Round'
        }
        $context.DrawGeometry($fill, $pen, [Windows.Media.Geometry]::Parse('F1 ' + $path.d))
    }
    1..3 | ForEach-Object { $context.Pop() }
}

function Add-Text($context, [string] $text, [string] $weight, [double] $size, [string] $color,
    [double] $x, [double] $y, [double] $width, [double] $line, [double] $scale) {
    $family = New-Object Windows.Media.FontFamily 'Segoe UI'
    $face = New-Object Windows.Media.Typeface $family, ([Windows.FontStyles]::Normal),
        ([Windows.FontWeights]::$weight), ([Windows.FontStretches]::Normal)
    $formatted = New-Object Windows.Media.FormattedText $text,
        ([Globalization.CultureInfo]::InvariantCulture), ([Windows.FlowDirection]::LeftToRight),
        $face, $size, (Get-Brush $color), $scale
    $formatted.MaxTextWidth = $width
    $formatted.LineHeight = $line
    $context.DrawText($formatted, (New-Object Windows.Point $x, $y))
}

function Save-Image([string] $name, [int] $width, [int] $height, [scriptblock] $draw) {
    # One per common display scale, because the installer cannot resize them smoothly.
    foreach ($percent in 100, 125, 150, 175, 200) {
        $scale = $percent / 100
        $visual = New-Object Windows.Media.DrawingVisual
        $context = $visual.RenderOpen()
        # The color of the dialogs. Both images fade into it at the edges, because the size of the
        # dialogs depends on the fonts of the system.
        $context.DrawRectangle((Get-Brush '#141416'), $null, (New-Object Windows.Rect 0, 0, $width, $height))
        & $draw $context $scale
        $context.Close()
        $size = $width, $height | ForEach-Object { [int] [Math]::Floor($_ * $scale + 0.5) }
        $bitmap = New-Object Windows.Media.Imaging.RenderTargetBitmap $size[0], $size[1],
            (96 * $scale), (96 * $scale), ([Windows.Media.PixelFormats]::Pbgra32)
        $bitmap.Render($visual)
        $opaque = New-Object Windows.Media.Imaging.FormatConvertedBitmap $bitmap,
            ([Windows.Media.PixelFormats]::Bgr24), $null, 0
        $encoder = New-Object Windows.Media.Imaging.BmpBitmapEncoder
        $encoder.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($opaque))
        $file = [IO.File]::Create((Join-Path $PSScriptRoot "images\$name-$percent.bmp"))
        $encoder.Save($file)
        $file.Close()
    }
}

New-Item -ItemType Directory -Force (Join-Path $PSScriptRoot 'images') | Out-Null

Save-Image 'sidebar' 164 314 {
    param($context, $scale)
    $all = New-Object Windows.Rect 0, 0, 164, 314
    $context.DrawRectangle((Get-Glow '#12ffffff' 0 0 160 150), $null, $all)
    $context.DrawRectangle((Get-Glow '#7a3c64dc' 0 206 150 108), $null, $all)
    Add-Logo $context 22 28 56
    Add-Text $context 'Kryv' 'SemiBold' 27 '#f5f5f7' 20 96 140 34 $scale
    Add-Text $context 'Your project secrets, encrypted on your device' 'Normal' 12 '#a6a6ab' 22 136 104 17 $scale
}

Save-Image 'header' 150 57 {
    param($context, $scale)
    $all = New-Object Windows.Rect 0, 0, 150, 57
    $context.DrawRectangle((Get-Glow '#383c64dc' 95 28 54 28), $null, $all)
    Add-Logo $context 58 14 28
    Add-Text $context 'Kryv' 'SemiBold' 18 '#f5f5f7' 94 15 56 24 $scale
}
