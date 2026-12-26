# Releases the version that main has now, by its tag. For the first release, and if the one
# after a merged `just bump` failed before it had a tag.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)

git fetch --quiet --tags origin main
$manifest = (git show origin/main:Cargo.toml) -join "`n"
if ($manifest -notmatch '(?m)^version = "(\d+\.\d+\.\d+)"') { throw 'Cargo.toml on main has no version' }
$tag = "v$($Matches[1])"
if (git ls-remote --tags origin "refs/tags/$tag") { throw "$tag is already released. For a new version, run: just bump patch" }

git push origin "origin/main^{commit}:refs/tags/$tag"
Write-Output "$tag is being built: https://github.com/LilConsul/lil-rusty-screen/actions/workflows/release.yml"
