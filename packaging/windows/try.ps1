# Starts what people download: does a window open, and stay?
#
#   try.ps1 <dist> <version> <folder for the pictures>
param([string]$Dist, [string]$Version, [string]$Pictures)
$ErrorActionPreference = 'Stop'

New-Item -ItemType Directory -Force $Pictures | Out-Null
$work = New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid()))
Expand-Archive (Join-Path $Dist "TurboCord-$Version-windows-x86_64.zip") $work
$env:TURBOCORD_DATA_DIR = Join-Path $work 'data'
$program = Start-Process (Join-Path $work 'turbocord.exe') -PassThru `
    -RedirectStandardOutput (Join-Path $work 'out.log') -RedirectStandardError (Join-Path $work 'error.log')
$seen = 0
foreach ($second in 1..30) {
    Start-Sleep 1
    $program.Refresh()
    if ($program.HasExited) { break }
    if ($program.MainWindowHandle -ne 0) { $seen++ }
    if ($seen -ge 15) { break }
}
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$picture = New-Object Drawing.Bitmap $screen.Width, $screen.Height
try {
    [Drawing.Graphics]::FromImage($picture).CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
    $picture.Save((Join-Path $Pictures 'windows.png'))
} catch { Write-Host "no picture of the screen: $_" }
Get-Content (Join-Path $work 'out.log'), (Join-Path $work 'error.log')
if ($program.HasExited) { throw "TurboCord stopped with $($program.ExitCode)" }
# A title bar above the screen could be neither moved nor closed with the mouse.
Add-Type -Namespace TurboCord -Name Place -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
'@
$place = New-Object TurboCord.Place+Rect
$known = [TurboCord.Place]::GetWindowRect($program.MainWindowHandle, [ref]$place)
Write-Host "Place: $($place.Left), $($place.Top) to $($place.Right), $($place.Bottom) on $screen"
Write-Host "Window: '$($program.MainWindowTitle)', seen for $seen seconds"
Stop-Process $program
if ($seen -lt 15) { throw 'TurboCord did not open a window, or it did not stay' }
if (-not $known -or $place.Top -lt $screen.Top) { throw 'The title bar is above the screen' }
