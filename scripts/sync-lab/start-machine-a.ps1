param([string] $Lab = 'T:\temp\leo-sync-test')
. "$PSScriptRoot\common.ps1"

$devPort = 8799
if ([Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners().Port -contains $devPort) {
    throw "Port $devPort is already in use. Leave the running editor open."
}

# Use a private roaming profile. Never change the normal editor's session,
# own settings or sync credentials. Only the child processes see these paths.
$env:APPDATA = Join-Path $Lab 'roaming'
$env:LEONSH_SYNC_HOME = Join-Path $Lab 'state-a'
$env:LEONSH_SETTINGS_FILE = Join-Path $Lab 'mySettings.leo'
$env:LEONSH_AI_DIR = Join-Path $Lab 'ai'
$env:RUSTUP_TOOLCHAIN = '1.98.0'
$env:CARGO_NET_OFFLINE = 'true'
$env:CARGO_BUILD_JOBS = '6'
$bindingId = (Get-Content -LiteralPath $Info -Raw | ConvertFrom-Json).binding
$state = Join-Path $env:LEONSH_SYNC_HOME $bindingId
$profileDir = Join-Path $env:APPDATA 'com.example.leonsh'
$storage = Join-Path $profileDir 'storage.json'
if (!(Test-Path -LiteralPath "$Lab\machine-a\sync-demo.leo")) {
    throw 'Missing test outline. Start the lab server first.'
}
if (!(Test-Path -LiteralPath "$state\device.key")) {
    try {
        Connect-LabDevice 'machine-a' $state
        # Preserve the exact Windows path and identity canonicalized by the CLI.
        $readBinding = "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute('select config from binding where id=1').fetchone()[0])"
        $binding = & python -B -c $readBinding "$state\client.db"
        if ($LASTEXITCODE -ne 0) { throw 'Could not read the lab binding.' }
        $binding = $binding | ConvertFrom-Json
        $pair = ConvertTo-Json -InputObject @($binding,$env:LEO_SYNC_TOKEN) -Depth 8 -Compress
        Write-LabSecret "$state\device.key" $pair
        [void][IO.Directory]::CreateDirectory($profileDir)
        $file = "$Lab\machine-a\sync-demo.leo"
        $sync = @{
            id = $bindingId; name = 'Machine A'; identity = $binding.identity
            root = "$Lab\machine-a"; server = $Url; scope = $binding.scope
            enabled = $true; upload = $true; refresh = $true
        }
        $session = @{ openFiles = @($file); activePath = $file; recentFiles = @($file) }
        $entries = @{
            'leonsh:workspace-sync-v1' = ($sync | ConvertTo-Json -Depth 5 -Compress)
            'leonsh:session' = ($session | ConvertTo-Json -Compress)
        }
        [IO.File]::WriteAllText($storage, ($entries | ConvertTo-Json), $Utf8)
    } finally {
        Remove-Item Env:LEO_SYNC_TOKEN -ErrorAction SilentlyContinue
    }
}
$dev = Start-Process -FilePath (Get-Command nsh.exe).Source -ArgumentList @('dev','--host','127.0.0.1','--port',$devPort) -WorkingDirectory $Repo -WindowStyle Hidden -PassThru -RedirectStandardOutput "$Lab\editor.log" -RedirectStandardError "$Lab\editor.err"
Write-Output "Machine A starting (NSH PID $($dev.Id)). Logs: $Lab\editor.err"
