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
# The page draws itself after the window is there.
Start-Sleep -Seconds 5

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$bitmap = [System.Drawing.Bitmap]::new($screen.Width, $screen.Height)
[System.Drawing.Graphics]::FromImage($bitmap).CopyFromScreen(0, 0, 0, 0, $bitmap.Size)
$bitmap.Save([System.IO.Path]::GetFullPath($Picture, $PWD))

[void] $app.CloseMainWindow()
Wait-For "quitting" { $app.HasExited }
Get-ChildItem $log | Get-Content | Write-Host

Start-Process "$folder/uninstall.exe" -ArgumentList "/S" -Wait
Wait-For "removing it" { -not (Test-Path "$folder/mirno-desktop.exe") }
Write-Host "It installs, starts, quits and can be removed."
