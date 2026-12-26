# Publishes the packages that crates.io does not have in this version yet. For release.yml: it needs
# CARGO_REGISTRY_TOKEN, and a published version cannot be deleted.
$ErrorActionPreference = 'Stop'

function Get-Missing {
    foreach ($package in (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages) {
        $url = "https://crates.io/api/v1/crates/$($package.name)/$($package.version)"
        $status = (Invoke-WebRequest $url -UserAgent 'lil-rusty-screen release' -SkipHttpErrorCheck).StatusCode
        if ($status -eq 404) { $package.name }
        elseif ($status -ne 200) { throw "crates.io answered $status about $($package.name)" }
    }
}

if (-not $env:CARGO_REGISTRY_TOKEN) { throw 'The environment crates-io has no secret CARGO_REGISTRY_TOKEN' }

# crates.io takes five new packages at once, and then one in ten minutes.
for ($try = 1; $missing = @(Get-Missing); $try++) {
    Write-Output "To publish: $($missing -join ', ')"
    $packages = $missing | ForEach-Object { '--package', $_ }
    # release.yml has already built the packages, in a job without the token.
    cargo publish @packages --locked --no-verify 2>&1 | ForEach-Object { "$_" } | Tee-Object -Variable log
    if ($LASTEXITCODE -eq 0) { break }
    if ($try -eq 6 -or "$log" -notmatch '429|too many') { throw 'cargo publish failed' }
    Write-Output 'Too many new packages for now. The next try is in ten minutes.'
    Start-Sleep -Seconds 610
}
Write-Output 'crates.io has every package.'
