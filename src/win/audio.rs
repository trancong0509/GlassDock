use serde::Serialize;
use std::ffi::c_void;
use windows::core::{GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};

#[derive(Debug, Clone, Serialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub icon_type: String, // "speaker" | "headphones" | "hdmi" | "bluetooth" | "enhancer"
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioState {
    pub volume: u32,
    pub muted: bool,
    pub devices: Vec<AudioDevice>,
    pub active_device_name: String,
}

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[repr(C)]
struct IPolicyConfigVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _pad: [*const c_void; 10], // slots 3..=12
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, u32) -> HRESULT,
}

#[repr(C)]
struct RawComObject {
    vtbl: *const IPolicyConfigVtbl,
}

#[link(name = "ole32")]
extern "system" {
    fn CoCreateInstance(
        rclsid: *const GUID,
        punkouter: *mut c_void,
        dwclscontext: u32,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
}

fn ensure_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn classify_device_icon(name: &str) -> String {
    let lower = name.to_lowercase();
    if lower.contains("headphone") || lower.contains("headset") || lower.contains("ear") || lower.contains("airpod") || lower.contains("buds") {
        "headphones".into()
    } else if lower.contains("bluetooth") || lower.contains("hands-free") {
        "bluetooth".into()
    } else if lower.contains("hdmi") || lower.contains("display") || lower.contains("nvidia") || lower.contains("amd high definition") || lower.contains("monitor") {
        "hdmi".into()
    } else if lower.contains("fxsound") || lower.contains("voicemeeter") || lower.contains("virtual") || lower.contains("steelseries") {
        "enhancer".into()
    } else {
        "speaker".into()
    }
}

fn device_id_string(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let pwstr = dev.GetId().ok()?;
        let s = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        s
    }
}

fn device_friendly_name(dev: &IMMDevice) -> String {
    unsafe {
        if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
            if let Ok(pv) = store.GetValue(&PKEY_Device_FriendlyName) {
                let s = pv.to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    "Audio Output".to_string()
}

pub fn get_audio_state() -> AudioState {
    ensure_com();
    unsafe {
        let Ok(enumerator): Result<IMMDeviceEnumerator, _> =
            windows::Win32::System::Com::CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return AudioState {
                volume: 50,
                muted: false,
                devices: Vec::new(),
                active_device_name: "Speakers".into(),
            };
        };

        let mut volume = 50u32;
        let mut muted = false;
        let mut default_id = String::new();
        let mut active_device_name = "Speakers".to_string();

        if let Ok(default_dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
            if let Some(id) = device_id_string(&default_dev) {
                default_id = id;
            }
            active_device_name = device_friendly_name(&default_dev);
            if let Ok(ep) = default_dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                if let Ok(scalar) = ep.GetMasterVolumeLevelScalar() {
                    volume = (scalar * 100.0).round().clamp(0.0, 100.0) as u32;
                }
                if let Ok(m) = ep.GetMute() {
                    muted = m.as_bool();
                }
            }
        }

        let mut devices = Vec::new();
        if let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            let count = collection.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(dev) = collection.Item(i) {
                    if let Some(id) = device_id_string(&dev) {
                        let name = device_friendly_name(&dev);
                        let is_default = id == default_id;
                        let icon_type = classify_device_icon(&name);
                        devices.push(AudioDevice {
                            id,
                            name,
                            icon_type,
                            is_default,
                        });
                    }
                }
            }
        }

        // Keep default device visible near top or preserve stable order
        devices.sort_by(|a, b| b.is_default.cmp(&a.is_default).then(a.name.cmp(&b.name)));

        AudioState {
            volume,
            muted,
            devices,
            active_device_name,
        }
    }
}

pub fn set_volume(percent: u32) -> bool {
    ensure_com();
    let clamped = (percent.min(100) as f32) / 100.0;
    unsafe {
        let Ok(enumerator): Result<IMMDeviceEnumerator, _> =
            windows::Win32::System::Com::CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(ep) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return false;
        };
        if percent > 0 {
            let _ = ep.SetMute(false, std::ptr::null());
        }
        ep.SetMasterVolumeLevelScalar(clamped, std::ptr::null()).is_ok()
    }
}

pub fn toggle_mute() -> bool {
    ensure_com();
    unsafe {
        let Ok(enumerator): Result<IMMDeviceEnumerator, _> =
            windows::Win32::System::Com::CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(dev) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(ep) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return false;
        };
        let currently_muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        ep.SetMute(!currently_muted, std::ptr::null()).is_ok()
    }
}

pub fn set_default_output_device(device_id: &str) -> bool {
    ensure_com();
    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut raw_ptr: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_POLICY_CONFIG,
            std::ptr::null_mut(),
            CLSCTX_ALL.0,
            &IID_POLICY_CONFIG,
            &mut raw_ptr,
        );
        if hr.is_err() || raw_ptr.is_null() {
            return false;
        }
        let obj = raw_ptr as *mut RawComObject;
        let vtbl = (*obj).vtbl;
        let mut ok = false;
        for role in [eConsole.0 as u32, eMultimedia.0 as u32, eCommunications.0 as u32] {
            let res = ((*vtbl).set_default_endpoint)(raw_ptr, PCWSTR(wide.as_ptr()), role);
            if res.is_ok() {
                ok = true;
            }
        }
        ((*vtbl).release)(raw_ptr);
        ok
    }
}
