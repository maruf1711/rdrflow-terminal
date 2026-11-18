# Check, test, build or screenshot rdrflow-terminal with the toolchain vendored in app/.toolchain.
#   dev.ps1 check                      fast compile check (safe while the app is open)
#   dev.ps1 test  [cargo test args]    unit tests
#   dev.ps1 build                      release build (refuses while the app is open)
#   dev.ps1 shot  [png] [app switches] build a preview copy and save a screenshot
#   dev.ps1 lint  [clippy args]        clippy warnings
#   dev.ps1 fmt   [apply]              list files rustfmt would change; "apply" rewrites them
param(
    [Parameter(Position = 0)]
    [ValidateSet('check', 'test', 'build', 'shot', 'lint', 'fmt')]
    [string]$Action = 'check',
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$Rest
)

# No $ErrorActionPreference = 'Stop' here: cargo prints progress on stderr, and Windows PowerShell
# would turn those lines into fatal errors whenever the caller redirects output.
$app = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..\app') -ErrorAction Stop).Path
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
    'lint' {
        & cargo clippy --bin rdrflow-terminal @Rest
    }
    'fmt' {
        # Check-only unless asked: a first "apply" reformats every file that was never formatted.
        if ($Rest -and $Rest[0] -eq 'apply') { & cargo fmt } else { & cargo fmt -- --check -l }
    }
    'shot' {
        $png = 'shots\now.png'
        if ($Rest -and $Rest[0] -like '*.png') {
            $png, $Rest = $Rest
        }
        & cargo build --release --bin rdrflow-terminal --target-dir $preview
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $png) | Out-Null
        # The app is a windowed program: "&" would return before it has drawn anything, so wait
        # for it and judge by the file, not by the exit code.
        $before = if (Test-Path $png) { (Get-Item $png).LastWriteTimeUtc } else { [datetime]::MinValue }
        $shotArgs = @('--fresh') + $Rest + @('--screenshot', $png) | ForEach-Object { if ($_ -match '\s') { "`"$_`"" } else { $_ } }
        $p = Start-Process -FilePath "$app\$preview\release\rdrflow-terminal.exe" -ArgumentList $shotArgs -WorkingDirectory $app -PassThru
        if (-not $p.WaitForExit(90000)) { $p.Kill(); Write-Host 'The app did not finish within 90 s; stopped it.'; exit 4 }
        if ((Test-Path $png) -and (Get-Item $png).LastWriteTimeUtc -gt $before) {
            Write-Host "Screenshot saved: $png"
            exit 0
        }
        Write-Host "No screenshot was written to $png (app exit code $($p.ExitCode))."
        exit 5
    }
}
exit $LASTEXITCODE
