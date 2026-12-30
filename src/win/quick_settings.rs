use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use windows::core::PCWSTR;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Networking::Connectivity::NetworkInformation;
use windows::Networking::NetworkOperators::{
    NetworkOperatorTetheringManager, TetheringOperationalState,
};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, POINT};
use windows::Win32::Graphics::Gdi::{
    GetDC, MonitorFromPoint, ReleaseDC, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::NetworkManagement::WiFi::{
    WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    wlan_intf_opcode_current_connection, WLAN_CONNECTION_ATTRIBUTES,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows::Win32::UI::ColorSystem::{GetDeviceGammaRamp, SetDeviceGammaRamp};

const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize)]
pub struct QuickSettingsState {
    pub wifi: bool,
    pub wifi_available: bool,
    pub wifi_ssid: String,
    pub bluetooth: bool,
    pub bluetooth_available: bool,
    pub airplane: bool,
    pub battery_saver: bool,
    pub battery_percent: u8,
    pub battery_charging: bool,
    pub has_battery: bool,
    pub night_light: bool,
    pub hotspot: bool,
    pub brightness: u32,
}

static NIGHT_LIGHT_ON: AtomicBool = AtomicBool::new(false);
static CACHED_BRIGHTNESS: AtomicU32 = AtomicU32::new(80);
static BRIGHTNESS_INITIALIZED: AtomicBool = AtomicBool::new(false);
static ORIGINAL_GAMMA_RAMP: Mutex<Option<[[u16; 256]; 3]>> = Mutex::new(None);
static BATTERY_SAVER_LOCAL: AtomicBool = AtomicBool::new(false);

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_airplane_mode() -> bool {
    unsafe {
        let subkey = to_wide(r"SYSTEM\CurrentControlSet\Control\RadioManagement\SystemRadioState");
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_ok() {
            let mut val: u32 = 0;
            let mut size: u32 = 4;
            let ok = RegQueryValueExW(
                hkey,
                PCWSTR::null(),
                None,
                None,
                Some(&mut val as *mut u32 as *mut u8),
                Some(&mut size),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if ok {
                return val == 1;
            }
        }
    }
    false
}

fn read_wifi_ssid() -> String {
    unsafe {
        let mut neg_ver: u32 = 0;
        let mut handle = windows::Win32::Foundation::HANDLE::default();
        if WlanOpenHandle(2, None, &mut neg_ver, &mut handle) != 0 {
            return String::new();
        }
        let mut list_ptr = std::ptr::null_mut();
        let mut ssid = String::new();
        if WlanEnumInterfaces(handle, None, &mut list_ptr) == 0 && !list_ptr.is_null() {
            let count = (*list_ptr).dwNumberOfItems;
            let items = std::slice::from_raw_parts((*list_ptr).InterfaceInfo.as_ptr(), count as usize);
            for iface in items {
                let mut data_size: u32 = 0;
                let mut data_ptr = std::ptr::null_mut();
                let res = WlanQueryInterface(
                    handle,
                    &iface.InterfaceGuid,
                    wlan_intf_opcode_current_connection,
                    None,
                    &mut data_size,
                    &mut data_ptr,
                    None,
                );
                if res == 0 && !data_ptr.is_null() {
                    let attrs = &*(data_ptr as *const WLAN_CONNECTION_ATTRIBUTES);
                    let dot11 = &attrs.wlanAssociationAttributes.dot11Ssid;
                    let len = (dot11.uSSIDLength as usize).min(dot11.ucSSID.len());
                    if len > 0 {
                        ssid = String::from_utf8_lossy(&dot11.ucSSID[..len]).to_string();
                    }
                    WlanFreeMemory(data_ptr);
                    if !ssid.is_empty() {
                        break;
                    }
                }
            }
            WlanFreeMemory(list_ptr as *const _);
        }
        let _ = WlanCloseHandle(handle, None);
        ssid
    }
}

fn read_radios() -> (bool, bool, bool, bool) {
    let mut wifi_on = false;
    let mut wifi_avail = false;
    let mut bt_on = false;
    let mut bt_avail = false;

    if let Ok(op) = Radio::GetRadiosAsync() {
        if let Ok(list) = op.get() {
            let count = list.Size().unwrap_or(0);
            for i in 0..count {
                if let Ok(r) = list.GetAt(i) {
                    let kind = r.Kind().unwrap_or(RadioKind::Other);
                    let state = r.State().unwrap_or(RadioState::Unknown);
                    match kind {
                        RadioKind::WiFi => {
                            wifi_avail = true;
                            if state == RadioState::On {
                                wifi_on = true;
                            }
                        }
                        RadioKind::Bluetooth => {
                            bt_avail = true;
                            if state == RadioState::On {
                                bt_on = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    (wifi_on, wifi_avail, bt_on, bt_avail)
}

fn read_hotspot_on() -> bool {
    if let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() {
        if let Ok(mgr) = NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile) {
            if let Ok(st) = mgr.TetheringOperationalState() {
                return st == TetheringOperationalState::On
                    || st == TetheringOperationalState::InTransition;
            }
        }
    }
    false
}

fn read_brightness_ddc() -> Option<u32> {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut count: u32 = 0;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
            return None;
        }
        let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons).is_err() {
            return None;
        }
        let mut min_b = 0u32;
        let mut cur_b = 0u32;
        let mut max_b = 0u32;
        let ok = GetMonitorBrightness(mons[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b) != 0;
        let _ = DestroyPhysicalMonitors(&mons);
        if ok && max_b > min_b {
            let pct = ((cur_b.saturating_sub(min_b)) as f64 / (max_b - min_b) as f64 * 100.0).round() as u32;
            return Some(pct.min(100));
        }
    }
    None
}

fn set_brightness_ddc(percent: u32) -> bool {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut count: u32 = 0;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
            return false;
        }
        let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons).is_err() {
            return false;
        }
        let mut min_b = 0u32;
        let mut cur_b = 0u32;
        let mut max_b = 100u32;
        let mut ok = false;
        if GetMonitorBrightness(mons[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b) != 0
            && max_b > min_b
        {
            let target = min_b + ((percent.min(100) as f64 / 100.0) * (max_b - min_b) as f64).round() as u32;
            ok = SetMonitorBrightness(mons[0].hPhysicalMonitor, target) != 0;
        }
        let _ = DestroyPhysicalMonitors(&mons);
        ok
    }
}

const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_0498;
const IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS: u32 = 0x0023_049C;

#[repr(C)]
#[derive(Default)]
struct DisplayBrightness {
    display_policy: u8,
    ac_brightness: u8,
    dc_brightness: u8,
}

/// Instant (<0.1ms) native kernel IOCTL read of laptop internal LCD brightness — ZERO PowerShell/WMI spawn!
fn read_brightness_lcd_ioctl() -> Option<u32> {
    unsafe {
        let lcd = to_wide(r"\\.\LCD");
        let handle = CreateFileW(
            PCWSTR(lcd.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()?;
        let mut db = DisplayBrightness::default();
        let mut bytes_ret: u32 = 0;
        let ok = DeviceIoControl(
            handle,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            None,
            0,
            Some((&mut db as *mut DisplayBrightness).cast()),
            std::mem::size_of::<DisplayBrightness>() as u32,
            Some(&mut bytes_ret),
            None,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || bytes_ret < 3 {
            return None;
        }
        let mut sps = SYSTEM_POWER_STATUS::default();
        let on_battery = GetSystemPowerStatus(&mut sps).is_ok() && sps.ACLineStatus == 0;
        let val = if (db.display_policy & 0x02) != 0 && (on_battery || (db.display_policy & 0x01) == 0) {
            db.dc_brightness
        } else {
            db.ac_brightness
        };
        Some((val as u32).min(100))
    }
}

/// Instant (<0.1ms) native kernel IOCTL write of laptop internal LCD brightness — ZERO PowerShell spawn!
fn set_brightness_lcd_ioctl(percent: u32) -> bool {
    let pct = percent.min(100) as u8;
    unsafe {
        let lcd = to_wide(r"\\.\LCD");
        let Ok(handle) = CreateFileW(
            PCWSTR(lcd.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ) else {
            return false;
        };
        let db = DisplayBrightness {
            display_policy: 0x03, // Both AC & DC
            ac_brightness: pct,
            dc_brightness: pct,
        };
        let mut bytes_ret: u32 = 0;
        let ok = DeviceIoControl(
            handle,
            IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
            Some((&db as *const DisplayBrightness).cast()),
            std::mem::size_of::<DisplayBrightness>() as u32,
            None,
            0,
            Some(&mut bytes_ret),
            None,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        ok
    }
}

fn set_brightness_wmi(percent: u32) -> bool {
    let pct = percent.min(100);
    let script = format!(
        "$m = Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods -ErrorAction SilentlyContinue | Select-Object -First 1; if ($m) {{ Invoke-CimMethod -InputObject $m -MethodName WmiSetBrightness -Arguments @{{ Brightness = [byte]{}; Timeout = [uint32]1 }} | Out-Null }}",
        pct
    );
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn init_brightness_async() {
    if BRIGHTNESS_INITIALIZED.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        // Pure native Win32 paths ONLY (LCD IOCTL <0.1ms -> DDC/CI <2ms) — NEVER spawns powershell.exe at boot!
        if let Some(b) = read_brightness_lcd_ioctl().or_else(read_brightness_ddc) {
            CACHED_BRIGHTNESS.store(b, Ordering::Relaxed);
        }
    });
}

pub fn set_brightness(percent: u32) {
    let pct = percent.min(100);
    CACHED_BRIGHTNESS.store(pct, Ordering::Relaxed);
    std::thread::spawn(move || {
        // Try instant native LCD IOCTL -> DDC/CI -> WMI fallback
        if !set_brightness_lcd_ioctl(pct) && !set_brightness_ddc(pct) {
            let _ = set_brightness_wmi(pct);
        }
    });
}

pub fn get_quick_settings_state() -> QuickSettingsState {
    if !BRIGHTNESS_INITIALIZED.load(Ordering::Relaxed) {
        init_brightness_async();
    }
    let (wifi_on, wifi_avail, bt_on, bt_avail) = read_radios();
    let wifi_ssid = if wifi_on { read_wifi_ssid() } else { String::new() };
    let airplane = read_airplane_mode();
    let hotspot = read_hotspot_on();

    let mut sps = SYSTEM_POWER_STATUS::default();
    let (battery_percent, battery_charging, has_battery, sys_saver) = unsafe {
        if GetSystemPowerStatus(&mut sps).is_ok() {
            let has = (sps.BatteryFlag & 128) == 0 && sps.BatteryLifePercent <= 100;
            let pct = if has { sps.BatteryLifePercent } else { 100 };
            let chg = sps.ACLineStatus == 1;
            let saver = sps.SystemStatusFlag == 1;
            (pct, chg, has, saver)
        } else {
            (100, true, false, false)
        }
    };

    QuickSettingsState {
        wifi: wifi_on,
        wifi_available: wifi_avail,
        wifi_ssid,
        bluetooth: bt_on,
        bluetooth_available: bt_avail,
        airplane,
        battery_saver: sys_saver || BATTERY_SAVER_LOCAL.load(Ordering::Relaxed),
        battery_percent,
        battery_charging,
        has_battery,
        night_light: NIGHT_LIGHT_ON.load(Ordering::Relaxed),
        hotspot,
        brightness: CACHED_BRIGHTNESS.load(Ordering::Relaxed),
    }
}

pub fn toggle_radio(kind: RadioKind) -> bool {
    if let Ok(op) = Radio::GetRadiosAsync() {
        if let Ok(list) = op.get() {
            let count = list.Size().unwrap_or(0);
            let mut toggled = false;
            for i in 0..count {
                if let Ok(r) = list.GetAt(i) {
                    if r.Kind().ok() == Some(kind) {
                        let cur = r.State().unwrap_or(RadioState::Off);
                        let next = if cur == RadioState::On {
                            RadioState::Off
                        } else {
                            RadioState::On
                        };
                        if let Ok(set_op) = r.SetStateAsync(next) {
                            let _ = set_op.get();
                            toggled = true;
                        }
                    }
                }
            }
            if toggled {
                return true;
            }
        }
    }
    // Fallback open respective Windows settings page
    let uri = match kind {
        RadioKind::WiFi => "ms-settings:network-wifi",
        RadioKind::Bluetooth => "ms-settings:bluetooth",
        _ => "ms-settings:network",
    };
    crate::win::open_uri(uri);
    false
}

pub fn toggle_wifi() -> bool {
    toggle_radio(RadioKind::WiFi)
}

pub fn toggle_bluetooth() -> bool {
    toggle_radio(RadioKind::Bluetooth)
}

pub fn toggle_airplane() {
    crate::win::open_uri("ms-settings:network-airplanemode");
}

pub fn toggle_battery_saver() -> bool {
    let next = !BATTERY_SAVER_LOCAL.load(Ordering::Relaxed);
    BATTERY_SAVER_LOCAL.store(next, Ordering::Relaxed);
    // Adjust Windows power plan between Power Saver and Balanced safely
    let scheme = if next {
        "a1841308-3541-4fab-bc81-f71556f20b4a" // Power Saver
    } else {
        "381b4222-f694-41f0-9685-ff5bb260df2e" // Balanced
    };
    let ok = Command::new("powercfg")
        .args(["/setactive", scheme])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        // Also try setting Energy Saver threshold
        let threshold = if next { "100" } else { "20" };
        let _ = Command::new("powercfg")
            .args([
                "/setdcvalueindex",
                "SCHEME_CURRENT",
                "SUB_ENERGYSAVER",
                "ESBATTTHRESHOLD",
                threshold,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        let _ = Command::new("powercfg")
            .args(["/setactive", "SCHEME_CURRENT"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    next
}

pub fn toggle_night_light() -> bool {
    let enable = !NIGHT_LIGHT_ON.load(Ordering::Relaxed);
    unsafe {
        let hdc = GetDC(None);
        if !hdc.is_invalid() {
            if enable {
                let mut orig_guard = ORIGINAL_GAMMA_RAMP.lock().unwrap();
                if orig_guard.is_none() {
                    let mut orig = [[0u16; 256]; 3];
                    if GetDeviceGammaRamp(hdc, orig.as_mut_ptr() as *mut _).as_bool() {
                        *orig_guard = Some(orig);
                    }
                }
                let mut ramp = [[0u16; 256]; 3];
                for i in 0..256usize {
                    let base = (i * 256) as f64;
                    ramp[0][i] = (base * 1.00).min(65535.0) as u16; // R
                    ramp[1][i] = (base * 0.84).min(65535.0) as u16; // G (warm)
                    ramp[2][i] = (base * 0.62).min(65535.0) as u16; // B (reduced blue light)
                }
                let ok = SetDeviceGammaRamp(hdc, ramp.as_ptr() as *const _).as_bool();
                let _ = ReleaseDC(None, hdc);
                if ok {
                    NIGHT_LIGHT_ON.store(true, Ordering::Relaxed);
                    return true;
                }
            } else {
                restore_gamma_ramp();
                let _ = ReleaseDC(None, hdc);
                return false;
            }
            let _ = ReleaseDC(None, hdc);
        }
    }
    crate::win::open_uri("ms-settings:nightlight");
    NIGHT_LIGHT_ON.load(Ordering::Relaxed)
}

pub fn restore_gamma_ramp() {
    if !NIGHT_LIGHT_ON.swap(false, Ordering::Relaxed) {
        return;
    }
    unsafe {
        let hdc = GetDC(None);
        if !hdc.is_invalid() {
            let ramp = {
                let guard = ORIGINAL_GAMMA_RAMP.lock().unwrap();
                if let Some(orig) = *guard {
                    orig
                } else {
                    let mut identity = [[0u16; 256]; 3];
                    for i in 0..256usize {
                        let v = (i * 256) as u16;
                        identity[0][i] = v;
                        identity[1][i] = v;
                        identity[2][i] = v;
                    }
                    identity
                }
            };
            let _ = SetDeviceGammaRamp(hdc, ramp.as_ptr() as *const _);
            let _ = ReleaseDC(None, hdc);
        }
    }
}

pub fn toggle_hotspot() -> bool {
    if let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() {
        if let Ok(mgr) = NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile) {
            let is_on = mgr
                .TetheringOperationalState()
                .map(|s| s == TetheringOperationalState::On)
                .unwrap_or(false);
            let res = if is_on {
                mgr.StopTetheringAsync().ok().and_then(|o| o.get().ok())
            } else {
                mgr.StartTetheringAsync().ok().and_then(|o| o.get().ok())
            };
            if res.is_some() {
                return !is_on;
            }
        }
    }
    crate::win::open_uri("ms-settings:network-mobilehotspot");
    false
}
