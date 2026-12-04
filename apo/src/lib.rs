//! Pure-Rust Windows Audio Processing Object (APO) DLL for Noise Ditch.
//!
//! Attaches directly to a Windows capture endpoint (e.g. Jabra Evolve 20 MS) inside
//! `audiodg.exe` so VoIP softphones receive denoised audio with zero VB-Cable dependency,
//! zero kernel driver signing cost, and minimal (~20 ms) latency.
//!
//! Safety guarantees for running inside `audiodg.exe`:
//! - All audio processing in `APOProcess` is zero-allocation after `LockForProcess`.
//! - Every real-time entry point is wrapped in `catch_unwind` to prevent panics from
//!   ever crashing the Windows Audio Engine.

mod com_types;
mod registry;

use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};

use noise_ditch::config::{DspConfig, FRAME_SIZE, INTERNAL_SAMPLE_RATE};
use noise_ditch::dsp::NoiseBlockerPipeline;
use noise_ditch::resample::StreamingResampler;
use noise_ditch::settings::load_apo_settings;

use crate::com_types::{
    inspect_float_media_type, APO_CONNECTION_DESCRIPTOR, APO_CONNECTION_PROPERTY,
    APO_FLAG_DEFAULT, APO_FLAG_INPLACE, APO_REG_PROPERTIES, APOERR_ALREADY_UNLOCKED,
    APOERR_APO_LOCKED, APOERR_FORMAT_NOT_SUPPORTED, APOERR_NUM_CONNECTIONS_INVALID, BOOL,
    BUFFER_SILENT, BUFFER_VALID, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION,
    CLSID_NOISE_DITCH_APO, E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, GUID, HRESULT,
    IAudioMediaType, IAudioProcessingObjectConfigurationVtbl, IAudioProcessingObjectRTVtbl,
    IAudioProcessingObjectVtbl, IAudioSystemEffects3Vtbl, IClassFactoryVtbl,
    IID_IAUDIO_PROCESSING_OBJECT, IID_IAUDIO_PROCESSING_OBJECT_CONFIGURATION,
    IID_IAUDIO_PROCESSING_OBJECT_RT, IID_IAUDIO_SYSTEM_EFFECTS, IID_IAUDIO_SYSTEM_EFFECTS2,
    IID_IAUDIO_SYSTEM_EFFECTS3, IID_ICLASS_FACTORY, IID_IUNKNOWN, S_FALSE, S_OK,
};

#[cfg(windows)]
use windows_sys::Win32::Foundation::{HMODULE, TRUE};
#[cfg(windows)]
use windows_sys::Win32::System::Com::CoTaskMemAlloc;
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls;

const DLL_PROCESS_ATTACH: u32 = 1;

static DLL_HANDLE: AtomicIsize = AtomicIsize::new(0);
static LIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);
static SERVER_LOCKS: AtomicU32 = AtomicU32::new(0);
static FIRST_PROCESS_LOGGED: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

/// Appends one lifecycle line to `C:\ProgramData\NoiseDitch\apo-status.log`
/// (only called on setup/teardown/first-frame — NEVER per-frame on the real-time path).
fn log_lifecycle(msg: &str) {
    use std::io::Write;
    let path = std::env::var("ProgramData")
        .map(|pd| std::path::PathBuf::from(pd).join("NoiseDitch").join("apo-status.log"))
        .unwrap_or_else(|_| std::path::PathBuf::from("C:\\ProgramData\\NoiseDitch\\apo-status.log"));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{msg}");
    }
}

/// Internal pre-allocated DSP state owned by one `NoiseDitchApoCom` instance.
struct ApoCore {
    dsp_cfg: DspConfig,
    locked: bool,
    sample_rate: u32,
    channels: usize,
    pipeline: Option<NoiseBlockerPipeline>,
    in_resampler: Option<StreamingResampler>,
    out_resampler: Option<StreamingResampler>,

    // Pre-allocated steady-state buffers (zero heap allocations inside APOProcess)
    mono_in: Vec<f32>,
    in_48k_scratch: Vec<f32>,
    in_48k_fifo: VecDeque<f32>,
    out_scratch: Vec<f32>,
    out_fifo: VecDeque<f32>,
    frame_in: [f32; FRAME_SIZE],
    frame_out: [f32; FRAME_SIZE],
}

impl ApoCore {
    fn new() -> Self {
        let dsp_cfg = load_apo_settings().dsp;
        Self {
            dsp_cfg,
            locked: false,
            sample_rate: INTERNAL_SAMPLE_RATE,
            channels: 1,
            pipeline: None,
            in_resampler: None,
            out_resampler: None,
            mono_in: Vec::new(),
            in_48k_scratch: Vec::new(),
            in_48k_fifo: VecDeque::new(),
            out_scratch: Vec::new(),
            out_fifo: VecDeque::new(),
            frame_in: [0.0; FRAME_SIZE],
            frame_out: [0.0; FRAME_SIZE],
        }
    }

    fn lock(&mut self, sample_rate: u32, channels: usize, max_frames: usize) {
        // Reload ProgramData settings whenever audiodg.exe locks a new capture stream.
        self.dsp_cfg = load_apo_settings().dsp;
        self.sample_rate = sample_rate;
        self.channels = channels.max(1);
        self.pipeline = Some(NoiseBlockerPipeline::new(self.dsp_cfg.clone()));
        self.in_resampler = Some(StreamingResampler::new(sample_rate, INTERNAL_SAMPLE_RATE));
        self.out_resampler = Some(StreamingResampler::new(INTERNAL_SAMPLE_RATE, sample_rate));

        let cap = max_frames.max(2048);
        let cap_48k = ((cap as u64 * INTERNAL_SAMPLE_RATE as u64) / sample_rate.max(1) as u64)
            as usize
            + FRAME_SIZE * 4;

        self.mono_in = Vec::with_capacity(cap);
        self.in_48k_scratch = Vec::with_capacity(cap_48k);
        self.in_48k_fifo = VecDeque::with_capacity(cap_48k * 2);
        self.out_scratch = Vec::with_capacity(cap * 2);
        self.out_fifo = VecDeque::with_capacity(cap * 4);

        // Pre-fill 1 frame (10 ms) of initial silence when sample rate != 48 kHz
        // so non-48 kHz packet boundaries (e.g. 44.1 kHz / 8 kHz) never underrun.
        if sample_rate != INTERNAL_SAMPLE_RATE {
            let prefill = (sample_rate as usize / 100).max(16);
            for _ in 0..prefill {
                self.out_fifo.push_back(0.0);
            }
        }
        self.locked = true;
    }

    fn unlock(&mut self) {
        self.locked = false;
        self.in_48k_fifo.clear();
        self.out_fifo.clear();
    }

    fn reset(&mut self) {
        self.in_48k_fifo.clear();
        self.out_fifo.clear();
        if self.locked {
            let sr = self.sample_rate;
            let ch = self.channels;
            let cap = self.mono_in.capacity().max(2048);
            self.lock(sr, ch, cap);
        }
    }

    /// Real-time audio processing (called inside `audiodg.exe`, zero heap allocations).
    fn process_realtime(
        &mut self,
        in_buf: &[f32],
        out_buf: &mut [f32],
        frames: usize,
        in_silent: bool,
    ) {
        if !self.locked || frames == 0 {
            return;
        }
        let ch = self.channels;
        let expected_samples = frames.saturating_mul(ch);
        if in_buf.len() < expected_samples || out_buf.len() < expected_samples {
            return;
        }

        // Fast bypass path
        if self.dsp_cfg.bypass {
            if in_silent {
                out_buf[..expected_samples].fill(0.0);
            } else if in_buf.as_ptr() != out_buf.as_ptr() {
                out_buf[..expected_samples].copy_from_slice(&in_buf[..expected_samples]);
            }
            return;
        }

        let (Some(pipeline), Some(in_rs), Some(out_rs)) = (
            self.pipeline.as_mut(),
            self.in_resampler.as_mut(),
            self.out_resampler.as_mut(),
        ) else {
            return;
        };

        // 1. Mix interleaved input channels to mono f32
        self.mono_in.clear();
        if in_silent {
            for _ in 0..frames {
                if self.mono_in.len() < self.mono_in.capacity() {
                    self.mono_in.push(0.0);
                }
            }
        } else {
            let inv_ch = 1.0 / (ch as f32);
            for frame in in_buf[..expected_samples].chunks_exact(ch) {
                let sum: f32 = frame.iter().copied().sum();
                if self.mono_in.len() < self.mono_in.capacity() {
                    self.mono_in.push(sum * inv_ch);
                }
            }
        }

        // 2. Resample to 48 kHz mono (zero-cost copy when already 48 kHz)
        self.in_48k_scratch.clear();
        in_rs.process(&self.mono_in, &mut self.in_48k_scratch);
        for &s in &self.in_48k_scratch {
            self.in_48k_fifo.push_back(s);
        }

        // 3. Process complete 480-sample (10 ms) frames through RNNoise + Near-Field Gate
        while self.in_48k_fifo.len() >= FRAME_SIZE {
            for slot in self.frame_in.iter_mut() {
                *slot = self.in_48k_fifo.pop_front().unwrap_or(0.0);
            }
            pipeline.process_frame(&self.frame_in, &mut self.frame_out);

            self.out_scratch.clear();
            out_rs.process(&self.frame_out, &mut self.out_scratch);
            for &s in &self.out_scratch {
                self.out_fifo.push_back(s);
            }
        }

        // 4. Write exact `frames` mono samples back to interleaved output channels
        for frame_out in out_buf[..expected_samples].chunks_exact_mut(ch) {
            let s = self.out_fifo.pop_front().unwrap_or(0.0);
            for slot in frame_out.iter_mut() {
                *slot = s;
            }
        }
    }
}

#[allow(non_snake_case)]
#[repr(C)]
struct IUnknownVtbl {
    QueryInterface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
    Release: unsafe extern "system" fn(*mut c_void) -> u32,
}

/// Multi-interface COM object implementing all required Windows Capture APO interfaces
/// with full COM Aggregation support (required by Windows `audiodg.exe`).
#[repr(C)]
struct NoiseDitchApoCom {
    vtable_nd_unk: *const IUnknownVtbl, // Non-delegating IUnknown (returned to outer aggregator)
    vtable_apo: *const IAudioProcessingObjectVtbl,
    vtable_cfg: *const IAudioProcessingObjectConfigurationVtbl,
    vtable_rt: *const IAudioProcessingObjectRTVtbl,
    vtable_fx: *const IAudioSystemEffects3Vtbl,
    outer_unk: *mut c_void, // Non-owning pointer to outer aggregator's IUnknown (null if standalone)
    ref_count: AtomicU32,
    inner: UnsafeCell<ApoCore>,
}

impl NoiseDitchApoCom {
    fn new_boxed(outer_unk: *mut c_void) -> *mut Self {
        LIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
        Box::into_raw(Box::new(Self {
            vtable_nd_unk: &ND_UNK_VTBL,
            vtable_apo: &APO_VTBL,
            vtable_cfg: &CFG_VTBL,
            vtable_rt: &RT_VTBL,
            vtable_fx: &FX_VTBL,
            outer_unk,
            ref_count: AtomicU32::new(1),
            inner: UnsafeCell::new(ApoCore::new()),
        }))
    }

    unsafe fn from_nd_unk(this: *mut c_void) -> *mut Self {
        this as *mut Self
    }

    unsafe fn from_apo(this: *mut c_void) -> *mut Self {
        this.byte_sub(offset_of!(Self, vtable_apo)) as *mut Self
    }

    unsafe fn from_cfg(this: *mut c_void) -> *mut Self {
        this.byte_sub(offset_of!(Self, vtable_cfg)) as *mut Self
    }

    unsafe fn from_rt(this: *mut c_void) -> *mut Self {
        this.byte_sub(offset_of!(Self, vtable_rt)) as *mut Self
    }

    unsafe fn from_fx(this: *mut c_void) -> *mut Self {
        this.byte_sub(offset_of!(Self, vtable_fx)) as *mut Self
    }

    /// Non-delegating QueryInterface: always resolves inner interfaces and increments inner refcount.
    unsafe fn nd_query_interface(
        obj: *mut Self,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if ppv.is_null() {
            return E_POINTER;
        }
        *ppv = null_mut();
        if riid.is_null() {
            return E_INVALIDARG;
        }
        let iid = *riid;
        let ptr = if iid == IID_IUNKNOWN {
            core::ptr::addr_of_mut!((*obj).vtable_nd_unk) as *mut c_void
        } else if iid == IID_IAUDIO_PROCESSING_OBJECT {
            core::ptr::addr_of_mut!((*obj).vtable_apo) as *mut c_void
        } else if iid == IID_IAUDIO_PROCESSING_OBJECT_CONFIGURATION {
            core::ptr::addr_of_mut!((*obj).vtable_cfg) as *mut c_void
        } else if iid == IID_IAUDIO_PROCESSING_OBJECT_RT {
            core::ptr::addr_of_mut!((*obj).vtable_rt) as *mut c_void
        } else if iid == IID_IAUDIO_SYSTEM_EFFECTS
            || iid == IID_IAUDIO_SYSTEM_EFFECTS2
            || iid == IID_IAUDIO_SYSTEM_EFFECTS3
        {
            core::ptr::addr_of_mut!((*obj).vtable_fx) as *mut c_void
        } else {
            log_lifecycle(&format!(
                "nd_QI MISS: {:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
                iid.data1,
                iid.data2,
                iid.data3,
                iid.data4[0],
                iid.data4[1],
                iid.data4[2],
                iid.data4[3],
                iid.data4[4],
                iid.data4[5],
                iid.data4[6],
                iid.data4[7]
            ));
            return E_NOINTERFACE;
        };

        log_lifecycle(&format!(
            "nd_QI HIT:  {:08X}-{:04X}-{:04X}",
            iid.data1, iid.data2, iid.data3
        ));
        Self::nd_add_ref(obj);
        *ppv = ptr;
        S_OK
    }

    unsafe fn nd_add_ref(obj: *mut Self) -> u32 {
        (*obj).ref_count.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe fn nd_release(obj: *mut Self) -> u32 {
        let prev = (*obj).ref_count.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            core::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(obj));
            LIVE_OBJECTS.fetch_sub(1, Ordering::Relaxed);
            0
        } else {
            prev - 1
        }
    }

    /// Delegating IUnknown methods used by APO/Config/RT/FX interfaces.
    unsafe fn query_interface(obj: *mut Self, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
        let outer = (*obj).outer_unk;
        if !outer.is_null() {
            let vtbl = *(outer as *const *const IUnknownVtbl);
            ((*vtbl).QueryInterface)(outer, riid, ppv)
        } else {
            Self::nd_query_interface(obj, riid, ppv)
        }
    }

    unsafe fn add_ref(obj: *mut Self) -> u32 {
        let outer = (*obj).outer_unk;
        if !outer.is_null() {
            let vtbl = *(outer as *const *const IUnknownVtbl);
            ((*vtbl).AddRef)(outer)
        } else {
            Self::nd_add_ref(obj)
        }
    }

    unsafe fn release(obj: *mut Self) -> u32 {
        let outer = (*obj).outer_unk;
        if !outer.is_null() {
            let vtbl = *(outer as *const *const IUnknownVtbl);
            ((*vtbl).Release)(outer)
        } else {
            Self::nd_release(obj)
        }
    }
}

// --- Non-delegating IUnknown thunks (for COM aggregation outer object) ---

unsafe extern "system" fn nd_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    NoiseDitchApoCom::nd_query_interface(NoiseDitchApoCom::from_nd_unk(this), riid, ppv)
}
unsafe extern "system" fn nd_addref(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::nd_add_ref(NoiseDitchApoCom::from_nd_unk(this))
}
unsafe extern "system" fn nd_release(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::nd_release(NoiseDitchApoCom::from_nd_unk(this))
}

static ND_UNK_VTBL: IUnknownVtbl = IUnknownVtbl {
    QueryInterface: nd_qi,
    AddRef: nd_addref,
    Release: nd_release,
};

// --- IUnknown thunks for each embedded interface pointer ---

unsafe extern "system" fn apo_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    NoiseDitchApoCom::query_interface(NoiseDitchApoCom::from_apo(this), riid, ppv)
}
unsafe extern "system" fn apo_addref(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::add_ref(NoiseDitchApoCom::from_apo(this))
}
unsafe extern "system" fn apo_release(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::release(NoiseDitchApoCom::from_apo(this))
}

unsafe extern "system" fn cfg_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    NoiseDitchApoCom::query_interface(NoiseDitchApoCom::from_cfg(this), riid, ppv)
}
unsafe extern "system" fn cfg_addref(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::add_ref(NoiseDitchApoCom::from_cfg(this))
}
unsafe extern "system" fn cfg_release(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::release(NoiseDitchApoCom::from_cfg(this))
}

unsafe extern "system" fn rt_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    NoiseDitchApoCom::query_interface(NoiseDitchApoCom::from_rt(this), riid, ppv)
}
unsafe extern "system" fn rt_addref(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::add_ref(NoiseDitchApoCom::from_rt(this))
}
unsafe extern "system" fn rt_release(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::release(NoiseDitchApoCom::from_rt(this))
}

unsafe extern "system" fn fx_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    NoiseDitchApoCom::query_interface(NoiseDitchApoCom::from_fx(this), riid, ppv)
}
unsafe extern "system" fn fx_addref(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::add_ref(NoiseDitchApoCom::from_fx(this))
}
unsafe extern "system" fn fx_release(this: *mut c_void) -> u32 {
    NoiseDitchApoCom::release(NoiseDitchApoCom::from_fx(this))
}

// --- IAudioProcessingObject methods ---

unsafe extern "system" fn apo_reset(this: *mut c_void) -> HRESULT {
    let obj = NoiseDitchApoCom::from_apo(this);
    let _ = catch_unwind(AssertUnwindSafe(|| {
        (*(*obj).inner.get()).reset();
    }));
    S_OK
}

unsafe extern "system" fn apo_get_latency(_this: *mut c_void, p_time: *mut i64) -> HRESULT {
    if p_time.is_null() {
        return E_POINTER;
    }
    // 20 ms total algorithmic latency (10 ms RNNoise frame + 10 ms gate lookahead) in 100-ns HNSTIME units
    *p_time = 200_000;
    S_OK
}

unsafe extern "system" fn apo_get_reg_props(
    _this: *mut c_void,
    pp_props: *mut *mut APO_REG_PROPERTIES,
) -> HRESULT {
    if pp_props.is_null() {
        return E_POINTER;
    }
    *pp_props = null_mut();

    #[cfg(windows)]
    let mem = CoTaskMemAlloc(size_of::<APO_REG_PROPERTIES>()) as *mut APO_REG_PROPERTIES;
    #[cfg(not(windows))]
    let mem: *mut APO_REG_PROPERTIES = null_mut();

    if mem.is_null() {
        return E_OUTOFMEMORY;
    }

    let mut props: APO_REG_PROPERTIES = core::mem::zeroed();
    props.clsid = CLSID_NOISE_DITCH_APO;
    props.Flags = APO_FLAG_INPLACE | APO_FLAG_DEFAULT;
    write_utf16_fixed(&mut props.szFriendlyName, "Noise Ditch Capture APO");
    write_utf16_fixed(&mut props.szCopyrightInfo, "Noise Ditch Open Source (MIT/Apache-2.0)");
    props.u32MajorVersion = 1;
    props.u32MinorVersion = 0;
    props.u32MinInputConnections = 1;
    props.u32MaxInputConnections = 1;
    props.u32MinOutputConnections = 1;
    props.u32MaxOutputConnections = 1;
    props.u32MaxInstances = u32::MAX;
    props.u32NumAPOInterfaces = 1;
    props.iidAPOInterfaceList[0] = IID_IAUDIO_PROCESSING_OBJECT;

    mem.write(props);
    *pp_props = mem;
    log_lifecycle("GetRegistrationProperties: OK");
    S_OK
}

unsafe extern "system" fn apo_initialize(
    this: *mut c_void,
    _cb_data_size: u32,
    _pby_data: *const u8,
) -> HRESULT {
    let obj = NoiseDitchApoCom::from_apo(this);
    let _ = catch_unwind(AssertUnwindSafe(|| {
        (*(*obj).inner.get()).dsp_cfg = load_apo_settings().dsp;
        log_lifecycle("Initialize: OK");
    }));
    S_OK
}

unsafe extern "system" fn apo_is_format_supported(
    _this: *mut c_void,
    p_opposite: *mut IAudioMediaType,
    p_requested: *mut IAudioMediaType,
    pp_supported: *mut *mut IAudioMediaType,
) -> HRESULT {
    if pp_supported.is_null() || p_requested.is_null() {
        return E_POINTER;
    }
    *pp_supported = null_mut();

    let Some((req_rate, req_ch)) = inspect_float_media_type(p_requested) else {
        log_lifecycle("IsFormatSupported: rejected non-float requested format");
        return APOERR_FORMAT_NOT_SUPPORTED;
    };

    if !p_opposite.is_null() {
        // Opposite side may be float or integer PCM; validate rate/channels match.
        let opp_wfx = if !(*p_opposite).vtbl.is_null() {
            ((*(*p_opposite).vtbl).GetAudioFormat)(p_opposite as *mut c_void)
        } else {
            core::ptr::null()
        };
        if !opp_wfx.is_null() {
            let opp_rate = (*opp_wfx).nSamplesPerSec;
            let opp_ch = (*opp_wfx).nChannels as usize;
            if req_rate != opp_rate || req_ch != opp_ch {
                if inspect_float_media_type(p_opposite).is_some() {
                    ((*(*p_opposite).vtbl).AddRef)(p_opposite as *mut c_void);
                    *pp_supported = p_opposite;
                    return S_FALSE;
                }
                return APOERR_FORMAT_NOT_SUPPORTED;
            }
        }
    }

    ((*(*p_requested).vtbl).AddRef)(p_requested as *mut c_void);
    *pp_supported = p_requested;
    S_OK
}

unsafe extern "system" fn apo_get_input_channel_count(
    this: *mut c_void,
    pu32_channel_count: *mut u32,
) -> HRESULT {
    if pu32_channel_count.is_null() {
        return E_POINTER;
    }
    let obj = NoiseDitchApoCom::from_apo(this);
    *pu32_channel_count = (*(*obj).inner.get()).channels as u32;
    S_OK
}

// --- IAudioProcessingObjectConfiguration methods ---

unsafe extern "system" fn cfg_lock_for_process(
    this: *mut c_void,
    num_in: u32,
    pp_in: *const *const APO_CONNECTION_DESCRIPTOR,
    num_out: u32,
    pp_out: *const *const APO_CONNECTION_DESCRIPTOR,
) -> HRESULT {
    let obj = NoiseDitchApoCom::from_cfg(this);
    let core = &mut *(*obj).inner.get();
    if core.locked {
        return APOERR_APO_LOCKED;
    }
    if num_in != 1 || num_out != 1 {
        return APOERR_NUM_CONNECTIONS_INVALID;
    }
    if pp_in.is_null() || pp_out.is_null() || (*pp_in).is_null() || (*pp_out).is_null() {
        return E_POINTER;
    }

    let in_desc = &**pp_in;
    let out_desc = &**pp_out;
    let Some((in_rate, in_ch)) = inspect_float_media_type(in_desc.pFormat) else {
        return APOERR_FORMAT_NOT_SUPPORTED;
    };
    let Some((out_rate, out_ch)) = inspect_float_media_type(out_desc.pFormat) else {
        return APOERR_FORMAT_NOT_SUPPORTED;
    };
    if in_rate != out_rate || in_ch != out_ch {
        return APOERR_FORMAT_NOT_SUPPORTED;
    }

    let max_frames = in_desc.u32MaxFrameCount.max(out_desc.u32MaxFrameCount) as usize;
    let res = catch_unwind(AssertUnwindSafe(|| {
        core.lock(in_rate, in_ch, max_frames);
        FIRST_PROCESS_LOGGED.store(false, Ordering::Relaxed);
        log_lifecycle(&format!(
            "LockForProcess: OK ({in_rate} Hz, {in_ch} ch, max_frames={max_frames})"
        ));
    }));
    if res.is_ok() { S_OK } else { E_INVALIDARG }
}

unsafe extern "system" fn cfg_unlock_for_process(this: *mut c_void) -> HRESULT {
    let obj = NoiseDitchApoCom::from_cfg(this);
    let core = &mut *(*obj).inner.get();
    if !core.locked {
        return APOERR_ALREADY_UNLOCKED;
    }
    core.unlock();
    S_OK
}

// --- IAudioProcessingObjectRT methods (real-time audio thread inside audiodg.exe) ---

unsafe extern "system" fn rt_apo_process(
    this: *mut c_void,
    num_in: u32,
    pp_in: *const *const APO_CONNECTION_PROPERTY,
    num_out: u32,
    pp_out: *const *mut APO_CONNECTION_PROPERTY,
) {
    if num_in == 0 || num_out == 0 || pp_in.is_null() || pp_out.is_null() {
        return;
    }
    let in_prop_ptr = *pp_in;
    let out_prop_ptr = *pp_out;
    if in_prop_ptr.is_null() || out_prop_ptr.is_null() {
        return;
    }

    let obj = NoiseDitchApoCom::from_rt(this);
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let core = &mut *(*obj).inner.get();
        let in_prop = &*in_prop_ptr;
        let out_prop = &mut *out_prop_ptr;

        let frames = in_prop.u32ValidFrameCount as usize;
        out_prop.u32ValidFrameCount = in_prop.u32ValidFrameCount;

        if frames == 0 || in_prop.pBuffer == 0 || out_prop.pBuffer == 0 {
            out_prop.u32BufferFlags = BUFFER_SILENT;
            return;
        }

        let total_samples = frames.saturating_mul(core.channels);
        let in_slice = core::slice::from_raw_parts(in_prop.pBuffer as *const f32, total_samples);
        let out_slice =
            core::slice::from_raw_parts_mut(out_prop.pBuffer as *mut f32, total_samples);
        let in_silent = in_prop.u32BufferFlags == BUFFER_SILENT;

        core.process_realtime(in_slice, out_slice, frames, in_silent);
        out_prop.u32BufferFlags = BUFFER_VALID;
        if !FIRST_PROCESS_LOGGED.swap(true, Ordering::Relaxed) {
            log_lifecycle(&format!("APOProcess: ACTIVE (first callback {frames} frames)"));
        }
    }));
}

unsafe extern "system" fn rt_calc_input_frames(_this: *mut c_void, output_frame_count: u32) -> u32 {
    output_frame_count
}

unsafe extern "system" fn rt_calc_output_frames(_this: *mut c_void, input_frame_count: u32) -> u32 {
    input_frame_count
}

// --- IAudioSystemEffects2 / IAudioSystemEffects3 methods ---

unsafe extern "system" fn fx_get_effects_list(
    _this: *mut c_void,
    pp_effects_ids: *mut *mut GUID,
    pc_effects: *mut u32,
    _event: *mut c_void,
) -> HRESULT {
    if pp_effects_ids.is_null() || pc_effects.is_null() {
        return E_POINTER;
    }
    *pp_effects_ids = null_mut();
    *pc_effects = 0;
    log_lifecycle("GetEffectsList: OK (0)");
    S_OK
}

unsafe extern "system" fn fx_get_controllable_effects_list(
    _this: *mut c_void,
    pp_effects: *mut *mut c_void,
    pc_effects: *mut u32,
    _event: *mut c_void,
) -> HRESULT {
    if pp_effects.is_null() || pc_effects.is_null() {
        return E_POINTER;
    }
    *pp_effects = null_mut();
    *pc_effects = 0;
    log_lifecycle("GetControllableSystemEffectsList: OK (0)");
    S_OK
}

unsafe extern "system" fn fx_set_effect_state(
    _this: *mut c_void,
    _effect_id: GUID,
    _state: u32,
) -> HRESULT {
    log_lifecycle("SetAudioSystemEffectState: OK");
    S_OK
}

// --- Static Vtables ---

static APO_VTBL: IAudioProcessingObjectVtbl = IAudioProcessingObjectVtbl {
    QueryInterface: apo_qi,
    AddRef: apo_addref,
    Release: apo_release,
    Reset: apo_reset,
    GetLatency: apo_get_latency,
    GetRegistrationProperties: apo_get_reg_props,
    Initialize: apo_initialize,
    IsInputFormatSupported: apo_is_format_supported,
    IsOutputFormatSupported: apo_is_format_supported,
    GetInputChannelCount: apo_get_input_channel_count,
};

static CFG_VTBL: IAudioProcessingObjectConfigurationVtbl = IAudioProcessingObjectConfigurationVtbl {
    QueryInterface: cfg_qi,
    AddRef: cfg_addref,
    Release: cfg_release,
    LockForProcess: cfg_lock_for_process,
    UnlockForProcess: cfg_unlock_for_process,
};

static RT_VTBL: IAudioProcessingObjectRTVtbl = IAudioProcessingObjectRTVtbl {
    QueryInterface: rt_qi,
    AddRef: rt_addref,
    Release: rt_release,
    APOProcess: rt_apo_process,
    CalcInputFrames: rt_calc_input_frames,
    CalcOutputFrames: rt_calc_output_frames,
};

static FX_VTBL: IAudioSystemEffects3Vtbl = IAudioSystemEffects3Vtbl {
    QueryInterface: fx_qi,
    AddRef: fx_addref,
    Release: fx_release,
    GetEffectsList: fx_get_effects_list,
    GetControllableSystemEffectsList: fx_get_controllable_effects_list,
    SetAudioSystemEffectState: fx_set_effect_state,
};

// --- IClassFactory singleton ---

#[repr(C)]
struct ApoClassFactory {
    vtbl: *const IClassFactoryVtbl,
}

unsafe impl Sync for ApoClassFactory {}

static CLASS_FACTORY_VTBL: IClassFactoryVtbl = IClassFactoryVtbl {
    QueryInterface: cf_qi,
    AddRef: cf_addref,
    Release: cf_release,
    CreateInstance: cf_create_instance,
    LockServer: cf_lock_server,
};

static CLASS_FACTORY: ApoClassFactory = ApoClassFactory {
    vtbl: &CLASS_FACTORY_VTBL,
};

unsafe extern "system" fn cf_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if riid.is_null() {
        return E_INVALIDARG;
    }
    let iid = *riid;
    if iid == IID_IUNKNOWN || iid == IID_ICLASS_FACTORY {
        *ppv = this;
        S_OK
    } else {
        E_NOINTERFACE
    }
}

unsafe extern "system" fn cf_addref(_this: *mut c_void) -> u32 {
    2
}

unsafe extern "system" fn cf_release(_this: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn cf_create_instance(
    _this: *mut c_void,
    p_unk_outer: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if riid.is_null() {
        return E_INVALIDARG;
    }
    // COM aggregation rule: when aggregated (p_unk_outer != null), caller MUST request IID_IUnknown
    // and receives the inner non-delegating IUnknown.
    if !p_unk_outer.is_null() && *riid != IID_IUNKNOWN {
        log_lifecycle("CreateInstance: rejected non-IUnknown with outer");
        return CLASS_E_NOAGGREGATION;
    }
    let obj = NoiseDitchApoCom::new_boxed(p_unk_outer);
    let hr = NoiseDitchApoCom::nd_query_interface(obj, riid, ppv);
    NoiseDitchApoCom::nd_release(obj);
    log_lifecycle(&format!(
        "CreateInstance: aggregated={} hr=0x{:08X}",
        !p_unk_outer.is_null(),
        hr as u32
    ));
    hr
}

unsafe extern "system" fn cf_lock_server(_this: *mut c_void, f_lock: BOOL) -> HRESULT {
    if f_lock != 0 {
        SERVER_LOCKS.fetch_add(1, Ordering::Relaxed);
    } else {
        SERVER_LOCKS.fetch_sub(1, Ordering::Relaxed);
    }
    S_OK
}

// --- Standard COM DLL Exports ---

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn DllMain(
    hinst_dll: HMODULE,
    fdw_reason: u32,
    _lpv_reserved: *mut c_void,
) -> BOOL {
    if fdw_reason == DLL_PROCESS_ATTACH {
        DLL_HANDLE.store(hinst_dll as isize, Ordering::Release);
        DisableThreadLibraryCalls(hinst_dll);
    }
    TRUE
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    *ppv = null_mut();
    if rclsid.is_null() || riid.is_null() {
        return E_INVALIDARG;
    }
    if *rclsid != CLSID_NOISE_DITCH_APO {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    cf_qi(
        &CLASS_FACTORY as *const ApoClassFactory as *mut c_void,
        riid,
        ppv,
    )
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE_OBJECTS.load(Ordering::Acquire) == 0 && SERVER_LOCKS.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn DllRegisterServer() -> HRESULT {
    let hmod = DLL_HANDLE.load(Ordering::Acquire) as HMODULE;
    registry::register_apo_server(hmod)
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn DllUnregisterServer() -> HRESULT {
    registry::unregister_apo_server()
}

fn write_utf16_fixed(dst: &mut [u16], s: &str) {
    dst.fill(0);
    let max = dst.len().saturating_sub(1);
    for (slot, ch) in dst.iter_mut().take(max).zip(s.encode_utf16()) {
        *slot = ch;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com_types::{IAudioMediaTypeVtbl, WAVEFORMATEX, WAVE_FORMAT_IEEE_FLOAT};
    use std::f32::consts::PI;

    #[repr(C)]
    struct MockMediaType {
        vtbl: *const IAudioMediaTypeVtbl,
        wfx: WAVEFORMATEX,
        refs: AtomicU32,
    }

    unsafe extern "system" fn mt_qi(
        _this: *mut c_void,
        _riid: *const GUID,
        _ppv: *mut *mut c_void,
    ) -> HRESULT {
        E_NOINTERFACE
    }
    unsafe extern "system" fn mt_addref(this: *mut c_void) -> u32 {
        (*(this as *mut MockMediaType))
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }
    unsafe extern "system" fn mt_release(this: *mut c_void) -> u32 {
        (*(this as *mut MockMediaType))
            .refs
            .fetch_sub(1, Ordering::Relaxed)
            - 1
    }
    unsafe extern "system" fn mt_is_compressed(_this: *mut c_void, out: *mut BOOL) -> HRESULT {
        *out = 0;
        S_OK
    }
    unsafe extern "system" fn mt_is_equal(
        _this: *mut c_void,
        _other: *mut c_void,
        _flags: *mut u32,
    ) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn mt_get_fmt(this: *mut c_void) -> *const WAVEFORMATEX {
        core::ptr::addr_of!((*(this as *mut MockMediaType)).wfx)
    }
    unsafe extern "system" fn mt_get_uncomp(_this: *mut c_void, _out: *mut c_void) -> HRESULT {
        S_OK
    }

    static MOCK_MT_VTBL: IAudioMediaTypeVtbl = IAudioMediaTypeVtbl {
        QueryInterface: mt_qi,
        AddRef: mt_addref,
        Release: mt_release,
        IsCompressedFormat: mt_is_compressed,
        IsEqual: mt_is_equal,
        GetAudioFormat: mt_get_fmt,
        GetUncompressedAudioFormat: mt_get_uncomp,
    };

    fn make_mock_mt(rate: u32, channels: u16) -> MockMediaType {
        MockMediaType {
            vtbl: &MOCK_MT_VTBL,
            wfx: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
                nChannels: channels,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * (channels as u32) * 4,
                nBlockAlign: channels * 4,
                wBitsPerSample: 32,
                cbSize: 0,
            },
            refs: AtomicU32::new(1),
        }
    }

    #[test]
    fn com_factory_query_interfaces_and_process_48khz_and_8khz() {
        unsafe {
            // 1. Obtain IClassFactory via DllGetClassObject
            let mut cf_ptr: *mut c_void = null_mut();
            assert_eq!(
                DllGetClassObject(&CLSID_NOISE_DITCH_APO, &IID_ICLASS_FACTORY, &mut cf_ptr),
                S_OK
            );
            assert!(!cf_ptr.is_null());

            // 2. Create NoiseDitchApo via IClassFactory::CreateInstance
            let cf_vtbl = *(cf_ptr as *const *const IClassFactoryVtbl);
            let mut apo_ptr: *mut c_void = null_mut();
            assert_eq!(
                ((*cf_vtbl).CreateInstance)(
                    cf_ptr,
                    null_mut(),
                    &IID_IAUDIO_PROCESSING_OBJECT,
                    &mut apo_ptr
                ),
                S_OK
            );
            assert!(!apo_ptr.is_null());

            // 3. Query all secondary interfaces (Config, RT, SystemEffects2)
            let apo_vtbl = *(apo_ptr as *const *const IAudioProcessingObjectVtbl);
            let mut cfg_ptr: *mut c_void = null_mut();
            let mut rt_ptr: *mut c_void = null_mut();
            let mut fx_ptr: *mut c_void = null_mut();
            assert_eq!(
                ((*apo_vtbl).QueryInterface)(
                    apo_ptr,
                    &IID_IAUDIO_PROCESSING_OBJECT_CONFIGURATION,
                    &mut cfg_ptr
                ),
                S_OK
            );
            assert_eq!(
                ((*apo_vtbl).QueryInterface)(apo_ptr, &IID_IAUDIO_PROCESSING_OBJECT_RT, &mut rt_ptr),
                S_OK
            );
            assert_eq!(
                ((*apo_vtbl).QueryInterface)(apo_ptr, &IID_IAUDIO_SYSTEM_EFFECTS2, &mut fx_ptr),
                S_OK
            );

            // Verify latency reports 20 ms (200_000 HNSTIME)
            let mut latency = 0i64;
            assert_eq!(((*apo_vtbl).GetLatency)(apo_ptr, &mut latency), S_OK);
            assert_eq!(latency, 200_000);

            // 4. Test LockForProcess -> APOProcess -> UnlockForProcess at 48 kHz mono AND 8 kHz mono
            let cfg_vtbl = *(cfg_ptr as *const *const IAudioProcessingObjectConfigurationVtbl);
            let rt_vtbl = *(rt_ptr as *const *const IAudioProcessingObjectRTVtbl);

            for &(rate, chunk_frames) in &[(48_000u32, 480usize), (8_000u32, 80usize)] {
                let mut mt = make_mock_mt(rate, 1);
                let mut supported: *mut IAudioMediaType = null_mut();
                assert_eq!(
                    ((*apo_vtbl).IsInputFormatSupported)(
                        apo_ptr,
                        null_mut(),
                        &mut mt as *mut MockMediaType as *mut IAudioMediaType,
                        &mut supported
                    ),
                    S_OK
                );
                assert!(!supported.is_null());

                let desc = APO_CONNECTION_DESCRIPTOR {
                    Type: 0,
                    pBuffer: 0,
                    u32MaxFrameCount: chunk_frames as u32,
                    pFormat: &mut mt as *mut MockMediaType as *mut IAudioMediaType,
                    u32Signature: 0,
                };
                let desc_ptr: *const APO_CONNECTION_DESCRIPTOR = &desc;
                assert_eq!(
                    ((*cfg_vtbl).LockForProcess)(cfg_ptr, 1, &desc_ptr, 1, &desc_ptr),
                    S_OK
                );

                // Feed 10 frames (100 ms) of loud 440 Hz tone in-place
                let mut buf = vec![0.0f32; chunk_frames];
                for f in 0..10 {
                    for (i, s) in buf.iter_mut().enumerate() {
                        let t = (f * chunk_frames + i) as f32 / rate as f32;
                        *s = (2.0 * PI * 440.0 * t).sin() * 0.25;
                    }
                    let in_prop = APO_CONNECTION_PROPERTY {
                        pBuffer: buf.as_ptr() as usize,
                        u32ValidFrameCount: chunk_frames as u32,
                        u32BufferFlags: BUFFER_VALID,
                        u32Signature: 0,
                    };
                    let mut out_prop = APO_CONNECTION_PROPERTY {
                        pBuffer: buf.as_mut_ptr() as usize,
                        u32ValidFrameCount: 0,
                        u32BufferFlags: 0,
                        u32Signature: 0,
                    };
                    let in_ptr: *const APO_CONNECTION_PROPERTY = &in_prop;
                    let out_ptr: *mut APO_CONNECTION_PROPERTY = &mut out_prop;
                    ((*rt_vtbl).APOProcess)(rt_ptr, 1, &in_ptr, 1, &out_ptr);
                    assert_eq!(out_prop.u32ValidFrameCount, chunk_frames as u32);
                    assert_eq!(out_prop.u32BufferFlags, BUFFER_VALID);
                    assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
                }

                assert_eq!(((*cfg_vtbl).UnlockForProcess)(cfg_ptr), S_OK);
            }

            // 5. Release all interfaces and verify clean teardown
            ((*fx_vtbl_of(fx_ptr)).Release)(fx_ptr);
            ((*rt_vtbl).Release)(rt_ptr);
            ((*cfg_vtbl).Release)(cfg_ptr);
            assert_eq!(((*apo_vtbl).Release)(apo_ptr), 0);
            assert_eq!(DllCanUnloadNow(), S_OK);
        }
    }

    #[test]
    fn com_aggregation_supports_audiodg_outer_unknown() {
        #[repr(C)]
        struct MockOuter {
            vtbl: *const IUnknownVtbl,
            delegated_addrefs: AtomicU32,
        }
        unsafe extern "system" fn outer_qi(
            _this: *mut c_void,
            _riid: *const GUID,
            _ppv: *mut *mut c_void,
        ) -> HRESULT {
            E_NOINTERFACE
        }
        unsafe extern "system" fn outer_addref(this: *mut c_void) -> u32 {
            (*(this as *mut MockOuter))
                .delegated_addrefs
                .fetch_add(1, Ordering::Relaxed)
                + 1
        }
        unsafe extern "system" fn outer_release(this: *mut c_void) -> u32 {
            (*(this as *mut MockOuter))
                .delegated_addrefs
                .fetch_sub(1, Ordering::Relaxed)
                .saturating_sub(1)
        }
        static OUTER_VTBL: IUnknownVtbl = IUnknownVtbl {
            QueryInterface: outer_qi,
            AddRef: outer_addref,
            Release: outer_release,
        };

        unsafe {
            let mut outer = MockOuter {
                vtbl: &OUTER_VTBL,
                delegated_addrefs: AtomicU32::new(1),
            };
            let mut cf_ptr: *mut c_void = null_mut();
            assert_eq!(
                DllGetClassObject(&CLSID_NOISE_DITCH_APO, &IID_ICLASS_FACTORY, &mut cf_ptr),
                S_OK
            );
            let cf_vtbl = *(cf_ptr as *const *const IClassFactoryVtbl);

            // Aggregated creation with non-IUnknown must fail with CLASS_E_NOAGGREGATION
            let mut bad_ptr: *mut c_void = null_mut();
            assert_eq!(
                ((*cf_vtbl).CreateInstance)(
                    cf_ptr,
                    &mut outer as *mut MockOuter as *mut c_void,
                    &IID_IAUDIO_PROCESSING_OBJECT,
                    &mut bad_ptr
                ),
                CLASS_E_NOAGGREGATION
            );

            // Aggregated creation with IID_IUnknown returns inner non-delegating IUnknown
            let mut inner_unk: *mut c_void = null_mut();
            assert_eq!(
                ((*cf_vtbl).CreateInstance)(
                    cf_ptr,
                    &mut outer as *mut MockOuter as *mut c_void,
                    &IID_IUNKNOWN,
                    &mut inner_unk
                ),
                S_OK
            );
            assert!(!inner_unk.is_null());

            // Outer queries IAudioProcessingObject via inner non-delegating IUnknown
            let nd_vtbl = *(inner_unk as *const *const IUnknownVtbl);
            let mut apo_ptr: *mut c_void = null_mut();
            assert_eq!(
                ((*nd_vtbl).QueryInterface)(inner_unk, &IID_IAUDIO_PROCESSING_OBJECT, &mut apo_ptr),
                S_OK
            );
            assert!(!apo_ptr.is_null());

            // Calling AddRef on apo_ptr must delegate to outer!
            let apo_vtbl = *(apo_ptr as *const *const IAudioProcessingObjectVtbl);
            ((*apo_vtbl).AddRef)(apo_ptr);
            assert_eq!(outer.delegated_addrefs.load(Ordering::Relaxed), 2);
            ((*apo_vtbl).Release)(apo_ptr);
            assert_eq!(outer.delegated_addrefs.load(Ordering::Relaxed), 1);

            // Outer releases the inner references cleanly
            ((*nd_vtbl).Release)(inner_unk);
            assert_eq!(((*nd_vtbl).Release)(inner_unk), 0);
        }
    }

    unsafe fn fx_vtbl_of(p: *mut c_void) -> *const IAudioSystemEffects3Vtbl {
        *(p as *const *const IAudioSystemEffects3Vtbl)
    }
}
