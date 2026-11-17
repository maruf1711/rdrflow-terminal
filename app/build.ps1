# Builds the app with the toolchain kept inside this folder.
. (Join-Path $PSScriptRoot "toolchain-env.ps1")
Set-Location $PSScriptRoot
cargo build @args
