param([string] $Lab = 'T:\temp\leo-sync-test')
. "$PSScriptRoot\common.ps1"

if (!(Test-Path -LiteralPath $Info)) {
    if ((Test-Path -LiteralPath $Lab) -and (Get-ChildItem -LiteralPath $Lab -Force)) {
        throw 'Choose an empty directory for a new lab.'
    }
    if (!(Test-Path -LiteralPath $Client) -or !(Test-Path -LiteralPath $Server)) {
        throw 'Build leo-nsh-sync and the leo-sync example first.'
    }
    foreach ($dir in 'bin', 'machine-a\images', 'machine-b') {
        [void][IO.Directory]::CreateDirectory((Join-Path $Lab $dir))
    }
    Copy-Item -LiteralPath "$PSScriptRoot\sync-demo.leo" -Destination "$Lab\machine-a"
    Copy-Item -LiteralPath "$PSScriptRoot\chapters.md" -Destination "$Lab\machine-a"
    Copy-Item -LiteralPath "$Repo\assets\app-icon.png" -Destination "$Lab\machine-a\images\lion.png"
    [IO.File]::WriteAllText("$Lab\machine-a\reply.txt", "Ready for machine B. Edit this line and save.", $Utf8)
    $ws = (Invoke-LabCommand $Server init $Data sync-lab).workspace_id
    foreach ($device in 'machine-a', 'machine-b') {
        $registration = Invoke-LabCommand $Server register $Data $ws $device
        Write-LabSecret "$Lab\$device.key" $registration.token
    }
    $meta = @{ workspace = $ws; binding = [guid]::NewGuid().ToString() }
    [IO.File]::WriteAllText($Info, ($meta | ConvertTo-Json), $Utf8)
}
Start-LabProcess $Server @('serve','server','127.0.0.1:7816')
Write-Output "Lab service running at $Url (PID $((Get-LabProcess 'leo-nsh-sync').Id))"
