# Publishes what CI built from main (docs/store.md). Run by the owner: it needs a gh login that may write releases and, for
# -Index, the owner's 1Password.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1            what main's build holds; changes nothing
#   powershell ... tools\publish.ps1 -Packages                                       a Release for each package without one
#   powershell ... tools\publish.ps1 -Index [-SkipSign]                              the store's index of those Releases
#
# No package from this machine is taken. Each comes from CI's run for main's newest commit or, when its version was
# released before, from that Release; and GitHub must have signed that this repository's workflow built it from main.
#
# The private key is read with one `op read`; it is never written to disk or printed. The public key it derives is compared
# with FinalTools' own before anything is signed. -SkipSign makes the index and stops: nothing is signed or uploaded.
[CmdletBinding()]
param([switch]$Packages, [switch]$Index, [switch]$SkipSign)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Repo = 'finalseries/FinalTools-plugins'
$Workflow = 'ci.yml'
$IndexTag = 'store-index'
# The key FinalTools' releases are signed with: the reference to its private half, and the public half as FinalTools has it
# (crates/ft-update-core/src/key.rs).
$KeyRef = 'op://Private/FinalTools release signing key/private_key_pkcs8'
$PublicKeyHex = '3abd6b55eab47055592bf563da7f103aea4e0b15f7758f62d26a572c86df201695deb22e47e260d369d16b18ace7dd118f36831ef9096759914c176ea56123bd'
$root = Split-Path -Parent $PSScriptRoot

function Invoke-Checked([string]$what, [scriptblock]$command) {
  $out = & $command
  if ($LASTEXITCODE -ne 0) { throw "$what failed (exit code $LASTEXITCODE)" }
  return $out
}

# Stops unless GitHub signed that the workflow built exactly this file from main, on a machine of GitHub's.
function Assert-Built([string]$zip) {
  Invoke-Checked "checking that CI built $(Split-Path -Leaf $zip)" {
    gh attestation verify $zip --repo $Repo --signer-workflow "$Repo/.github/workflows/$Workflow" --source-ref refs/heads/main --deny-self-hosted-runners
  } | Out-Null
}

# plugin.json as the package has it.
function Read-Manifest([string]$zip) {
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
  try {
    $reader = New-Object System.IO.StreamReader($archive.GetEntry('plugin.json').Open(), [System.Text.Encoding]::UTF8)
    try { return $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
  } finally { $archive.Dispose() }
}

# The 64-byte r||s signature of $bytes, ECDSA P-256 over SHA-256, in base64.
function Get-Signature([byte[]]$bytes) {
  Write-Host '== op read (one call; approve it in 1Password)'
  $b64 = Invoke-Checked 'op read' { op read $KeyRef }
  $pkcs8 = [Convert]::FromBase64String(($b64 -join '').Trim())
  $b64 = $null; $key = $null; $ecdsa = $null
  try {
    $key = [System.Security.Cryptography.CngKey]::Import($pkcs8, [System.Security.Cryptography.CngKeyBlobFormat]::Pkcs8PrivateBlob)
    # BCRYPT_ECCPUBLIC_BLOB: dwMagic, cbKey (4 bytes each), then X and Y, cbKey bytes each, big-endian.
    $blob = $key.Export([System.Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
    if ($blob.Length -ne 72) { throw 'the key is not P-256; nothing was signed' }
    $derived = ([BitConverter]::ToString($blob, 8, 64) -replace '-', '').ToLowerInvariant()
    if ($derived -ne $PublicKeyHex) { throw "the key behind $KeyRef is not FinalTools' release key; nothing was signed" }
    $ecdsa = New-Object System.Security.Cryptography.ECDsaCng($key)
    $ecdsa.HashAlgorithm = [System.Security.Cryptography.CngAlgorithm]::Sha256
    $signature = $ecdsa.SignData($bytes)
    if ($signature.Length -ne 64 -or -not $ecdsa.VerifyData($bytes, $signature)) { throw 'the signature did not verify with its own key' }
    return [Convert]::ToBase64String($signature)
  } finally {
    [Array]::Clear($pkcs8, 0, $pkcs8.Length)
    if ($ecdsa) { $ecdsa.Dispose() }
    if ($key) { $key.Dispose() }
  }
}

# A folder of its own for each run, so that nothing from before is taken for new.
$work = Join-Path $root "dist\publish-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
New-Item -ItemType Directory -Force "$work\built", "$work\released" | Out-Null

$main = (Invoke-Checked 'asking for main' { gh api "repos/$Repo/commits/main" --jq .sha }).Trim()
$build = Invoke-Checked "asking for CI's runs" { gh run list -R $Repo --workflow $Workflow --branch main --commit $main --status success --limit 1 --json databaseId --jq '.[0].databaseId' }
if (-not $build) { throw "CI has not finished well for main ($main) yet" }
Invoke-Checked "fetching the packages of run $build" { gh run download $build -R $Repo -n packages -D "$work\built" }
Write-Host "main is $main, built by run $build"
$released = @(Invoke-Checked 'asking for the releases' { gh release list -R $Repo --limit 1000 --json tagName --jq '.[].tagName' })

foreach ($zip in Get-ChildItem "$work\built" -Filter *.zip) {
  Assert-Built $zip.FullName
  $plugin = Read-Manifest $zip.FullName
  $tag = "$($plugin.id)-v$($plugin.version)"
  if ($released -contains $tag) {
    Write-Host "$tag is released already; that package stays"
  } elseif ($Packages) {
    $notes = "$work\$tag.md"
    [IO.File]::WriteAllText($notes, "$($plugin.description)`n")
    Invoke-Checked "releasing $tag" { gh release create $tag $zip.FullName -R $Repo --target $main --title "$($plugin.name) $($plugin.version)" --notes-file $notes --latest=false } | Write-Host
  } else {
    if ($Index) { throw "$tag is not released yet; run with -Packages first" }
    Write-Host "$tag would be released"
    continue
  }
  if ($Index) {
    Invoke-Checked "fetching $tag" { gh release download $tag -R $Repo -p $zip.Name -D "$work\released" }
    Assert-Built "$work\released\$($zip.Name)"
  }
}

if ($Index) {
  $json = "$work\index.json"
  $zips = @(Get-ChildItem "$work\released" -Filter *.zip | ForEach-Object { $_.FullName })
  Push-Location $root
  try { Invoke-Checked 'making the index' { cargo run --locked -q -p ft-store -- index --out $json $zips } | Write-Host } finally { Pop-Location }
  if ($SkipSign) { Write-Host "not signed: $json"; return }
  [IO.File]::WriteAllText("$json.sig", "$(Get-Signature ([IO.File]::ReadAllBytes($json)))`n")
  Invoke-Checked 'uploading the index' { gh release upload $IndexTag $json "$json.sig" -R $Repo --clobber }
  Write-Host 'the store has the new index'
}
