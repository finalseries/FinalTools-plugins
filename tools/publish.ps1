# Publishes what CI built from main (docs/store.md). Run by the owner, or for the owner: it needs a gh login that may write
# releases and, for -Index, a 1Password sign-in that may read the signing key.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1            what main's build holds; changes nothing
#   powershell ... tools\publish.ps1 -Packages                                       a Release for each package without one
#   powershell ... tools\publish.ps1 -Index [-SkipSign]                              the store's index of those Releases
#   powershell ... tools\publish.ps1 -Index -Op <program> -KeyRef <op://...>         the key read by another 1Password sign-in
#
# No package from this machine is taken. Each comes from CI's run for main's newest commit or, when its version was
# released before, from that Release; and GitHub must have signed that this repository's workflow built it from main.
#
# What the store's pages say and their screenshots (plugins/<id>/store) come from that same commit, not from the files here.
#
# The private key is read with one `op read`; it is never written to disk or printed. The public key it derives is compared
# with FinalTools' own before anything is signed. -SkipSign makes the index and stops: nothing is signed or uploaded.
[CmdletBinding()]
param(
  [switch]$Packages,
  [switch]$Index,
  [switch]$SkipSign,
  # What runs `op`, and the reference to the private half of the key FinalTools' releases are signed with.
  [string]$Op = 'op',
  [string]$KeyRef = 'op://Private/FinalTools release signing key/private_key_pkcs8'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Repo = 'finalseries/FinalTools-plugins'
$Workflow = 'ci.yml'
$IndexTag = 'store-index'
# The public half of that key, as FinalTools has it (crates/ft-update-core/src/key.rs).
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

# plugin.json as the package has it. The icon it names, if any, is written into $folder under its name: the index points at
# it beside the package.
function Read-Package([string]$zip, [string]$folder) {
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
  try {
    $reader = New-Object System.IO.StreamReader($archive.GetEntry('plugin.json').Open(), [System.Text.Encoding]::UTF8)
    try { $plugin = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
    $icon = $null
    if ($plugin.PSObject.Properties['icon'] -and $plugin.icon) {
      if ($plugin.icon -notmatch '^[A-Za-z0-9_-][A-Za-z0-9._-]*$') { throw "$zip names the icon '$($plugin.icon)', which is no file name" }
      $entry = $archive.GetEntry($plugin.icon)
      if (-not $entry) { throw "$zip has no $($plugin.icon), the icon it names" }
      New-Item -ItemType Directory -Force $folder | Out-Null
      $icon = Join-Path $folder $plugin.icon
      [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $icon, $true)
    }
    return [pscustomobject]@{ Id = $plugin.id; Name = $plugin.name; Version = $plugin.version; Description = "$(if ($plugin.PSObject.Properties['description']) { $plugin.description })"; Icon = $icon }
  } finally { $archive.Dispose() }
}

# Every Release, drafts too, by tag. A query that fails stops the script; it is not taken for "none".
function Get-Releases {
  $all = @{}
  foreach ($line in @(Invoke-Checked 'asking for the releases' { gh api --paginate "repos/$Repo/releases?per_page=100" --jq '.[] | {tag: .tag_name, draft: .draft, assets: [.assets[].name]}' })) {
    $release = $line | ConvertFrom-Json
    if ($all.ContainsKey($release.tag) -and $all[$release.tag].draft -ne $release.draft) { $release.draft = $true }
    $all[$release.tag] = $release
  }
  return $all
}

function Assert-Same([string]$one, [string]$other, [string]$what) {
  if ((Get-FileHash -Algorithm SHA256 $one).Hash -ne (Get-FileHash -Algorithm SHA256 $other).Hash) { throw $what }
}

# Puts index.json and its signature in the store's Release and looks whether they arrived. FinalTools takes the two only
# together, so when anything fails the pair from before goes back.
function Publish-Index([string]$json, [string]$work) {
  $names = @('index.json', 'index.json.sig')
  $release = (Get-Releases)[$IndexTag]
  if (-not $release -or $release.draft) { throw "there is no published Release $IndexTag to put the index in" }
  $there = @($names | Where-Object { $release.assets -contains $_ })
  foreach ($name in $there) { Invoke-Checked "keeping the $name from before" { gh release download $IndexTag -R $Repo -p $name -D "$work\before" } | Out-Null }
  try {
    Invoke-Checked 'uploading the index' { gh release upload $IndexTag $json "$json.sig" -R $Repo --clobber } | Out-Null
    foreach ($name in $names) {
      Invoke-Checked "looking at the new $name" { gh release download $IndexTag -R $Repo -p $name -D "$work\after" } | Out-Null
      Assert-Same "$work\after\$name" (Join-Path (Split-Path -Parent $json) $name) "the $name in the store is not the one that was uploaded"
    }
  } catch {
    $why = $_
    if ($there.Count -ne 2) { throw "$why; there was no whole index before, so the store may have half of one now: run -Index again" }
    try {
      Invoke-Checked 'putting the index from before back' { gh release upload $IndexTag "$work\before\index.json" "$work\before\index.json.sig" -R $Repo --clobber } | Out-Null
    } catch { throw "$why; and $_. The store may have half an index now. The one from before is in $work\before: upload both files to $IndexTag, or run -Index again" }
    throw "$why; the store has the index from before again"
  }
}

# Puts the screenshots the index names in the store's Release, before the index does. Their names hold their hashes, so
# those there already stay, and nothing the index from before names is replaced.
function Publish-Images([string]$folder, [string]$work) {
  $there = (Get-Releases)[$IndexTag]
  if (-not $there -or $there.draft) { throw "there is no published Release $IndexTag to put the screenshots in" }
  foreach ($image in Get-ChildItem $folder -Filter *.png) {
    if ($there.assets -notcontains $image.Name) {
      Invoke-Checked "uploading $($image.Name)" { gh release upload $IndexTag $image.FullName -R $Repo } | Out-Null
    }
    Invoke-Checked "looking at $($image.Name)" { gh release download $IndexTag -R $Repo -p $image.Name -D "$work\shown" } | Out-Null
    Assert-Same $image.FullName "$work\shown\$($image.Name)" "the $($image.Name) in the store is not the one the index names; delete it there and run again"
  }
}

# The 64-byte r||s signature of $bytes, ECDSA P-256 over SHA-256, in base64.
function Get-Signature([byte[]]$bytes) {
  Write-Host '== op read (one call; approve it if 1Password asks)'
  $b64 = Invoke-Checked 'op read' { & $Op read $KeyRef }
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
$released = Get-Releases

foreach ($zip in Get-ChildItem "$work\built" -Filter *.zip) {
  Assert-Built $zip.FullName
  $plugin = Read-Package $zip.FullName "$work\icons\$($zip.BaseName)"
  $tag = "$($plugin.Id)-v$($plugin.Version)"
  if ($released.ContainsKey($tag) -and $released[$tag].draft) { throw "there is a draft Release $tag, left by an upload that failed or made by hand; delete it and run again" }
  if ($released.ContainsKey($tag)) {
    Write-Host "$tag is released already; that package stays"
  } elseif ($Packages) {
    $notes = "$work\$tag.md"
    [IO.File]::WriteAllText($notes, "$($plugin.Description)`n")
    $files = @($zip.FullName, $plugin.Icon | Where-Object { $_ })
    Invoke-Checked "releasing $tag" { gh release create $tag $files -R $Repo --target $main --title "$($plugin.Name) $($plugin.Version)" --notes-file $notes --latest=false } | Write-Host
  } else {
    if ($Index) { throw "$tag is not released yet; run with -Packages first" }
    Write-Host "$tag would be released"
    continue
  }
  if ($Index) {
    Invoke-Checked "fetching $tag" { gh release download $tag -R $Repo -p $zip.Name -D "$work\released" }
    Assert-Built "$work\released\$($zip.Name)"
    # The icon the index will point at, as the released package has it.
    $icon = (Read-Package "$work\released\$($zip.Name)" "$work\released\$tag").Icon
    if ($icon) {
      $name = Split-Path -Leaf $icon
      Invoke-Checked "fetching the icon of $tag" { gh release download $tag -R $Repo -p $name -D "$work\released\$tag\there" }
      Assert-Same $icon "$work\released\$tag\there\$name" "the $name of Release $tag is not the one in its package"
    }
  }
}

if ($Index) {
  $json = "$work\index.json"
  $zips = @(Get-ChildItem "$work\released" -Filter *.zip | ForEach-Object { $_.FullName })
  Push-Location $root
  try {
    Invoke-Checked 'fetching main' { git fetch -q "https://github.com/$Repo.git" $main } | Out-Null
    Invoke-Checked "reading the store's pages of main" { git archive --format=zip -o "$work\pages.zip" $main plugins } | Out-Null
    Expand-Archive "$work\pages.zip" "$work\pages"
    Invoke-Checked 'making the index' { cargo run --locked -q -p ft-store -- index --out $json --store "$work\pages\plugins" --images "$work\images" $zips } | Write-Host
  } finally { Pop-Location }
  if ($SkipSign) { Write-Host "not signed: $json"; return }
  [IO.File]::WriteAllText("$json.sig", "$(Get-Signature ([IO.File]::ReadAllBytes($json)))`n")
  Publish-Images "$work\images" $work
  Publish-Index $json $work
  Write-Host 'the store has the new index'
}
