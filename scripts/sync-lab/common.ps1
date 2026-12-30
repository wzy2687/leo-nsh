# Windows-only development helpers. Each launcher runs in its own PowerShell process.
$ErrorActionPreference = 'Stop'
$Repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
$Lab = [IO.Path]::GetFullPath($Lab)
$Server = Join-Path $Repo 'leo-nsh-sync\target\debug\leo-nsh-sync.exe'
$Client = Join-Path $Repo 'ext\leonsh-native\target\debug\examples\leo-sync.exe'
$Data = Join-Path $Lab 'server'
$Info = Join-Path $Lab 'lab.json'
$Url = 'http://127.0.0.1:7816'
$Utf8 = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Security

function Write-LabSecret($Path, $Value) {
    $protected = [Security.Cryptography.ProtectedData]::Protect(
        $Utf8.GetBytes($Value), $null, [Security.Cryptography.DataProtectionScope]::CurrentUser)
    [IO.File]::WriteAllBytes($Path, $protected)
}

function Read-LabSecret($Path) {
    $bytes = [Security.Cryptography.ProtectedData]::Unprotect(
        [IO.File]::ReadAllBytes($Path), $null, [Security.Cryptography.DataProtectionScope]::CurrentUser)
    $Utf8.GetString($bytes)
}

function Invoke-LabCommand($Exe, [Parameter(ValueFromRemainingArguments)] [string[]] $Arguments) {
    $result = & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Lab command failed: $($Arguments[0]) $result" }
    $result | ConvertFrom-Json
}

function Get-LabProcess($Name) {
    $file = Join-Path $Lab "$Name.pid"
    if (Test-Path -LiteralPath $file) {
        $p = Get-Process -Id ([int][IO.File]::ReadAllText($file)) -ErrorAction SilentlyContinue
        if ($p -and $p.Path -eq (Join-Path $Lab "bin\$Name.exe")) { return $p }
    }
}

function Start-LabProcess($Exe, [string[]] $Arguments) {
    $name = [IO.Path]::GetFileNameWithoutExtension($Exe)
    if (Get-LabProcess $name) { return }
    $binary = Join-Path $Lab "bin\$name.exe"
    Copy-Item -LiteralPath $Exe -Destination $binary -Force
    $p = Start-Process -FilePath $binary -ArgumentList $Arguments -WorkingDirectory $Lab -WindowStyle Hidden -PassThru -RedirectStandardOutput "$Lab\$name.log" -RedirectStandardError "$Lab\$name.err"
    [IO.File]::WriteAllText("$Lab\$name.pid", [string]$p.Id, $Utf8)
    Start-Sleep -Milliseconds 550
    if ($p.HasExited) { throw "See $Lab\$name.err" }
}

function Connect-LabDevice($Device, $State) {
    $root = Join-Path $Lab $Device
    $id = (Get-Content -LiteralPath $Info -Raw | ConvertFrom-Json).workspace
    $env:LEO_SYNC_TOKEN = Read-LabSecret "$Lab\$Device.key"
    $env:LEO_SYNC_EXCLUDE = ''
    if (!(Test-Path -LiteralPath "$State\client.db")) {
        [void][IO.Directory]::CreateDirectory($State)
        $plan = Invoke-LabCommand $Client preview-all $root $Url $id
        foreach ($item in $plan.PSObject.Properties) {
            if ($item.Value -notin 'upload','download','identical','absent') {
                throw "Review $($item.Name) before initializing this lab: $($item.Value)"
            }
        }
        $null = Invoke-LabCommand $Client enable-all $State $root $Url $id
    }
    $null = Invoke-LabCommand $Client resume $State
    $null = Invoke-LabCommand $Client sync $State
}
