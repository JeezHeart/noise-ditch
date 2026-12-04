<#
.SYNOPSIS
    1-Click Installer for Noise Ditch Windows APO (Equalizer APO style).
    Attaches noise_ditch_apo.dll directly onto your Jabra Evolve 20 MS microphone
    inside Windows Audio Engine (audiodg.exe) — ZERO VB-Cable, ZERO reboot, $0 cost.

.PARAMETER DeviceName
    Substring matching the capture microphone to attach to (default: "Jabra").

.EXAMPLE
    # Run in an Administrator PowerShell window:
    .\scripts\install-apo.ps1
    .\scripts\install-apo.ps1 -DeviceName "Jabra"
#>
param(
    [string]$DeviceName = "Jabra"
)

$ErrorActionPreference = "Stop"

# 1. Verify Administrator privileges
$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host "Administrator privileges are required to install the Windows APO." -ForegroundColor Yellow
    Write-Host "Right-click PowerShell -> 'Run as administrator', then run:" -ForegroundColor Cyan
    Write-Host "  cd `"$PSScriptRoot\..`"" -ForegroundColor White
    Write-Host "  .\scripts\install-apo.ps1" -ForegroundColor White
    exit 1
}

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")

# Support both portable release ZIP layout and developer cargo target/release layout
$DllCandidates = @(
    (Join-Path $PSScriptRoot "noise_ditch_apo.dll"),
    (Join-Path $RepoRoot "noise_ditch_apo.dll"),
    (Join-Path $RepoRoot "target\release\noise_ditch_apo.dll")
)
$SourceDll = $DllCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1

$ExeCandidates = @(
    (Join-Path $PSScriptRoot "noise-ditch.exe"),
    (Join-Path $RepoRoot "noise-ditch.exe"),
    (Join-Path $RepoRoot "target\release\noise-ditch.exe")
)
$SourceExe = $ExeCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1

if (-not $SourceDll) {
    Write-Error "noise_ditch_apo.dll not found next to script or in target\release\. Build with 'cargo build --release --workspace' or extract the full release ZIP."
}

$InstallDir = "C:\Program Files\NoiseDitch"
$ProgramDataDir = "C:\ProgramData\NoiseDitch"
$InstalledDll = Join-Path $InstallDir "noise_ditch_apo.dll"
$BackupFile = Join-Path $ProgramDataDir "apo-backup.json"
$SettingsFile = Join-Path $ProgramDataDir "settings.ini"

$ApoClsid = "{7E4A9D12-5B3C-4F8A-9C1E-2D6B8A4F10E3}"
$PkeyFxAssoc = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},0"         # PKEY_FX_Association
$PkeySfxClsid = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},5"        # PKEY_FX_StreamEffectClsid (legacy single SFX)
$PkeyCompSfxClsid = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},13"   # PKEY_CompositeFX_StreamEffectClsid (Win10/11 Composite SFX)
$PkeyCompMfxClsid = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},14"   # PKEY_CompositeFX_ModeEffectClsid
$PkeySfxModes = "{d3993a3f-99c2-4402-b5ec-a92a0367664b},5"        # PKEY_SFX_ProcessingModes_Supported_For_Streaming
$PkeyMfxModes = "{d3993a3f-99c2-4402-b5ec-a92a0367664b},6"        # PKEY_MFX_ProcessingModes_Supported_For_Streaming
$PkeyDisableSysFx = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5"    # PKEY_AudioEndpoint_Disable_SysFx
$PkeyDeviceDesc = "{a45c254e-df1c-4efd-8020-67d146a850e0},2"
$PkeyIfaceName = "{b3f8fa53-0004-438e-9003-51a46e139bfc},6"
$PkeyUsbContainerName = "{b3f8fa53-0004-438e-9003-51a46e139bfc},26" # Intel SST USB offload friendly name
$PkeyBtFriendlyName = "{026e516e-b814-414b-83cd-856d6fef4822},2"    # Bluetooth / standard adapter friendly name

$SupportedModes = @(
    "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}", # AUDIO_SIGNALPROCESSINGMODE_DEFAULT
    "{98951333-B9CD-48B1-A0A3-FF40682D73F7}", # AUDIO_SIGNALPROCESSINGMODE_COMMUNICATIONS
    "{FC1CFC9B-B9D6-4CFA-B5E0-4BB2166878B2}"  # AUDIO_SIGNALPROCESSINGMODE_SPEECH
)

# Helper to grant Administrators full control over a TrustedInstaller-owned MMDevices key
$aclHelper = @"
using System;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using Microsoft.Win32;

public static class RegOwnership
{
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool OpenProcessToken(IntPtr ProcessHandle, uint DesiredAccess, out IntPtr TokenHandle);
    [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern bool LookupPrivilegeValue(string lpSystemName, string lpName, out long lpLuid);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool AdjustTokenPrivileges(IntPtr TokenHandle, bool DisableAllPrivileges, ref TOKEN_PRIVILEGES NewState, int BufferLength, IntPtr PreviousState, IntPtr ReturnLength);
    [DllImport("kernel32.dll")]
    private static extern IntPtr GetCurrentProcess();
    [DllImport("kernel32.dll")]
    private static extern bool CloseHandle(IntPtr hObject);

    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    private struct TOKEN_PRIVILEGES
    {
        public int Count;
        public long Luid;
        public int Attr;
    }

    private static void EnablePrivilege(string name)
    {
        IntPtr token;
        if (!OpenProcessToken(GetCurrentProcess(), 0x0028, out token)) return;
        try
        {
            long luid;
            if (!LookupPrivilegeValue(null, name, out luid)) return;
            var tp = new TOKEN_PRIVILEGES { Count = 1, Luid = luid, Attr = 2 };
            AdjustTokenPrivileges(token, false, ref tp, 0, IntPtr.Zero, IntPtr.Zero);
        }
        finally { CloseHandle(token); }
    }

    public static void GrantAdminsFullControl(string subKeyPath)
    {
        EnablePrivilege("SeTakeOwnershipPrivilege");
        EnablePrivilege("SeRestorePrivilege");

        var admins = new SecurityIdentifier(WellKnownSidType.BuiltinAdministratorsSid, null);
        using (var key = Registry.LocalMachine.OpenSubKey(subKeyPath, RegistryKeyPermissionCheck.ReadWriteSubTree, RegistryRights.TakeOwnership))
        {
            if (key == null) throw new Exception("Registry key not found: HKLM\\" + subKeyPath);
            var acl = key.GetAccessControl(AccessControlSections.Owner);
            acl.SetOwner(admins);
            key.SetAccessControl(acl);
        }
        using (var key = Registry.LocalMachine.OpenSubKey(subKeyPath, RegistryKeyPermissionCheck.ReadWriteSubTree, RegistryRights.ChangePermissions))
        {
            var acl = key.GetAccessControl();
            acl.AddAccessRule(new RegistryAccessRule(admins, RegistryRights.FullControl, InheritanceFlags.ContainerInherit | InheritanceFlags.ObjectInherit, PropagationFlags.None, AccessControlType.Allow));
            key.SetAccessControl(acl);
        }
    }
}
"@
Add-Type -TypeDefinition $aclHelper -Language CSharp

# 2. Copy files and set permissions readable by audiodg.exe (NT AUTHORITY\LOCAL SERVICE)
New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
New-Item -ItemType Directory -Path $ProgramDataDir -Force | Out-Null

# Stop audiosrv briefly if replacing an already-loaded DLL
$needRestart = $false
if (Test-Path $InstalledDll) {
    Write-Host "Stopping Windows Audio service to update existing APO DLL..." -ForegroundColor Cyan
    Stop-Service audiosrv -Force -ErrorAction SilentlyContinue
    $needRestart = $true
}

Copy-Item $SourceDll $InstalledDll -Force
if ($SourceExe -and (Test-Path $SourceExe)) {
    Copy-Item $SourceExe (Join-Path $InstallDir "noise-ditch.exe") -Force
}

# Ensure LOCAL SERVICE (audiodg.exe) can load the DLL and read/write ProgramData status log
& icacls $InstallDir /grant "NT AUTHORITY\LOCAL SERVICE:(OI)(CI)RX" /T /Q | Out-Null
& icacls $ProgramDataDir /grant "NT AUTHORITY\LOCAL SERVICE:(OI)(CI)M" /grant "BUILTIN\Users:(OI)(CI)M" /T /Q | Out-Null

if (-not (Test-Path $SettingsFile)) {
    @"
# Noise Ditch — Shared APO Settings (read by audiodg.exe)
bypass=false
gate_enabled=true
suppression_strength=0.85
gate_open_db=-34.0
gate_floor_db=-36.0
gate_hold_ms=180
vad_threshold=0.45
hpf_cutoff_hz=85.0
makeup_gain_db=0.0
"@ | Set-Content -Path $SettingsFile -Encoding UTF8
}

# 3. Register COM + AudioEngine APO metadata
Write-Host "Registering Noise Ditch Capture APO ($ApoClsid)..." -ForegroundColor Cyan
$proc = Start-Process -FilePath "regsvr32.exe" -ArgumentList "/s `"$InstalledDll`"" -Wait -PassThru
if ($proc.ExitCode -ne 0) {
    if ($needRestart) { Start-Service audiosrv -ErrorAction SilentlyContinue }
    Write-Error "regsvr32 failed with exit code $($proc.ExitCode)."
}

# 4. Find matching active capture endpoint(s) under MMDevices\Audio\Capture
$captureRoot = "SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture"
$captureItems = Get-ChildItem "HKLM:\$captureRoot"
$matched = @()

foreach ($ep in $captureItems) {
    $state = (Get-ItemProperty -Path $ep.PSPath -Name "DeviceState" -ErrorAction SilentlyContinue).DeviceState
    if ($state -ne 1) { continue } # 1 = DEVICE_STATE_ACTIVE

    $propsPath = Join-Path $ep.PSPath "Properties"
    if (-not (Test-Path $propsPath)) { continue }
    $props = Get-ItemProperty -Path $propsPath -ErrorAction SilentlyContinue
    $desc = $props.$PkeyDeviceDesc
    $iface = $props.$PkeyIfaceName
    $usbName = $props.$PkeyUsbContainerName
    $btName = $props.$PkeyBtFriendlyName
    $displayAdapter = if ($usbName) { $usbName } elseif ($btName) { $btName } else { $iface }
    $fullName = "$desc ($displayAdapter)"
    $searchBlob = "$desc $iface $usbName $btName"

    if ($searchBlob -like "*$DeviceName*") {
        $matched += [PSCustomObject]@{
            Guid     = $ep.PSChildName
            FullName = $fullName
            FxSubKey = "$captureRoot\$($ep.PSChildName)\FxProperties"
            FxPath   = Join-Path $ep.PSPath "FxProperties"
        }
    }
}

if ($matched.Count -eq 0) {
    if ($needRestart) { Start-Service audiosrv -ErrorAction SilentlyContinue }
    Write-Warning "No active capture microphone matching '$DeviceName' found. Plug in your Jabra headset and re-run."
    exit 1
}

# 5. Back up existing FxProperties (only if no backup exists yet!) and attach Noise Ditch Capture APO
$backups = @()
$hasExistingBackup = Test-Path $BackupFile
foreach ($ep in $matched) {
    Write-Host "Attaching Noise Ditch APO to: $($ep.FullName) [$($ep.Guid)]" -ForegroundColor Green

    if (-not (Test-Path $ep.FxPath)) {
        [RegOwnership]::GrantAdminsFullControl("$captureRoot\$($ep.Guid)")
        New-Item -Path $ep.FxPath -Force | Out-Null
    }
    [RegOwnership]::GrantAdminsFullControl($ep.FxSubKey)

    $existing = Get-ItemProperty -Path $ep.FxPath -ErrorAction SilentlyContinue
    if (-not $hasExistingBackup) {
        $backups += [PSCustomObject]@{
            Guid             = $ep.Guid
            FullName         = $ep.FullName
            PrevFxAssoc      = $existing.$PkeyFxAssoc
            PrevSfxClsid     = $existing.$PkeySfxClsid
            PrevCompSfxClsid = $existing.$PkeyCompSfxClsid
            PrevCompMfxClsid = $existing.$PkeyCompMfxClsid
            PrevSfxModes     = $existing.$PkeySfxModes
            PrevMfxModes     = $existing.$PkeyMfxModes
            PrevDisableSysFx = $existing.$PkeyDisableSysFx
        }
    }

    # Always set PKEY_FX_Association = {00000000-0000-0000-0000-000000000000}
    Set-ItemProperty -Path $ep.FxPath -Name $PkeyFxAssoc -Value "{00000000-0000-0000-0000-000000000000}" -Type String

    # Attach ONLY Noise Ditch Composite SFX (,13) and remove OEM MFX (,14) so OEM laptop effects
    # (e.g. Realtek/VocaEffectPack) cannot fail or double-process the Jabra USB microphone.
    Remove-ItemProperty -Path $ep.FxPath -Name $PkeySfxClsid -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path $ep.FxPath -Name $PkeyCompMfxClsid -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path $ep.FxPath -Name $PkeyMfxModes -ErrorAction SilentlyContinue
    Set-ItemProperty -Path $ep.FxPath -Name $PkeyCompSfxClsid -Value @($ApoClsid) -Type MultiString
    Set-ItemProperty -Path $ep.FxPath -Name $PkeySfxModes -Value $SupportedModes -Type MultiString
    Set-ItemProperty -Path $ep.FxPath -Name $PkeyDisableSysFx -Value 0 -Type DWord
}

if (-not $hasExistingBackup) {
    $backups | ConvertTo-Json -Depth 4 | Set-Content -Path $BackupFile -Encoding UTF8
}

# 6. Restart Windows Audio service so audiodg.exe loads the APO immediately (no reboot needed!)
Write-Host "Restarting Windows Audio service..." -ForegroundColor Cyan
Restart-Service audiosrv -Force

Write-Host ""
Write-Host "Noise Ditch Windows APO installed successfully!" -ForegroundColor Green
Write-Host "  Attached mic : $($matched[0].FullName)" -ForegroundColor White
Write-Host "  Settings file: $SettingsFile" -ForegroundColor White
Write-Host "  No VB-Cable needed — just keep selecting your Jabra mic in Teams / Five9 / Genesys / Zoom." -ForegroundColor Cyan
Write-Host "  To uninstall cleanly anytime, run: .\scripts\uninstall-apo.ps1" -ForegroundColor DarkGray
