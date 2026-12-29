# Optional manual installation. BlackPearl can install the same files directly.
param([string]$Destination)
$ErrorActionPreference = 'Stop'
if (!$Destination) { $Destination = $env:BLACKPEARL_PLUGINS }
if (!$Destination) { $Destination = $env:WATCHROOM_PLUGINS }
if (!$Destination) {
    if ($env:OS -eq 'Windows_NT') {
        $profileRoot = Join-Path $env:LOCALAPPDATA 'BlackPearl'
        $legacy = Join-Path $env:LOCALAPPDATA 'Watchroom'
        if (!(Test-Path (Join-Path $profileRoot 'library.db')) -and (Test-Path (Join-Path $legacy 'library.db'))) {
            $profileRoot = $legacy
        }
    } else {
        $data = if ($env:XDG_DATA_HOME) { $env:XDG_DATA_HOME } else { Join-Path $HOME '.local/share' }
        $profileRoot = Join-Path $data 'BlackPearl'
    }
    $Destination = Join-Path $profileRoot 'plugins'
}
$source = Join-Path $PSScriptRoot 'plugins'
foreach ($folder in @('sparrow-runtime', 'sparrow-subsplease', 'sparrow-eztv', 'sparrow-tokyotoshokan', 'sparrow-therarbg')) {
    $target = Join-Path $Destination $folder
    New-Item -ItemType Directory -Force -Path $target | Out-Null
    $files = if ($folder -eq 'sparrow-runtime') {
        'settings.schema.json', 'settings.example.json', 'sparrow', 'sparrow.exe'
    } else { 'plugin.json' }
    foreach ($file in $files) {
        Copy-Item -LiteralPath (Join-Path (Join-Path $source $folder) $file) -Destination (Join-Path $target $file) -Force
    }
    if ($folder -eq 'sparrow-runtime' -and $env:OS -ne 'Windows_NT') {
        chmod u+x -- (Join-Path $target 'sparrow')
        if ($LASTEXITCODE) { throw 'Could not mark the Sparrow runtime executable.' }
    }
}
Write-Output "Installed SubsPlease, EZTV, TokyoToshokan and TheRARBG in $Destination"
