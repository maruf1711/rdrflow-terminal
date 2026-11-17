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
. (Join-Path $app 'toolchain-env.ps1')
Set-Location $app

# While the app is open its release exe is locked; target\preview is a separate copy.
$preview = 'target\preview'
function Test-AppOpen { [bool](Get-Process -Name 'rdrflow-terminal' -ErrorAction SilentlyContinue) }

switch ($Action) {
    'check' {
        & cargo check --bin rdrflow-terminal @Rest
    }
    'test' {
        $dir = @()
        if (Test-AppOpen) {
            Write-Host 'App is open: testing in target\preview.'
            $dir = '--target-dir', $preview
        }
        & cargo test --release --bin rdrflow-terminal @dir @Rest
    }
    'build' {
        if (Test-AppOpen) {
            Write-Host 'rdrflow-terminal is open, so its exe is locked. Close the app, then build again.'
            exit 3
        }
        & cargo build --release @Rest
    }
    'shot' {
        $png = 'shots\now.png'
        if ($Rest -and $Rest[0] -like '*.png') {
            $png, $Rest = $Rest
        }
        & cargo build --release --bin rdrflow-terminal --target-dir $preview
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $png) | Out-Null
        & "$app\$preview\release\rdrflow-terminal.exe" --fresh @Rest --screenshot $png
        if ($LASTEXITCODE -eq 0) { Write-Host "Screenshot saved: $png" }
    }
}
exit $LASTEXITCODE
