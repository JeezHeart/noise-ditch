#![allow(non_camel_case_types, non_snake_case, dead_code)]

use core::ffi::c_void;

pub type HRESULT = i32;
pub type BOOL = i32;

pub const S_OK: HRESULT = 0;
pub const S_FALSE: HRESULT = 1;
pub const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
pub const E_POINTER: HRESULT = 0x8000_4003u32 as i32;
pub const E_FAIL: HRESULT = 0x8000_4005u32 as i32;
pub const E_OUTOFMEMORY: HRESULT = 0x8007_000Eu32 as i32;
pub const E_INVALIDARG: HRESULT = 0x8007_0057u32 as i32;
pub const CLASS_E_NOAGGREGATION: HRESULT = 0x8004_0110u32 as i32;
pub const CLASS_E_CLASSNOTAVAILABLE: HRESULT = 0x8004_0111u32 as i32;

// Windows Audio Engine APO HRESULTs (audioenginebaseapo.h)
pub const APOERR_ALREADY_INITIALIZED: HRESULT = 0x887D_0001u32 as i32;
pub const APOERR_NOT_INITIALIZED: HRESULT = 0x887D_0002u32 as i32;
pub const APOERR_FORMAT_NOT_SUPPORTED: HRESULT = 0x887D_0008u32 as i32;
pub const APOERR_INVALID_APO_CLSID: HRESULT = 0x887D_0009u32 as i32;
pub const APOERR_BUFFERS_OVERLAP: HRESULT = 0x887D_000Au32 as i32;
pub const APOERR_ALREADY_UNLOCKED: HRESULT = 0x887D_000Bu32 as i32;
pub const APOERR_NUM_CONNECTIONS_INVALID: HRESULT = 0x887D_000Cu32 as i32;
pub const APOERR_INVALID_OUTPUT_MAXFRAMECOUNT: HRESULT = 0x887D_000Du32 as i32;
pub const APOERR_INVALID_CONNECTION_FORMAT: HRESULT = 0x887D_000Eu32 as i32;
pub const APOERR_APO_LOCKED: HRESULT = 0x887D_000Fu32 as i32;

// APO_FLAG bitmask (audioenginebaseapo.h)
pub const APO_FLAG_INPLACE: u32 = 0x0000_0001;
pub const APO_FLAG_SAMPLESPERFRAME_MUST_MATCH: u32 = 0x0000_0002;
pub const APO_FLAG_FRAMESPERSECOND_MUST_MATCH: u32 = 0x0000_0004;
pub const APO_FLAG_BITSPERSAMPLE_MUST_MATCH: u32 = 0x0000_0008;
pub const APO_FLAG_DEFAULT: u32 = APO_FLAG_SAMPLESPERFRAME_MUST_MATCH
    | APO_FLAG_FRAMESPERSECOND_MUST_MATCH
    | APO_FLAG_BITSPERSAMPLE_MUST_MATCH;

// APO_BUFFER_FLAGS
pub const BUFFER_INVALID: u32 = 0;
pub const BUFFER_VALID: u32 = 1;
pub const BUFFER_SILENT: u32 = 2;

// WAVEFORMATEX tags
pub const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
pub const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl GUID {
    pub const fn from_values(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Self {
        Self {
            data1: d1,
            data2: d2,
            data3: d3,
            data4: d4,
        }
    }
}

/// Unique CLSID for Noise Ditch Capture APO: `{7E4A9D12-5B3C-4F8A-9C1E-2D6B8A4F10E3}`
pub const CLSID_NOISE_DITCH_APO: GUID = GUID::from_values(
    0x7E4A_9D12,
    0x5B3C,
    0x4F8A,
    [0x9C, 0x1E, 0x2D, 0x6B, 0x8A, 0x4F, 0x10, 0xE3],
);
pub const CLSID_NOISE_DITCH_APO_STR: &str = "{7E4A9D12-5B3C-4F8A-9C1E-2D6B8A4F10E3}";

// Standard COM & Windows Audio Engine IIDs
pub const IID_IUNKNOWN: GUID = GUID::from_values(
    0x0000_0000,
    0x0000,
    0x0000,
    [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
);
pub const IID_ICLASS_FACTORY: GUID = GUID::from_values(
    0x0000_0001,
    0x0000,
    0x0000,
    [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
);
pub const IID_IAUDIO_PROCESSING_OBJECT: GUID = GUID::from_values(
    0xFD7F_2B29,
    0x24D0,
    0x4B5C,
    [0xB1, 0x77, 0x59, 0x2C, 0x39, 0xF9, 0xCA, 0x10],
);
pub const IID_IAUDIO_PROCESSING_OBJECT_STR: &str = "{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}";

pub const IID_IAUDIO_PROCESSING_OBJECT_CONFIGURATION: GUID = GUID::from_values(
    0x0E5E_D805,
    0xABA6,
    0x49C3,
    [0x8F, 0x9A, 0x2B, 0x8C, 0x88, 0x9C, 0x4F, 0xA8],
);
pub const IID_IAUDIO_PROCESSING_OBJECT_RT: GUID = GUID::from_values(
    0x9E1D_6A6D,
    0xDDBC,
    0x4E95,
    [0xA4, 0xC7, 0xAD, 0x64, 0xBA, 0x37, 0x84, 0x6C],
);
pub const IID_IAUDIO_SYSTEM_EFFECTS: GUID = GUID::from_values(
    0x5FA0_0F27,
    0xADD6,
    0x499A,
    [0x8A, 0x9D, 0x6B, 0x98, 0x52, 0x1F, 0xA7, 0x5B],
);
pub const IID_IAUDIO_SYSTEM_EFFECTS2: GUID = GUID::from_values(
    0xBAFE_99D2,
    0x7436,
    0x44CE,
    [0x9E, 0x0E, 0x4D, 0x89, 0xAF, 0xBF, 0xFF, 0x56],
);
pub const IID_IAUDIO_SYSTEM_EFFECTS3: GUID = GUID::from_values(
    0xC58B_31CD,
    0xFC6A,
    0x4255,
    [0xBC, 0x1F, 0xAD, 0x29, 0xBB, 0x0A, 0x4A, 0x17],
);
pub const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID::from_values(
    0x0000_0003,
    0x0000,
    0x0010,
    [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
);

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct WAVEFORMATEX {
    pub wFormatTag: u16,
    pub nChannels: u16,
    pub nSamplesPerSec: u32,
    pub nAvgBytesPerSec: u32,
    pub nBlockAlign: u16,
    pub wBitsPerSample: u16,
    pub cbSize: u16,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct WAVEFORMATEXTENSIBLE {
    pub Format: WAVEFORMATEX,
    pub wValidBitsPerSample: u16,
    pub dwChannelMask: u32,
    pub SubFormat: GUID,
}

#[repr(C)]
pub struct IAudioMediaTypeVtbl {
    pub QueryInterface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    pub AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    pub Release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub IsCompressedFormat: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT,
    pub IsEqual: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> HRESULT,
    pub GetAudioFormat: unsafe extern "system" fn(*mut c_void) -> *const WAVEFORMATEX,
    pub GetUncompressedAudioFormat:
        unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct IAudioMediaType {
    pub vtbl: *const IAudioMediaTypeVtbl,
}

#[repr(C)]
pub struct APO_REG_PROPERTIES {
    pub clsid: GUID,
    pub Flags: u32,
    pub szFriendlyName: [u16; 256],
    pub szCopyrightInfo: [u16; 256],
    pub u32MajorVersion: u32,
    pub u32MinorVersion: u32,
    pub u32MinInputConnections: u32,
    pub u32MaxInputConnections: u32,
    pub u32MinOutputConnections: u32,
    pub u32MaxOutputConnections: u32,
    pub u32MaxInstances: u32,
    pub u32NumAPOInterfaces: u32,
    pub iidAPOInterfaceList: [GUID; 1],
}

#[repr(C)]
pub struct APO_CONNECTION_DESCRIPTOR {
    pub Type: u32,
    pub pBuffer: usize,
    pub u32MaxFrameCount: u32,
    pub pFormat: *mut IAudioMediaType,
    pub u32Signature: u32,
}

#[repr(C)]
pub struct APO_CONNECTION_PROPERTY {
    pub pBuffer: usize,
    pub u32ValidFrameCount: u32,
    pub u32BufferFlags: u32,
    pub u32Signature: u32,
}

#[repr(C)]
pub struct IClassFactoryVtbl {
    pub QueryInterface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    pub AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    pub Release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub CreateInstance: unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    pub LockServer: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT,
}

#[repr(C)]
pub struct IAudioProcessingObjectVtbl {
    pub QueryInterface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    pub AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    pub Release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub Reset: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pub GetLatency: unsafe extern "system" fn(*mut c_void, *mut i64) -> HRESULT,
    pub GetRegistrationProperties:
        unsafe extern "system" fn(*mut c_void, *mut *mut APO_REG_PROPERTIES) -> HRESULT,
    pub Initialize: unsafe extern "system" fn(*mut c_void, u32, *const u8) -> HRESULT,
    pub IsInputFormatSupported: unsafe extern "system" fn(
        *mut c_void,
        *mut IAudioMediaType,
        *mut IAudioMediaType,
        *mut *mut IAudioMediaType,
    ) -> HRESULT,
    pub IsOutputFormatSupported: unsafe extern "system" fn(
        *mut c_void,
        *mut IAudioMediaType,
        *mut IAudioMediaType,
        *mut *mut IAudioMediaType,
    ) -> HRESULT,
    pub GetInputChannelCount: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
}

#[repr(C)]
pub struct IAudioProcessingObjectConfigurationVtbl {
    pub QueryInterface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    pub AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    pub Release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub LockForProcess: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const *const APO_CONNECTION_DESCRIPTOR,
        u32,
        *const *const APO_CONNECTION_DESCRIPTOR,
    ) -> HRESULT,
    pub UnlockForProcess: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

#[repr(C)]
pub struct IAudioProcessingObjectRTVtbl {
    pub QueryInterface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    pub AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    pub Release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub APOProcess: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const *const APO_CONNECTION_PROPERTY,
        u32,
        *const *mut APO_CONNECTION_PROPERTY,
    ),
    pub CalcInputFrames: unsafe extern "system" fn(*mut c_void, u32) -> u32,
    pub CalcOutputFrames: unsafe extern "system" fn(*mut c_void, u32) -> u32,
}

#[repr(C)]
pub struct IAudioSystemEffects3Vtbl {
    pub QueryInterface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    pub AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    pub Release: unsafe extern "system" fn(*mut c_void) -> u32,
    pub GetEffectsList: unsafe extern "system" fn(
        *mut c_void,
        *mut *mut GUID,
        *mut u32,
        *mut c_void,
    ) -> HRESULT,
    pub GetControllableSystemEffectsList: unsafe extern "system" fn(
        *mut c_void,
        *mut *mut c_void,
        *mut u32,
        *mut c_void,
    ) -> HRESULT,
    pub SetAudioSystemEffectState: unsafe extern "system" fn(*mut c_void, GUID, u32) -> HRESULT,
}

/// Validates that an `IAudioMediaType` is 32-bit IEEE float PCM (1..=8 ch, 8..=192 kHz)
/// and returns `(sample_rate, channels)`.
pub unsafe fn inspect_float_media_type(mt: *mut IAudioMediaType) -> Option<(u32, usize)> {
    if mt.is_null() {
        return None;
    }
    let vtbl = (*mt).vtbl;
    if vtbl.is_null() {
        return None;
    }
    let wfx = ((*vtbl).GetAudioFormat)(mt as *mut c_void);
    if wfx.is_null() {
        return None;
    }
    let tag = (*wfx).wFormatTag;
    let channels = (*wfx).nChannels as usize;
    let rate = (*wfx).nSamplesPerSec;
    let bits = (*wfx).wBitsPerSample;

    if bits != 32 || channels == 0 || channels > 8 || !(8_000..=192_000).contains(&rate) {
        return None;
    }

    let is_float = if tag == WAVE_FORMAT_IEEE_FLOAT {
        true
    } else if tag == WAVE_FORMAT_EXTENSIBLE && (*wfx).cbSize >= 22 {
        let ext = wfx as *const WAVEFORMATEXTENSIBLE;
        let subformat = core::ptr::addr_of!((*ext).SubFormat).read_unaligned();
        subformat == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    } else {
        false
    };

    if is_float {
        Some((rate, channels))
    } else {
        None
    }
}
