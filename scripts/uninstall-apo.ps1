<#
.SYNOPSIS
    Cleanly uninstalls the Noise Ditch Windows APO, restores backed-up endpoint FxProperties,
    unregisters noise_ditch_apo.dll, and restarts Windows Audio (no reboot required).
#>
$ErrorActionPreference = "Stop"

$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host "Administrator privileges are required to uninstall the Windows APO." -ForegroundColor Yellow
    Write-Host "Right-click PowerShell -> 'Run as administrator', then run:" -ForegroundColor Cyan
    Write-Host "  .\scripts\uninstall-apo.ps1" -ForegroundColor White
    exit 1
}

$InstallDir = "C:\Program Files\NoiseDitch"
$InstalledDll = Join-Path $InstallDir "noise_ditch_apo.dll"
$BackupFile = "C:\ProgramData\NoiseDitch\apo-backup.json"

$PkeyFxAssoc = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},0"
$PkeySfxClsid = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},5"
$PkeyCompSfxClsid = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},13"
$PkeyCompMfxClsid = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},14"
$PkeySfxModes = "{d3993a3f-99c2-4402-b5ec-a92a0367664b},5"
$PkeyMfxModes = "{d3993a3f-99c2-4402-b5ec-a92a0367664b},6"
$PkeyDisableSysFx = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5"
$captureRoot = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture"

if (Test-Path $BackupFile) {
    Write-Host "Restoring original microphone FxProperties from backup..." -ForegroundColor Cyan
    $backups = Get-Content $BackupFile -Raw | ConvertFrom-Json
    foreach ($entry in @($backups)) {
        $fxPath = Join-Path (Join-Path $captureRoot $entry.Guid) "FxProperties"
        if (-not (Test-Path $fxPath)) { continue }

        if ($null -ne $entry.PrevFxAssoc) {
            Set-ItemProperty -Path $fxPath -Name $PkeyFxAssoc -Value $entry.PrevFxAssoc -Type String
        } else {
            Remove-ItemProperty -Path $fxPath -Name $PkeyFxAssoc -ErrorAction SilentlyContinue
        }

        if ($null -ne $entry.PrevSfxClsid) {
            Set-ItemProperty -Path $fxPath -Name $PkeySfxClsid -Value $entry.PrevSfxClsid -Type String
        } else {
            Remove-ItemProperty -Path $fxPath -Name $PkeySfxClsid -ErrorAction SilentlyContinue
        }

        if ($null -ne $entry.PrevCompSfxClsid) {
            Set-ItemProperty -Path $fxPath -Name $PkeyCompSfxClsid -Value $entry.PrevCompSfxClsid -Type MultiString
        } else {
            Remove-ItemProperty -Path $fxPath -Name $PkeyCompSfxClsid -ErrorAction SilentlyContinue
        }

        if ($null -ne $entry.PrevCompMfxClsid) {
            Set-ItemProperty -Path $fxPath -Name $PkeyCompMfxClsid -Value $entry.PrevCompMfxClsid -Type MultiString
        }

        if ($null -ne $entry.PrevSfxModes) {
            Set-ItemProperty -Path $fxPath -Name $PkeySfxModes -Value $entry.PrevSfxModes -Type MultiString
        } else {
            Remove-ItemProperty -Path $fxPath -Name $PkeySfxModes -ErrorAction SilentlyContinue
        }

        if ($null -ne $entry.PrevMfxModes) {
            Set-ItemProperty -Path $fxPath -Name $PkeyMfxModes -Value $entry.PrevMfxModes -Type MultiString
        }

        if ($null -ne $entry.PrevDisableSysFx) {
            Set-ItemProperty -Path $fxPath -Name $PkeyDisableSysFx -Value $entry.PrevDisableSysFx -Type DWord
        } else {
            Remove-ItemProperty -Path $fxPath -Name $PkeyDisableSysFx -ErrorAction SilentlyContinue
        }

        Write-Host "  Restored: $($entry.FullName) [$($entry.Guid)]" -ForegroundColor Green
    }
    Remove-Item $BackupFile -Force -ErrorAction SilentlyContinue
}

Write-Host "Stopping Windows Audio service..." -ForegroundColor Cyan
Stop-Service audiosrv -Force -ErrorAction SilentlyContinue

if (Test-Path $InstalledDll) {
    Write-Host "Unregistering noise_ditch_apo.dll..." -ForegroundColor Cyan
    Start-Process -FilePath "regsvr32.exe" -ArgumentList "/u /s `"$InstalledDll`"" -Wait | Out-Null
    Remove-Item $InstalledDll -Force -ErrorAction SilentlyContinue
}

Write-Host "Restarting Windows Audio service..." -ForegroundColor Cyan
Start-Service audiosrv

Write-Host "Noise Ditch Windows APO uninstalled cleanly." -ForegroundColor Green
