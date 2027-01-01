# Publishes what CI built from main (docs/store.md). Run by the owner, or for the owner: it needs a gh login that may write
# releases and, for -Index, a 1Password sign-in that may read the signing key.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1            what main's build holds; changes nothing
#   powershell ... tools\publish.ps1 -Start                                          a CI run of main's own for this release
#   powershell ... tools\publish.ps1 -Run <id> [-Packages | -Index ...]              take that run's packages, not main's newest
#   powershell ... tools\publish.ps1 -Run <id> -Keep <plug-in>[,<plug-in>] [...]     those stay as the store has them
#   powershell ... tools\publish.ps1 -Packages                                       a Release for each package without one
#   powershell ... tools\publish.ps1 -Index [-SkipSign]                              the store's index of those Releases
#   powershell ... tools\publish.ps1 -Index -Op <program> -KeyRef <op://...>         the key read by another 1Password sign-in
#
# No package from this machine is taken. Each comes from CI's run for main's newest commit or, when its version was
# released before, from that Release; and GitHub must have signed that this repository's workflow built it from main.
#
# A merge into main cancels the CI run of the commit before it (ci.yml's concurrency group), so a release that waits for
# main's newest run starts over with every merge. -Start starts a run of the release's own instead: a workflow_dispatch
# run of main is in a concurrency group of its own, which no merge cancels. -Run <id> then publishes from that run after
# looking that it is this repository's ci.yml, of main, finished well, and that its commit is main or one main holds; the
# store's pages, screenshots, and the Releases' target are that commit's, and GitHub's signature must name that commit.
# A run older than the store would take a plug-in's version back, or a plug-in out: -Run stops before that.
#
# What main holds of a plug-in may not be for people yet while another one is to be released. -Keep leaves it as the store
# has it: its new version gets no Release, and the index keeps the package, the page and the screenshots of the one before,
# from the commit GitHub signed that package for. Give it with each of the steps.
#
# What the store's pages say and their screenshots (plugins/<id>/store), and what its first page has besides them (store/),
# come from that same commit, not from the files here.
#
# The private key is read with one `op read`; it is never written to disk or printed. The public key it derives is compared
# with FinalTools' own before anything is signed. -SkipSign makes the index and stops: nothing is signed or uploaded.
[CmdletBinding()]
param(
  [switch]$Packages,
  [switch]$Index,
  [switch]$SkipSign,
  # The CI run whose packages are published, in place of the run for main's newest commit.
  [long]$Run = 0,
  # The plug-ins that stay as the store has them, by id, with commas between.
  [string]$Keep = '',
  # Starts that run on main and prints its id. The push run of the same commit, if it is still going, is cancelled: the
  # new run builds the same thing, and the two together would take more machines than the organization has at once.
  [switch]$Start,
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

# Stops unless GitHub signed that the workflow built exactly this file from main, on a machine of GitHub's; and, when
# $commit is given, from that commit.
function Assert-Built([string]$zip, [string]$commit = '') {
  $from = @()
  if ($commit) { $from = @('--source-digest', $commit) }
  Invoke-Checked "checking that CI built $(Split-Path -Leaf $zip)" {
    gh attestation verify $zip --repo $Repo --signer-workflow "$Repo/.github/workflows/$Workflow" --source-ref refs/heads/main --deny-self-hosted-runners @from
  } | Out-Null
}

# A CI run, as GitHub describes it.
function Get-Run([long]$id) {
  $json = Invoke-Checked "asking for run $id" { gh api "repos/$Repo/actions/runs/$id" --jq '{repo: .repository.full_name, head_repo: .head_repository.full_name, path: .path, branch: .head_branch, event: .event, status: .status, conclusion: .conclusion, sha: .head_sha}' }
  return ($json -join '') | ConvertFrom-Json
}

# Stops unless the run is one whose packages may be published: this repository's ci.yml, of main, triggered by a push or
# by hand, finished well, and of a commit that is main or that main holds. $main is main's newest commit.
function Assert-Run([long]$id, [object]$run, [string]$main) {
  $wrong = @()
  if ($run.repo -ne $Repo -or $run.head_repo -ne $Repo) { $wrong += "it is of $($run.head_repo), not $Repo" }
  if ($run.path -ne ".github/workflows/$Workflow") { $wrong += "it is of $($run.path), not .github/workflows/$Workflow" }
  if ($run.branch -ne 'main') { $wrong += "it is of $($run.branch), not main" }
  if ($run.event -notin @('push', 'workflow_dispatch')) { $wrong += "it was triggered by $($run.event), not by a push or by hand" }
  if ($run.status -ne 'completed' -or $run.conclusion -ne 'success') { $wrong += "it is $($run.status), $($run.conclusion); not completed, success" }
  if ($wrong.Count -eq 0 -and $run.sha -ne $main) {
    $where = (Invoke-Checked "asking whether main holds $($run.sha)" { gh api "repos/$Repo/compare/$($run.sha)...main" --jq .status }).Trim()
    if ($where -ne 'ahead') { $wrong += "main ($main) does not hold its commit $($run.sha) ($where)" }
  }
  if ($wrong.Count) { throw "run $id is not one to publish from: $($wrong -join '; ')" }
}

# The store's index as it is now.
function Get-Store([string]$work) {
  Invoke-Checked "fetching the store's index" { gh release download $IndexTag -R $Repo -p index.json -D "$work\store" } | Out-Null
  return [IO.File]::ReadAllText("$work\store\index.json") | ConvertFrom-Json
}

# Stops when publishing these packages would take any plug-in in the store's index back to an older version, or out of it.
function Assert-NoStepBack([object[]]$packages, [object]$store) {
  $built = @{}
  foreach ($package in $packages) { $built[$package.Id] = $package.Version }
  $back = @()
  foreach ($listed in $store.plugins) {
    if (-not $built.ContainsKey($listed.id)) { $back += "$($listed.id) $($listed.version) is in the store, and the run has no package of it" }
    elseif ([version]$built[$listed.id] -lt [version]$listed.version) { $back += "$($listed.id) would go from $($listed.version) back to $($built[$listed.id])" }
  }
  if ($back.Count) { throw "run $Run is older than the store: $($back -join '; '). Take a newer run" }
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

# The newest CI runs of main that $filter (gh run list's flags) lets through.
function Get-Runs([string]$what, [string[]]$filter) {
  $json = Invoke-Checked $what { gh run list -R $Repo --workflow $Workflow --branch main --limit 10 --json databaseId,headSha,status,createdAt @filter }
  # Windows PowerShell's ConvertFrom-Json gives the list whole, as one object; PowerShell 7's gives its items, and
  # nothing for an empty list, which @() would hold as one $null.
  $runs = ($json -join '') | ConvertFrom-Json
  if ($null -eq $runs) { return @() }
  return @($runs)
}

# Starts the release's own CI run of main and prints its id, found by who started it and when: there is no guessing that
# "the newest run" is it. Two of these at once cancel each other (one concurrency group), so one going already stops this.
function Start-Run {
  $me = (Invoke-Checked 'asking who is logged in' { gh api user --jq .login }).Trim()
  # gh's own --jq is not used for these: an expression with quotes in it does not reach gh whole from every PowerShell.
  $going = @(Get-Runs 'asking for the release runs' @('--event', 'workflow_dispatch') | Where-Object { $_.status -ne 'completed' } | ForEach-Object { "$($_.databaseId) ($($_.headSha.Substring(0, 8)), $($_.status))" })
  if ($going.Count) { throw "a release run is going already: $($going -join ', '). Starting another would cancel it: wait for it, and publish with -Run" }
  # Compared as points in time: PowerShell 7 reads createdAt as a DateTime, Windows PowerShell leaves it a string.
  $since = [DateTimeOffset]::UtcNow.AddSeconds(-5)
  Invoke-Checked 'starting the run' { gh workflow run $Workflow -R $Repo --ref main } | Out-Null
  $mine = @()
  for ($i = 0; $i -lt 30 -and $mine.Count -eq 0; $i++) {
    Start-Sleep -Seconds 3
    $mine = @(Get-Runs 'looking for the run' @('--event', 'workflow_dispatch', '--user', $me) | Where-Object { [DateTimeOffset]$_.createdAt -ge $since })
  }
  if ($mine.Count -eq 0) { throw "the run did not appear in 90 s: look at https://github.com/$Repo/actions/workflows/$Workflow" }
  if ($mine.Count -gt 1) { throw "$($mine.Count) release runs were started at once ($(($mine | ForEach-Object { $_.databaseId }) -join ', ')); all but the newest will be cancelled. Take the newest once it has finished, with -Run" }
  $id = $mine[0].databaseId
  $sha = $mine[0].headSha
  $subject = @(Invoke-Checked "asking for commit $sha" { gh api "repos/$Repo/commits/$sha" --jq .commit.message })[0]
  Write-Host "release run $id builds $sha ($subject)"
  $main = (Invoke-Checked 'asking for main' { gh api "repos/$Repo/commits/main" --jq .sha }).Trim()
  if ($sha -ne $main) { Write-Host "main is $main already; the run builds the commit before that merge" }
  foreach ($push in @(Get-Runs 'asking for the push runs of that commit' @('--event', 'push', '--commit', $sha) | Where-Object { $_.status -ne 'completed' } | ForEach-Object { $_.databaseId })) {
    Invoke-Checked "cancelling push run $push" { gh run cancel $push -R $Repo } | Out-Null
    Write-Host "cancelled push run $push of the same commit; the release run builds it"
  }
  Write-Host 'when it has finished well:'
  Write-Host "  gh run watch $id -R $Repo --exit-status"
  Write-Host "  powershell -NoProfile -ExecutionPolicy Bypass -File tools\publish.ps1 -Run $id [-Packages | -Index ...]"
}

if ($Start) {
  if ($Run -or $Packages -or $Index -or $Keep) { throw '-Start only starts the run; publish from it with -Run <id> once it has finished' }
  Start-Run
  return
}

# A folder of its own for each run, so that nothing from before is taken for new.
$work = Join-Path $root "dist\publish-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
New-Item -ItemType Directory -Force "$work\built", "$work\released" | Out-Null

$main = (Invoke-Checked 'asking for main' { gh api "repos/$Repo/commits/main" --jq .sha }).Trim()
if ($Run) {
  $build = $Run
} else {
  $build = Invoke-Checked "asking for CI's runs" { gh run list -R $Repo --workflow $Workflow --branch main --commit $main --status success --limit 1 --json databaseId --jq '.[0].databaseId' }
  if (-not $build) { throw "CI has not finished well for main ($main) yet" }
}
$chosen = Get-Run $build
Assert-Run $build $chosen $main
# The commit everything comes from: the packages, the Releases' target, the store's pages and screenshots.
$commit = $chosen.sha
Invoke-Checked "fetching the packages of run $build" { gh run download $build -R $Repo -n packages -D "$work\built" }
if ($commit -eq $main) { Write-Host "main is $main, built by run $build" } else { Write-Host "run $build built $commit, which main ($main) holds" }
$released = Get-Releases

$taken = @()
foreach ($zip in Get-ChildItem "$work\built" -Filter *.zip) {
  Assert-Built $zip.FullName $commit
  $plugin = Read-Package $zip.FullName "$work\icons\$($zip.BaseName)"
  $taken += [pscustomobject]@{ Zip = $zip; File = $zip.Name; Kept = $false; Id = $plugin.Id; Name = $plugin.Name; Version = $plugin.Version; Description = $plugin.Description; Icon = $plugin.Icon }
}
$keeps = @($Keep -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
if ($Run -or $keeps.Count) {
  $store = Get-Store $work
  Assert-NoStepBack $taken $store
}
foreach ($id in $keeps) {
  $plugin = $taken | Where-Object { $_.Id -eq $id }
  $listed = $store.plugins | Where-Object { $_.id -eq $id }
  if (-not $plugin -or -not $listed) { throw "-Keep $id`: there is no such plug-in in both the store and the run" }
  # Before anything is released: a Release missing here would stop the loop below halfway.
  $tag = "$($plugin.Id)-v$($listed.version)"
  if (-not $released.ContainsKey($tag) -or $released[$tag].draft) { throw "the store has $tag, and there is no such Release to keep" }
  if ($plugin.Version -ne $listed.version) { Write-Host "$($plugin.Id) $($plugin.Version) is not released; the store keeps $($listed.version)" }
  $plugin.Kept = $true
  $plugin.Version = $listed.version
  $plugin.File = "$($plugin.Id)-$($listed.version).zip"
}

foreach ($plugin in $taken) {
  $zip = $plugin.Zip
  $tag = "$($plugin.Id)-v$($plugin.Version)"
  if ($released.ContainsKey($tag) -and $released[$tag].draft) { throw "there is a draft Release $tag, left by an upload that failed or made by hand; delete it and run again" }
  if ($released.ContainsKey($tag)) {
    Write-Host "$tag is released already; that package stays"
  } elseif ($Packages) {
    $notes = "$work\$tag.md"
    [IO.File]::WriteAllText($notes, "$($plugin.Description)`n")
    $files = @($zip.FullName, $plugin.Icon | Where-Object { $_ })
    Invoke-Checked "releasing $tag" { gh release create $tag $files -R $Repo --target $commit --title "$($plugin.Name) $($plugin.Version)" --notes-file $notes --latest=false } | Write-Host
  } else {
    if ($Index) { throw "$tag is not released yet; run with -Packages first" }
    Write-Host "$tag would be released"
    continue
  }
  if ($Index) {
    Invoke-Checked "fetching $tag" { gh release download $tag -R $Repo -p $plugin.File -D "$work\released" }
    Assert-Built "$work\released\$($plugin.File)"
    # The icon the index will point at, as the released package has it.
    $icon = (Read-Package "$work\released\$($plugin.File)" "$work\released\$tag").Icon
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
    Invoke-Checked "fetching $commit" { git fetch -q "https://github.com/$Repo.git" $commit } | Out-Null
    Invoke-Checked "reading the store's pages of $commit" { git archive --format=zip -o "$work\pages.zip" $commit plugins store } | Out-Null
    Expand-Archive "$work\pages.zip" "$work\pages"
    foreach ($plugin in $taken | Where-Object { $_.Kept }) {
      # The page that belongs to that package: of the commit its Release is for, if that is what it was built from.
      $tag = "$($plugin.Id)-v$($plugin.Version)"
      Invoke-Checked "fetching $tag's commit" { git fetch -q "https://github.com/$Repo.git" "refs/tags/$tag" } | Out-Null
      $before = (Invoke-Checked "reading $tag's commit" { git rev-parse 'FETCH_HEAD^{commit}' }).Trim()
      Assert-Built "$work\released\$($plugin.File)" $before
      Remove-Item -Recurse -Force "$work\pages\plugins\$($plugin.Id)"
      Invoke-Checked "reading the page of $tag" { git archive --format=zip -o "$work\$tag.zip" $before "plugins/$($plugin.Id)" } | Out-Null
      Expand-Archive "$work\$tag.zip" "$work\pages" -Force
    }
    Invoke-Checked 'making the index' { cargo run --locked -q -p ft-store -- index --out $json --store "$work\pages\plugins" --front "$work\pages\store" --images "$work\images" $zips } | Write-Host
  } finally { Pop-Location }
  if ($SkipSign) { Write-Host "not signed: $json"; return }
  [IO.File]::WriteAllText("$json.sig", "$(Get-Signature ([IO.File]::ReadAllBytes($json)))`n")
  Publish-Images "$work\images" $work
  Publish-Index $json $work
  Write-Host 'the store has the new index'
}
