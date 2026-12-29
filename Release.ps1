<#
  Publishes a new version of Personal Installer to GitHub.

    .\Release.ps1 -Version 1.0.1 -Notes "What changed"

  1. Sets the version in Cargo.toml and builds the release exe.
  2. Zips "Personal Installer\" = PersonalInstaller.exe + OBS Mic Filter\.
  3. Writes latest.json (version, zip URL, sha256) - the file the app reads
     to find updates (no GitHub API, so no rate limit).
  4. Commits, tags vX.Y.Z, pushes, and creates the GitHub release with the
     zip and latest.json attached.
#>
param(
    [Parameter(Mandatory)][string]$Version,
    [string]$Notes = ''
)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$Repo = 'hungry-detective/personal-installer'
$Version = $Version.TrimStart('v')
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must look like 1.2.3" }
$Tag = "v$Version"

if (git tag --list $Tag) { throw "Tag $Tag already exists. Pick a higher version." }

# 1. Version + build
$toml = Get-Content Cargo.toml -Raw
$toml = [regex]::Replace($toml, '(?m)^version = "[^"]*"', "version = `"$Version`"", 1)
[IO.File]::WriteAllText("$PWD\Cargo.toml", $toml)
cargo build --release
if ($LASTEXITCODE) { throw 'Build failed' }

# 2. Package
$dist = Join-Path $PWD 'dist'
# Staged under target\: dist\Personal Installer may be a copy in use, with its
# own settings, so it is never deleted.
$pack = Join-Path $PWD 'target\package'
$stage = Join-Path $pack 'Personal Installer'
if (Test-Path $pack) { Remove-Item $pack -Recurse -Force }
New-Item -ItemType Directory $stage, $dist -Force | Out-Null
Copy-Item 'target\release\PersonalInstaller.exe' $stage
robocopy 'OBS Mic Filter' (Join-Path $stage 'OBS Mic Filter') /E /XD .git archive /XF .gitignore *.log /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw 'Copying OBS Mic Filter failed' }
$zipName = "PersonalInstaller-$Version.zip"
$zip = Join-Path $dist $zipName
# tar writes forward slashes (Compress-Archive on PowerShell 5 does not).
& (Join-Path $env:SystemRoot 'System32\tar.exe') -a -c -f $zip -C $pack 'Personal Installer'
if ($LASTEXITCODE) { throw 'Zipping failed' }
$sha = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()

# 3. latest.json (in the release and in the repo, for the raw/jsDelivr mirrors)
$latest = [ordered]@{
    version = $Version
    url     = "https://github.com/$Repo/releases/download/$Tag/$zipName"
    sha256  = $sha
    notes   = $Notes
} | ConvertTo-Json
[IO.File]::WriteAllText("$PWD\latest.json", $latest + "`n")
Copy-Item latest.json $dist

# 4. Commit, tag, push, release
git add -A
git commit -m "Release $Tag" | Out-Null
if ($LASTEXITCODE) { throw 'git commit failed' }
git tag $Tag
git push origin HEAD:main
if ($LASTEXITCODE) { throw 'git push failed' }
git push origin $Tag
if ($LASTEXITCODE) { throw 'Pushing the tag failed' }
$title = "Personal Installer $Version"
$body = if ($Notes) { $Notes } else { "Personal Installer $Version" }
gh release create $Tag $zip (Join-Path $dist 'latest.json') --repo $Repo --title $title --notes $body
if ($LASTEXITCODE) { throw 'gh release create failed' }
Write-Host "Released $Tag  ($zipName, sha256 $sha)" -ForegroundColor Green
