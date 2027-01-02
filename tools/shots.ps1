# Takes the store's pictures of the panels (docs/store.md): each plug-in's `store_shots` test writes its panels with made-up
# contents, and FinalTools' own window draws them. A window comes up in a corner of the screen for about three seconds each,
# over everything else and without the focus; only that part of the screen is read.
#
#   tools\shots.ps1 -FinalTools <a FinalTools checkout> [-Only <plug-in>] [-Look light|dark] [-Language zh|en]
#   tools\shots.ps1 -PanelsOnly [-Only <plug-in>] [-Language zh|en]
#
# They end up in target\shots\<plug-in>-<name>.png (use -- before a hyphenated name), the English ones in target\shots\en.
# The ones that are to be in the store go to plugins\<plug-in>\store\<name>.png, or <name>-en.png,
# by hand, once they were looked at.
[CmdletBinding(DefaultParameterSetName = 'Capture')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Capture')][string]$FinalTools,
    [Parameter(Mandatory, ParameterSetName = 'Panels')][switch]$PanelsOnly,
    [string]$Only = '*',
    [Parameter(ParameterSetName = 'Capture')]
    [ValidateSet('light', 'dark')][string]$Look = 'light',
    [ValidateSet('zh', 'en')][string]$Language = 'zh'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if ($PanelsOnly) {
    # Keep the last screenshots and their inputs intact.
    $out = Join-Path $root 'target\shot-panels'
} else {
    $FinalTools = (Resolve-Path -LiteralPath $FinalTools).ProviderPath
    $out = Join-Path $root 'target\shots'
}
if ($Language -ne 'zh') { $out = Join-Path $out $Language }
New-Item -ItemType Directory -Force $out | Out-Null

$ids = @(Get-ChildItem -LiteralPath (Join-Path $root 'plugins') -Directory -Filter $Only | ForEach-Object Name)
if (!$ids) { throw "no plug-in $Only" }

function Get-ShotPath($panel) {
    $id = $panel.Directory.Name
    $name = $panel.BaseName.Substring('panel-'.Length)
    # IDs never contain --. Keep a-b/c and a/b-c distinct in the flat output.
    if ($name.Contains('-')) { return Join-Path $out "$id--$name.png" }
    Join-Path $out "$id-$name.png"
}

# Shots::of gives each plug-in a folder. Only its previous panels identify its PNGs in the shared output.
$folders = foreach ($id in $ids) {
    $folder = New-Item -ItemType Directory -Force (Join-Path $out $id)
    foreach ($file in Get-ChildItem -LiteralPath $folder.FullName -File -Filter 'panel-*') {
        if ($file.Extension -eq '.json') {
            $png = Get-ShotPath $file
            if (Test-Path -LiteralPath $png -PathType Leaf) { Remove-Item -LiteralPath $png }
        } elseif ($file.Name -notmatch '\.\d+\.img$') { continue }
        Remove-Item -LiteralPath $file.FullName
    }
    $folder.FullName
}
$previous = $env:FT_STORE_SHOTS
$spoken = $env:FT_PLUGIN_LANGUAGE
Push-Location -LiteralPath $root
try {
    $env:FT_STORE_SHOTS = $out
    $env:FT_PLUGIN_LANGUAGE = $Language
    cargo test --locked --lib @($ids | ForEach-Object { '-p'; $_ }) -- --ignored store_shots
    if ($LASTEXITCODE) { throw 'the panels were not written' }
    if ($PanelsOnly) {
        $panels = Get-ChildItem -LiteralPath $folders -Filter "panel-*.json" -File
        if (!$panels) { throw "no panels written for $Only" }
        $panels | ForEach-Object FullName
        return
    }
    Set-Location -LiteralPath $FinalTools
    cargo build --locked -p ft-launcher-win --example glass_gallery
    if ($LASTEXITCODE) { throw 'the gallery was not built' }
} finally {
    $env:FT_STORE_SHOTS = $previous
    $env:FT_PLUGIN_LANGUAGE = $spoken
    Pop-Location
}
$gallery = Join-Path $FinalTools 'target\debug\examples\glass_gallery.exe'

Add-Type -AssemblyName System.Drawing
Add-Type 'using System; using System.Runtime.InteropServices; public class Dpi { [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v); }'
[void][Dpi]::SetProcessDpiAwarenessContext([IntPtr](-4))
Add-Type 'using System; using System.Runtime.InteropServices; public class Seen {
    [StructLayout(LayoutKind.Sequential)] struct Box { public int Left, Top, Right, Bottom; }
    delegate bool Each(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr data);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Box box);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, int what, out int value, int size);
    // Whether one window of this process fills the place and no other process has one over any of it. The picture is of two
    // windows, glass over a backdrop, so neither has it alone.
    public static bool Only(int process, int[] at) {
        bool filled = false;
        // From the uppermost down.
        EnumWindows((window, data) => {
            uint owner; Box box; int cloaked;
            if (!IsWindowVisible(window) || !GetWindowRect(window, out box)) return true;
            if (DwmGetWindowAttribute(window, 14, out cloaked, 4) == 0 && cloaked != 0) return true;
            int right = at[0] + at[2], bottom = at[1] + at[3];
            if (box.Left >= right || box.Right <= at[0] || box.Top >= bottom || box.Bottom <= at[1]) return true;
            GetWindowThreadProcessId(window, out owner);
            if (owner != process) return false;
            filled = box.Left <= at[0] && box.Top <= at[1] && box.Right >= right && box.Bottom >= bottom;
            return !filled;
        }, IntPtr.Zero);
        return filled;
    }
}'
foreach ($panel in Get-ChildItem -LiteralPath $folders -File -Filter 'panel-*.json') {
    $said = Join-Path $panel.DirectoryName "$($panel.BaseName).txt"
    $run = $picture = $canvas = $null
    $icon = Join-Path $root "plugins\$($panel.Directory.Name)\icon.png"
    $icon = if (Test-Path -LiteralPath $icon -PathType Leaf) { "`"icon=$icon`" " }
    try {
        $run = Start-Process $gallery "shown $Look $(if ($Language -eq 'en') { 'en ' })`"tree=$($panel.FullName)`" ${icon}20" -PassThru -WindowStyle Hidden -RedirectStandardOutput $said
        # It says where it is once it is there; the window then takes a moment to come up.
        for ($t = 0; $t -lt 100 -and !(Get-Content -LiteralPath $said); $t++) { Start-Sleep -Milliseconds 100 }
        $at = @((Get-Content -LiteralPath $said -First 1) -split ' ' | ForEach-Object { [int]$_ })
        if ($at.Count -ne 4) { throw "$($panel.Name) was not drawn" }
        Start-Sleep -Milliseconds 1800
        $picture = New-Object System.Drawing.Bitmap $at[2], $at[3]
        $canvas = [System.Drawing.Graphics]::FromImage($picture)
        # Never what somebody has open behind it or over it.
        if (![Seen]::Only($run.Id, $at)) { throw "$($panel.Name): its window was gone or covered" }
        $canvas.CopyFromScreen($at[0], $at[1], 0, 0, $picture.Size)
        if (![Seen]::Only($run.Id, $at)) {
            throw "$($panel.Name): its window was gone or covered while its picture was taken"
        }
        $png = Get-ShotPath $panel
        $picture.Save($png)
        $png
    } finally {
        if ($canvas) { $canvas.Dispose() }
        if ($picture) { $picture.Dispose() }
        try {
            if ($run -and !$run.HasExited) { $run.Kill(); $run.WaitForExit() }
        } finally {
            if ($run) { $run.Dispose() }
            if (Test-Path -LiteralPath $said) { Remove-Item -LiteralPath $said }
        }
    }
}
