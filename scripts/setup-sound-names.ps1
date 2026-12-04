<#
.SYNOPSIS
    Renames VB-Cable audio endpoints in Windows System -> Sound to "Noise Ditch"
    using the official Windows Core Audio IPropertyStore API (same API as Sound Settings).

.DESCRIPTION
    - Output (Render):  "CABLE Input"  -> "Noise Ditch"
    - Input  (Capture): "CABLE Output" -> "Noise Ditch Microphone"
    Leaves Jabra, Realtek, and "CABLE In 16ch" untouched.

    Run in an Administrator PowerShell window:
        .\scripts\setup-sound-names.ps1
    To revert back to original VB-Cable names:
        .\scripts\setup-sound-names.ps1 -Restore
#>
param(
    [switch]$Restore
)

$ErrorActionPreference = "Stop"

# Verify Administrator privileges (required by Windows Core Audio IPropertyStore STGM_READWRITE)
$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host "Administrator privileges are required to rename Windows audio endpoints." -ForegroundColor Yellow
    Write-Host "Right-click PowerShell -> 'Run as administrator', then run:" -ForegroundColor Cyan
    Write-Host "  cd `"$PSScriptRoot\..`"" -ForegroundColor White
    Write-Host "  .\scripts\setup-sound-names.ps1$(if ($Restore) { ' -Restore' })" -ForegroundColor White
    exit 1
}

$csharp = @"
using System;
using System.Runtime.InteropServices;

public static class CoreAudioRenamer
{
    private const int eRender = 0;
    private const int eCapture = 1;
    private const uint DEVICE_STATE_ACTIVE = 0x00000001;
    private const uint STGM_READWRITE = 0x00000002;
    private const ushort VT_LPWSTR = 31;

    [StructLayout(LayoutKind.Sequential)]
    private struct PROPERTYKEY
    {
        public Guid fmtid;
        public uint pid;
    }

    [StructLayout(LayoutKind.Explicit)]
    private struct PROPVARIANT
    {
        [FieldOffset(0)] public ushort vt;
        [FieldOffset(2)] public ushort wReserved1;
        [FieldOffset(4)] public ushort wReserved2;
        [FieldOffset(6)] public ushort wReserved3;
        [FieldOffset(8)] public IntPtr ptrVal;
    }

    // PKEY_Device_DeviceDesc {a45c254e-df1c-4efd-8020-67d146a850e0}, 2 (endpoint name shown in Sound Settings)
    private static readonly PROPERTYKEY PKEY_Device_DeviceDesc = new PROPERTYKEY
    {
        fmtid = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"),
        pid = 2
    };

    // PKEY_DeviceInterface_FriendlyName {026e516e-b814-414b-83cd-856d6fef4822}, 2 (driver/adapter subtitle)
    private static readonly PROPERTYKEY PKEY_DeviceInterface_FriendlyName = new PROPERTYKEY
    {
        fmtid = new Guid("026e516e-b814-414b-83cd-856d6fef4822"),
        pid = 2
    };

    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
    private class MMDeviceEnumeratorCom { }

    [Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDeviceEnumerator
    {
        int EnumAudioEndpoints(int dataFlow, uint dwStateMask, out IMMDeviceCollection ppDevices);
    }

    [Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDeviceCollection
    {
        int GetCount(out uint pcDevices);
        int Item(uint nDevice, out IMMDevice ppDevice);
    }

    [Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDevice
    {
        int Activate(ref Guid iid, uint dwClsCtx, IntPtr pActivationParams, [MarshalAs(UnmanagedType.IUnknown)] out object ppInterface);
        int OpenPropertyStore(uint stgmAccess, out IPropertyStore ppProperties);
        int GetId([MarshalAs(UnmanagedType.LPWStr)] out string ppstrId);
        int GetState(out uint pdwState);
    }

    [Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPropertyStore
    {
        int GetCount(out uint cProps);
        int GetAt(uint iProp, out PROPERTYKEY pkey);
        int GetValue(ref PROPERTYKEY key, out PROPVARIANT pv);
        int SetValue(ref PROPERTYKEY key, ref PROPVARIANT pv);
        int Commit();
    }

    [DllImport("ole32.dll")]
    private static extern int PropVariantClear(ref PROPVARIANT pvar);

    private static string ReadPropString(IPropertyStore store, PROPERTYKEY key)
    {
        PROPVARIANT pv;
        int hr = store.GetValue(ref key, out pv);
        if (hr != 0) return "";
        try
        {
            if (pv.vt == VT_LPWSTR && pv.ptrVal != IntPtr.Zero)
                return Marshal.PtrToStringUni(pv.ptrVal) ?? "";
            return "";
        }
        finally
        {
            PropVariantClear(ref pv);
        }
    }

    private static void WritePropString(IPropertyStore store, PROPERTYKEY key, string value)
    {
        PROPVARIANT pv = new PROPVARIANT
        {
            vt = VT_LPWSTR,
            ptrVal = Marshal.StringToCoTaskMemUni(value)
        };
        try
        {
            Marshal.ThrowExceptionForHR(store.SetValue(ref key, ref pv));
            Marshal.ThrowExceptionForHR(store.Commit());
        }
        finally
        {
            PropVariantClear(ref pv);
        }
    }

    public static int RenameVbCable(bool restore)
    {
        var enumerator = (IMMDeviceEnumerator)new MMDeviceEnumeratorCom();
        int updated = 0;

        int[] flows = new[] { eRender, eCapture };
        foreach (int flow in flows)
        {
            IMMDeviceCollection coll;
            Marshal.ThrowExceptionForHR(enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE, out coll));
            uint count;
            Marshal.ThrowExceptionForHR(coll.GetCount(out count));

            for (uint i = 0; i < count; i++)
            {
                IMMDevice dev;
                Marshal.ThrowExceptionForHR(coll.Item(i, out dev));

                IPropertyStore store;
                int hr = dev.OpenPropertyStore(STGM_READWRITE, out store);
                if (hr != 0) continue;

                string desc = ReadPropString(store, PKEY_Device_DeviceDesc);
                string iface = ReadPropString(store, PKEY_DeviceInterface_FriendlyName);

                if (iface.IndexOf("VB-Audio", StringComparison.OrdinalIgnoreCase) < 0)
                    continue;

                // Skip the 16-channel endpoint
                if (desc.IndexOf("16ch", StringComparison.OrdinalIgnoreCase) >= 0)
                    continue;

                if (flow == eRender)
                {
                    string target = restore ? "CABLE Input" : "Noise Ditch";
                    if (!string.Equals(desc, target, StringComparison.Ordinal))
                    {
                        WritePropString(store, PKEY_Device_DeviceDesc, target);
                        Console.WriteLine("  [Output] Renamed '" + desc + "' -> '" + target + "'");
                        updated++;
                    }
                    else
                    {
                        Console.WriteLine("  [Output] Already named '" + target + "'");
                    }
                }
                else if (flow == eCapture)
                {
                    string target = restore ? "CABLE Output" : "Noise Ditch Microphone";
                    if (!string.Equals(desc, target, StringComparison.Ordinal))
                    {
                        WritePropString(store, PKEY_Device_DeviceDesc, target);
                        Console.WriteLine("  [Input ] Renamed '" + desc + "' -> '" + target + "'");
                        updated++;
                    }
                    else
                    {
                        Console.WriteLine("  [Input ] Already named '" + target + "'");
                    }
                }
            }
        }
        return updated;
    }
}
"@

Add-Type -TypeDefinition $csharp -Language CSharp

if ($Restore) {
    Write-Host "Restoring original VB-Cable endpoint names..." -ForegroundColor Cyan
} else {
    Write-Host "Renaming VB-Cable endpoints to Noise Ditch..." -ForegroundColor Cyan
}

$count = [CoreAudioRenamer]::RenameVbCable($Restore.IsPresent)
Write-Host "Done ($count endpoint(s) updated). Reopen System -> Sound to see the updated names." -ForegroundColor Green
