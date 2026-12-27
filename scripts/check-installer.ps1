# Installs the setup program that `pnpm build:release` made, starts Mirno, and removes it again.
# For a computer that is thrown away after it, because it takes the place of an installed Mirno.
#
#   pwsh scripts/check-installer.ps1 -Picture mirno.png

param([Parameter(Mandatory)] [string] $Picture)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot
$defaults = Get-Content "$root/config/defaults.json" -Raw | ConvertFrom-Json
$bundle = Get-Content "$root/apps/desktop/src-tauri/tauri.bundle.conf.json" -Raw | ConvertFrom-Json
$name = $defaults.product.name
$log = "$env:LOCALAPPDATA/$($bundle.identifier)/logs"
$entry = "HKCU:/Software/Microsoft/Windows/CurrentVersion/Uninstall/$name"

function Wait-For([string] $what, [scriptblock] $check) {
    for ($i = 0; $i -lt 60; $i++) {
        if (& $check) { return }
        Start-Sleep -Milliseconds 500
    }
    Get-ChildItem $log -ErrorAction SilentlyContinue | Get-Content | Write-Host
    throw "$what did not happen within 30 seconds"
}

$setup = Get-ChildItem "$root/target/release/bundle/nsis/*.exe"
Start-Process $setup.FullName -ArgumentList "/S" -Wait
$folder = (Get-ItemProperty $entry).InstallLocation.Trim('"')
Get-ChildItem $folder -Recurse | ForEach-Object { Write-Host $_.FullName $_.Length }

$app = Start-Process "$folder/mirno-desktop.exe" -PassThru
Wait-For "the start of the service" {
    Get-ChildItem $log -ErrorAction SilentlyContinue | Select-String "service started" -Quiet
}
Wait-For "the window" { $app.Refresh(); $app.MainWindowHandle -ne 0 }
# The page draws itself after the window is there, and the taskbar fetches the icon.
Start-Sleep -Seconds 20

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Native -Name Window -MemberDefinition @"
public struct Area { public int Left, Top, Right, Bottom; }
[DllImport("dwmapi.dll")]
public static extern int DwmGetWindowAttribute(IntPtr window, int what, out Area area, int size);
"@
# What is seen of the window, without its shadow.
$seen = [Native.Window+Area]::new()
[void] [Native.Window]::DwmGetWindowAttribute($app.MainWindowHandle, 9, [ref] $seen, 16)
$room = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
Write-Host "window $($seen.Left),$($seen.Top) to $($seen.Right),$($seen.Bottom) on $room"

$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$bitmap = [System.Drawing.Bitmap]::new($screen.Width, $screen.Height)
[System.Drawing.Graphics]::FromImage($bitmap).CopyFromScreen(0, 0, 0, 0, $bitmap.Size)
$bitmap.Save([System.IO.Path]::GetFullPath($Picture, $PWD))

# Windows counts the line around it, which has no content.
$room.Inflate(1, 1)
$fits = $seen.Right -gt $seen.Left -and $seen.Left -ge $room.Left -and $seen.Top -ge $room.Top -and
    $seen.Right -le $room.Right -and $seen.Bottom -le $room.Bottom
if (-not $fits) { throw "a part of the window lies outside the screen" }

[void] $app.CloseMainWindow()
Wait-For "quitting" { $app.HasExited }
Get-ChildItem $log | Get-Content | Write-Host

Start-Process "$folder/uninstall.exe" -ArgumentList "/S" -Wait
Wait-For "removing it" { -not (Test-Path "$folder/mirno-desktop.exe") }
Write-Host "It installs, starts, quits and can be removed."
