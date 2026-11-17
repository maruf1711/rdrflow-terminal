# Builds the app with the toolchain kept inside this folder.
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$t = Join-Path $here ".toolchain"
$env:CARGO_HOME = "$t\cargo"
$env:RUSTUP_HOME = "$t\rustup"
$env:PATH = "$t\cargo\bin;$t\mingw\mingw64\bin;$t\rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;$env:PATH"
Set-Location $here
cargo build @args
