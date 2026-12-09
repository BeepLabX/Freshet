# Renders the MSI wizard's banner (493x58) and side panel (493x312) from the brand mark.
# Run with Windows PowerShell: powershell -STA -File scripts\make-installer-art.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationCore, PresentationFramework, WindowsBase
$root = Split-Path -Parent $PSScriptRoot
$marks = [System.Windows.Markup.XamlReader]::Parse([System.IO.File]::ReadAllText((Join-Path $root 'src\Freshet\Assets\BrandMark.xaml')))

function Save-Bmp([int]$width, [int]$height, [scriptblock]$draw, [string]$name) {
    $visual = New-Object System.Windows.Media.DrawingVisual
    $dc = $visual.RenderOpen()
    $dc.DrawRectangle([System.Windows.Media.Brushes]::White, $null, (New-Object System.Windows.Rect 0, 0, $width, $height))
    & $draw $dc
    $dc.Close()
    $bitmap = New-Object System.Windows.Media.Imaging.RenderTargetBitmap $width, $height, 96, 96, ([System.Windows.Media.PixelFormats]::Pbgra32)
    $bitmap.Render($visual)
    # Windows Installer shows 24-bit bitmaps; there is no transparency to keep.
    $opaque = New-Object System.Windows.Media.Imaging.FormatConvertedBitmap $bitmap, ([System.Windows.Media.PixelFormats]::Bgr24), $null, 0
    $encoder = New-Object System.Windows.Media.Imaging.BmpBitmapEncoder
    $encoder.Frames.Add([System.Windows.Media.Imaging.BitmapFrame]::Create($opaque))
    $path = Join-Path $root "release\$name"
    $stream = [System.IO.File]::Create($path)
    try { $encoder.Save($stream) } finally { $stream.Dispose() }
    Get-Item -LiteralPath $path | Select-Object FullName, Length
}

# Welcome and finish pages: the text sits on the white right side (from x 164).
Save-Bmp 493 312 {
    param($dc)
    $panel = New-Object System.Windows.Media.LinearGradientBrush ([System.Windows.Media.Color]::FromRgb(0xEA, 0xF6, 0xFD)), ([System.Windows.Media.Color]::FromRgb(0xD6, 0xE4, 0xFA)), 90
    $dc.DrawRectangle($panel, $null, (New-Object System.Windows.Rect 0, 0, 164, 312))
    $dc.DrawImage($marks['BrandMark'], (New-Object System.Windows.Rect 34, 72, 96, 96))
} 'installer-dialog.bmp'

# Other pages: title and description on the left, the mark on the right.
Save-Bmp 493 58 {
    param($dc)
    $dc.DrawImage($marks['BrandMark'], (New-Object System.Windows.Rect 437, 9, 40, 40))
} 'installer-banner.bmp'
