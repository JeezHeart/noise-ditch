#[cfg(windows)]
use std::ffi::OsStr;
#[cfg(windows)]
use std::mem::size_of;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use std::ptr::{null, null_mut};

#[cfg(windows)]
use windows_sys::Win32::Foundation::HMODULE;
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
#[cfg(windows)]
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CLASSES_ROOT,
    HKEY_LOCAL_MACHINE, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};

use crate::com_types::{
    APO_FLAG_DEFAULT, APO_FLAG_INPLACE, CLSID_NOISE_DITCH_APO_STR, E_FAIL, HRESULT,
    IID_IAUDIO_PROCESSING_OBJECT_STR, S_OK,
};

#[cfg(windows)]
pub unsafe fn register_apo_server(hmodule: HMODULE) -> HRESULT {
    let mut path_buf = [0u16; 1024];
    let len = GetModuleFileNameW(hmodule, path_buf.as_mut_ptr(), path_buf.len() as u32) as usize;
    if len == 0 || len >= path_buf.len() {
        return E_FAIL;
    }
    let dll_path = String::from_utf16_lossy(&path_buf[..len]);

    // 1. Register COM InprocServer32 under HKCR\CLSID\{CLSID_NOISE_DITCH_APO}
    let clsid_key = format!("CLSID\\{CLSID_NOISE_DITCH_APO_STR}");
    if !set_sz(HKEY_CLASSES_ROOT, &clsid_key, "", "Noise Ditch Capture APO") {
        return E_FAIL;
    }
    let inproc_key = format!("{clsid_key}\\InprocServer32");
    if !set_sz(HKEY_CLASSES_ROOT, &inproc_key, "", &dll_path)
        || !set_sz(HKEY_CLASSES_ROOT, &inproc_key, "ThreadingModel", "Both")
    {
        return E_FAIL;
    }

    // 2. Register Windows Audio Engine APO metadata under
    //    HKLM\SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{CLSID}
    let apo_key = format!(
        "SOFTWARE\\Classes\\AudioEngine\\AudioProcessingObjects\\{CLSID_NOISE_DITCH_APO_STR}"
    );
    let flags = APO_FLAG_INPLACE | APO_FLAG_DEFAULT;

    let ok = set_sz(HKEY_LOCAL_MACHINE, &apo_key, "FriendlyName", "Noise Ditch Capture APO")
        && set_sz(HKEY_LOCAL_MACHINE, &apo_key, "Copyright", "Noise Ditch Open Source (MIT/Apache-2.0)")
        && set_dword(HKEY_LOCAL_MACHINE, &apo_key, "MajorVersion", 1)
        && set_dword(HKEY_LOCAL_MACHINE, &apo_key, "MinorVersion", 0)
        && set_dword(HKEY_LOCAL_MACHINE, &apo_key, "Flags", flags)
        && set_dword(HKEY_LOCAL_MACHINE, &apo_key, "MinInputConnections", 1)
        && set_dword(HKEY_LOCAL_MACHINE, &apo_key, "MaxInputConnections", 1)
        && set_dword(HKEY_LOCAL_MACHINE, &apo_key, "MinOutputConnections", 1)
        && set_dword(HKEY_LOCAL_MACHINE, &apo_key, "MaxOutputConnections", 1)
        && set_dword(HKEY_LOCAL_MACHINE, &apo_key, "MaxInstances", 0xFFFF_FFFF)
        && set_dword(HKEY_LOCAL_MACHINE, &apo_key, "NumAPOInterfaces", 1)
        && set_sz(
            HKEY_LOCAL_MACHINE,
            &apo_key,
            "APOInterface0",
            IID_IAUDIO_PROCESSING_OBJECT_STR,
        );

    if ok { S_OK } else { E_FAIL }
}

#[cfg(windows)]
pub unsafe fn unregister_apo_server() -> HRESULT {
    let clsid_key = to_wide(&format!("CLSID\\{CLSID_NOISE_DITCH_APO_STR}"));
    let apo_key = to_wide(&format!(
        "SOFTWARE\\Classes\\AudioEngine\\AudioProcessingObjects\\{CLSID_NOISE_DITCH_APO_STR}"
    ));
    let _ = RegDeleteTreeW(HKEY_CLASSES_ROOT, clsid_key.as_ptr());
    let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, apo_key.as_ptr());
    S_OK
}

#[cfg(windows)]
unsafe fn set_sz(root: HKEY, subkey: &str, name: &str, value: &str) -> bool {
    let subkey_w = to_wide(subkey);
    let mut hkey: HKEY = null_mut();
    let st = RegCreateKeyExW(
        root,
        subkey_w.as_ptr(),
        0,
        null(),
        REG_OPTION_NON_VOLATILE,
        KEY_WRITE,
        null(),
        &mut hkey,
        null_mut(),
    );
    if st != 0 {
        return false;
    }
    let name_w = to_wide(name);
    let name_ptr = if name.is_empty() {
        null()
    } else {
        name_w.as_ptr()
    };
    let val_w = to_wide(value);
    let byte_len = (val_w.len() * size_of::<u16>()) as u32;
    let res = RegSetValueExW(hkey, name_ptr, 0, REG_SZ, val_w.as_ptr() as *const u8, byte_len);
    RegCloseKey(hkey);
    res == 0
}

#[cfg(windows)]
unsafe fn set_dword(root: HKEY, subkey: &str, name: &str, value: u32) -> bool {
    let subkey_w = to_wide(subkey);
    let mut hkey: HKEY = null_mut();
    let st = RegCreateKeyExW(
        root,
        subkey_w.as_ptr(),
        0,
        null(),
        REG_OPTION_NON_VOLATILE,
        KEY_WRITE,
        null(),
        &mut hkey,
        null_mut(),
    );
    if st != 0 {
        return false;
    }
    let name_w = to_wide(name);
    let bytes = value.to_le_bytes();
    let res = RegSetValueExW(
        hkey,
        name_w.as_ptr(),
        0,
        REG_DWORD,
        bytes.as_ptr(),
        bytes.len() as u32,
    );
    RegCloseKey(hkey);
    res == 0
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}
