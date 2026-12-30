param([string] $Lab = 'T:\temp\leo-sync-test')
. "$PSScriptRoot\common.ps1"
if (!(Get-LabProcess 'leo-sync')) {
    try {
        Connect-LabDevice 'machine-b' "$Lab\state-b"
        Start-LabProcess $Client @('watch','state-b')
    } finally {
        Remove-Item Env:LEO_SYNC_TOKEN -ErrorAction SilentlyContinue
    }
}
Write-Output "Machine B watching $Lab\machine-b (PID $((Get-LabProcess 'leo-sync').Id))"
