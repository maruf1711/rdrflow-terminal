# Points this PowerShell session at the Rust toolchain kept in app/.toolchain.
# Dot-source it:  . "<app>\toolchain-env.ps1"
$t = Join-Path $PSScriptRoot ".toolchain"
if (-not (Test-Path "$t\cargo\bin\cargo.exe")) { throw "Toolchain not found in $t" }
$env:CARGO_HOME = "$t\cargo"
$env:RUSTUP_HOME = "$t\rustup"
$env:PATH = "$t\cargo\bin;$t\mingw\mingw64\bin;$t\rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;$env:PATH"
