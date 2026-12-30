# Save and close the test editor first. Do not touch normal LeoNSH sessions.
param([string] $Lab = 'T:\temp\leo-sync-test')
. "$PSScriptRoot\common.ps1"

$watcher = Get-LabProcess 'leo-sync'
if ($watcher) {
    $status = Invoke-LabCommand $Client disable "$Lab\state-b"
    if (!$watcher.WaitForExit(15000)) { throw 'Machine B is still finishing a pass. Retry shortly.' }
    if ($status.pending -or $status.problems.PSObject.Properties.Name) {
        Write-Warning 'Machine B has pending changes. Resume the lab to finish syncing.'
    }
}
$service = Get-LabProcess 'leo-nsh-sync'
if ($service) {
    Stop-Process -InputObject $service
}
Write-Output "Lab stopped. Test files and history remain in $Lab."
