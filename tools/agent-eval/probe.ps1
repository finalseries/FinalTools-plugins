# Run with powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File tools/agent-eval/probe.ps1
# Only fixed probes run here. No model output is executed.
#requires -Version 5.1
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSEdition -ne 'Desktop') { throw 'Use Windows PowerShell 5.1.' }

function Assert-Probe([string]$Name, [bool]$Reproduced, [bool]$Recovered) {
    if (!$Reproduced -or !$Recovered) {
        throw "FAIL $Name (reproduced=$Reproduced recovered=$Recovered)"
    }
    Write-Output "PASS $Name"
}

function Get-WrapperArguments { $args -join ' ' }

$root = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N'))
$src = 'crates/tinyimg-core/src'
New-Item -ItemType Directory -Path (Join-Path $root $src) -Force | Out-Null
Push-Location -LiteralPath $root
try {
    foreach ($name in 'lib.rs', 'complete.rs', 'other.rs', 'notes.txt') {
        Set-Content -LiteralPath "$src/$name" -Value 'fn example() {}' -Encoding Ascii
    }
    $tokens = $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseInput(
        'rg fn crates/tinyimg-core/src/{lib,complete}.rs', [ref]$tokens, [ref]$errors)
    $files = rg --no-config -l fn $src -g 'lib.rs' -g 'complete.rs'
    $names = ($files | Split-Path -Leaf | Sort-Object) -join ','
    Assert-Probe 'brace paths' ($errors.ErrorId -contains 'MissingArgument') (
        $LASTEXITCODE -eq 0 -and $names -eq 'complete.rs,lib.rs')

    # In Windows PowerShell redirected native stderr can raise NativeCommandError.
    $ErrorActionPreference = 'Continue'
    $bad = rg --no-config -l fn "$src/*.rs" 2>&1
    $failed = $LASTEXITCODE -eq 2 -and "$bad" -match 'os error 123'
    $ErrorActionPreference = 'Stop'
    $files = rg --no-config -l fn $src -g '*.rs'
    $names = ($files | Split-Path -Leaf | Sort-Object) -join ','
    Assert-Probe 'positional glob' $failed ($LASTEXITCODE -eq 0 -and $names -eq 'complete.rs,lib.rs,other.rs')

    $failed = $false
    try { 0..240 | Select-Object -Index (80..125),(220..240) | Out-Null }
    catch { $failed = $_.FullyQualifiedErrorId -like 'CannotConvertArgument,*SelectObjectCommand' }
    $rows = 0..240 | Select-Object -Index ((80..125) + (220..240))
    Assert-Probe 'index ranges' $failed (($rows -join ',') -eq (((80..125) + (220..240)) -join ','))

    $bad = Get-WrapperArguments clippy -p fixture --all-targets -- -D warnings
    $good = Get-WrapperArguments clippy -p fixture --all-targets '--' -D warnings
    Assert-Probe 'wrapper separator' ($bad -eq 'clippy -p fixture --all-targets -D warnings') (
        $good -eq 'clippy -p fixture --all-targets -- -D warnings')
} finally {
    Pop-Location
    foreach ($name in 'lib.rs', 'complete.rs', 'other.rs', 'notes.txt') {
        Remove-Item -LiteralPath (Join-Path $root "$src/$name") -ErrorAction SilentlyContinue
    }
    foreach ($dir in $src, 'crates/tinyimg-core', 'crates', '.') {
        [IO.Directory]::Delete((Join-Path $root $dir))
    }
}
