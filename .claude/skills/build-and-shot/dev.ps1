# Check, test, build or screenshot rdrflow-terminal with the toolchain vendored in app/.toolchain.
#   dev.ps1 check                      fast compile check (safe while the app is open)
#   dev.ps1 test  [cargo test args]    unit tests
#   dev.ps1 build                      release build (refuses while the app is open)
#   dev.ps1 shot  [png] [app switches] build a preview copy and save a screenshot
param(
    [Parameter(Position = 0)]
    [ValidateSet('check', 'test', 'build', 'shot')]
    [string]$Action = 'check',
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Rest
)

$ErrorActionPreference = 'Stop'
$app = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..\app')).Path
$t = Join-Path $app '.toolchain'
if (-not (Test-Path "$t\cargo\bin\cargo.exe")) { Write-Error "Toolchain not found in $t"; exit 2 }

$env:CARGO_HOME = "$t\cargo"
$env:RUSTUP_HOME = "$t\rustup"
$env:PATH = "$t\cargo\bin;$t\mingw\mingw64\bin;$t\rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;$env:PATH"
Set-Location $app

if ($null -eq $Rest) { $Rest = @() }
$running = [bool](Get-Process -Name 'rdrflow-terminal' -ErrorAction SilentlyContinue)
$preview = 'target\preview'

switch ($Action) {
    'check' {
        & cargo check --bin rdrflow-terminal @Rest
        exit $LASTEXITCODE
    }
    'test' {
        # While the app is open its exe is locked, so test in the preview folder instead.
        if ($running) {
            Write-Host 'App is open: testing in target\preview.'
            & cargo test --release --bin rdrflow-terminal --target-dir $preview @Rest
        } else {
            & cargo test --release --bin rdrflow-terminal @Rest
        }
        exit $LASTEXITCODE
    }
    'build' {
        if ($running) {
            Write-Host 'rdrflow-terminal is open, so its exe is locked. Close the app, then build again.'
            exit 3
        }
        & cargo build --release @Rest
        exit $LASTEXITCODE
    }
    'shot' {
        $png = 'shots\now.png'
        if ($Rest.Count -gt 0 -and $Rest[0] -like '*.png') {
            $png = $Rest[0]
            $Rest = @($Rest | Select-Object -Skip 1)
        }
        & cargo build --release --bin rdrflow-terminal --target-dir $preview
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        $dir = Split-Path -Parent $png
        if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir | Out-Null }
        & "$app\$preview\release\rdrflow-terminal.exe" --fresh @Rest --screenshot $png
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        Write-Host "Screenshot saved: $png"
    }
}
