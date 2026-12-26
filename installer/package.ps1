# Makes the installer and the portable zip in target/installer. Needs Inno Setup.

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Split-Path $PSScriptRoot)

$target = 'x86_64-pc-windows-msvc'
$programs = 'lil-rusty-screen-monitor', 'lil-rusty-screen-editor'
$output = Join-Path $PWD 'target/installer'
$metadata = cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -EQ 'lrs-editor').version

# With the C++ runtime inside: a new Windows does not have it. With --target, the flag leaves out
# the programs that only the build runs.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked --target $target -p lil-rusty-screen -p lrs-editor --bin $programs[0] --bin $programs[1]
$built = Join-Path $PWD "target/$target/release"

if (Test-Path $output) { Remove-Item $output -Recurse }
$folder = Join-Path $output 'lil-rusty-screen'
New-Item $folder -ItemType Directory | Out-Null
$programs | ForEach-Object { Copy-Item "$built/$_.exe" $folder }
Copy-Item LICENSE "$folder/LICENSE.txt"
Copy-Item installer/portable.txt $folder
Compress-Archive $folder "$output/lil-rusty-screen-$version-portable.zip"
Remove-Item $folder -Recurse

$roots = $env:ProgramFiles, ${env:ProgramFiles(x86)}, "$env:LOCALAPPDATA/Programs"
$compiler = $roots | ForEach-Object { "$_/Inno Setup 6/ISCC.exe", "$_/Inno Setup 7/ISCC.exe" } |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $compiler) { throw 'Install Inno Setup: winget install JRSoftware.InnoSetup' }
& $compiler /Qp "/DVersion=$version" "/DPrograms=$built" "/DOutput=$output" installer/setup.iss
Get-ChildItem $output | Select-Object Name, Length
