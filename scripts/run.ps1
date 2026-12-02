$ErrorActionPreference = 'Stop'

$repoDirectory = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $repoDirectory
try {
    & cargo run --locked -p novel-translate -- @args
    $appExitCode = $LASTEXITCODE
}
finally {
    Pop-Location
}
exit $appExitCode
