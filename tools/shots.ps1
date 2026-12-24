# Takes the store's pictures of the panels (docs/store.md): each plug-in's `store_shots` test writes its panels with made-up
# contents, and FinalTools' own window draws them. A window comes up in a corner of the screen for about three seconds each,
# over everything else and without the focus; only that part of the screen is read.
#
#   tools\shots.ps1 -FinalTools <a FinalTools checkout> [-Only <plug-in>] [-Look light|dark]
#
# They end up in target\shots\<plug-in>-<name>.png. The ones that are to be in the store go to plugins\<plug-in>\store\<name>.png
# by hand, once they were looked at.
param(
    [Parameter(Mandatory)][string]$FinalTools,
    [string]$Only = '*',
    [ValidateSet('light', 'dark')][string]$Look = 'light'
)
$ErrorActionPreference = 'Stop'
$FinalTools = (Resolve-Path -LiteralPath $FinalTools).ProviderPath
$root = Split-Path $PSScriptRoot
$out = Join-Path $root 'target\shots'
New-Item -ItemType Directory -Force $out | Out-Null

$ids = @(Get-ChildItem (Join-Path $root 'plugins') -Directory -Filter $Only | ForEach-Object Name)
if (!$ids) { throw "no plug-in $Only" }
foreach ($id in $ids) { Remove-Item (Join-Path $out "$id-*") }
$env:FT_STORE_SHOTS = $out
Push-Location $root
try {
    cargo test --locked --lib @($ids | ForEach-Object { '-p'; $_ }) -- --ignored store_shots
    if ($LASTEXITCODE) { throw 'the panels were not written' }
    Set-Location $FinalTools
    cargo build --locked -p ft-launcher-win --example glass_gallery
    if ($LASTEXITCODE) { throw 'the gallery was not built' }
} finally {
    Pop-Location
    Remove-Item Env:FT_STORE_SHOTS
}
$gallery = Join-Path $FinalTools 'target\debug\examples\glass_gallery.exe'

Add-Type -AssemblyName System.Drawing
Add-Type 'using System; using System.Runtime.InteropServices; public class Dpi { [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v); }'
[void][Dpi]::SetProcessDpiAwarenessContext([IntPtr](-4))
foreach ($panel in Get-ChildItem $out -Filter '*.json' | Where-Object { $ids -contains $_.Name.Split('-')[0] }) {
    $said = Join-Path $out "$($panel.BaseName).txt"
    $run = Start-Process $gallery "shown $Look `"tree=$($panel.FullName)`" 20" -PassThru -WindowStyle Hidden -RedirectStandardOutput $said
    try {
        # It says where it is once it is there; the window then takes a moment to come up.
        for ($t = 0; $t -lt 100 -and !(Get-Content $said); $t++) { Start-Sleep -Milliseconds 100 }
        $at = @((Get-Content $said -First 1) -split ' ' | ForEach-Object { [int]$_ })
        if ($at.Count -ne 4) { throw "$($panel.Name) was not drawn" }
        Start-Sleep -Milliseconds 1800
        $picture = New-Object System.Drawing.Bitmap $at[2], $at[3]
        $canvas = [System.Drawing.Graphics]::FromImage($picture)
        $canvas.CopyFromScreen($at[0], $at[1], 0, 0, $picture.Size)
        # Without the window that is what was behind it: somebody's desktop.
        $run.Refresh()
        if ($run.HasExited) { throw "$($panel.Name): the window was gone before its picture was taken" }
        $picture.Save((Join-Path $out "$($panel.BaseName).png"))
        $canvas.Dispose()
        $picture.Dispose()
    } finally {
        if (!$run.HasExited) { $run.Kill(); $run.WaitForExit() }
        Remove-Item $said
    }
}
Get-ChildItem $out -Filter '*.png' | ForEach-Object FullName
