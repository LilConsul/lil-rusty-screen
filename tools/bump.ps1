# Opens a pull request with a new version. Merging it releases that version (release.yml).
# Works in a folder of its own, so the files and the branch here stay as they are.
param([Parameter(Mandatory)][string]$Version, [switch]$DryRun)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)

git fetch --quiet --tags origin main
$pattern = '(?m)^version = "(\d+)\.(\d+)\.(\d+)"'
$manifest = (git show origin/main:Cargo.toml) -join "`n"
if ($manifest -notmatch $pattern) { throw 'Cargo.toml on main has no version' }
$old = [version]"$($Matches[1]).$($Matches[2]).$($Matches[3])"
$new = switch -Regex ($Version) {
    '^major$' { [version]"$($old.Major + 1).0.0" }
    '^minor$' { [version]"$($old.Major).$($old.Minor + 1).0" }
    '^patch$' { [version]"$($old.Major).$($old.Minor).$($old.Build + 1)" }
    '^\d+\.\d+\.\d+$' { [version]$Version }
    default { throw "Not a version: $Version. Use major, minor, patch or a number such as 0.2.0" }
}
if ($new -le $old) { throw "main already has $old. To release that one, run: just release" }
if (-not (git tag --list "v$old")) { Write-Warning "$old was never released" }

$branch = "release/$new"
$title = "chore: release $new"
$folder = Join-Path ([IO.Path]::GetTempPath()) "lil-rusty-screen-$new-$PID"
git worktree add --quiet --detach $folder origin/main
try {
    Push-Location $folder
    $text = [regex]::new($pattern).Replace((Get-Content Cargo.toml -Raw), "version = `"$new`"", 1)
    # Our own crates need each other in exactly this version.
    $text = $text.Replace("version = `"=$old`"", "version = `"=$new`"")
    Set-Content Cargo.toml $text -NoNewline
    cargo update --workspace --quiet
    git --no-pager diff --stat
    if ($DryRun) { return }
    # Without the hooks: they would build everything again here, and CI checks the pull request.
    git commit --quiet --no-verify -m $title -- Cargo.toml Cargo.lock
    git push --quiet origin "HEAD:refs/heads/$branch"
    $body = "Version $old becomes $new.`n`nMerging this builds the installer and the portable zip and publishes the release on GitHub and crates.io."
    gh pr create --base main --head $branch --title $title --body $body
}
finally {
    Pop-Location
    git worktree remove --force $folder
}
