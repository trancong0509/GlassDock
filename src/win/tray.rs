//! Native Windows 10 System Tray Bridge (`Shell_TrayWnd` + `NotifyIconOverflowWindow`).
//! Reads live tray icons (e.g., UniKey V/E, Zalo, IDM, Tailscale, NVIDIA, ChatGPT, iCloud),
//! extracts crisp live 32x32 RGBA PNG icons in-memory (handling both 32-bit alpha icons,
//! legacy masked icons like UniKey, and exe fallbacks like Zalo), and relays native left,
//! double, and right clicks according to each app's exact `NOTIFYICON_VERSION`.

use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_VM_OPERATION, PROCESS_VM_READ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, DrawIconEx, FindWindowExW, FindWindowW, GetCursorPos, GetIconInfo,
    GetWindowThreadProcessId, IsWindow, PostMessageW, SendMessageTimeoutW, SetForegroundWindow,
    DI_MASK, DI_NORMAL, HICON, ICONINFO, SMTO_ABORTIFHUNG, WM_CONTEXTMENU, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use crate::config::icon_cache_dir;

const TB_GETBUTTON: u32 = 0x0417;
const TB_BUTTONCOUNT: u32 = 0x0418;
const TBSTATE_HIDDEN: u8 = 0x08;
const NIN_SELECT: u32 = 0x0400;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TrayAppItem {
    pub id: String,
    pub app_key: String,
    pub owner_hwnd: isize,
    pub uid: u32,
    pub callback_msg: u32,
    pub version: u32,
    pub tooltip: String,
    pub exe_name: String,
    pub icon_key: String,
    pub in_visible_tray: bool,
    pub pinned: bool,
}

static TRAY_ICON_CACHE: OnceLock<Mutex<HashMap<String, Vec<u8>>>> = OnceLock::new();

fn icon_cache() -> &'static Mutex<HashMap<String, Vec<u8>>> {
    TRAY_ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn get_cached_tray_icon_png(key: &str) -> Option<Vec<u8>> {
    icon_cache().lock().ok()?.get(key).cloned()
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn query_process_exe_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
}

/// Filters out duplicate built-in Windows Explorer tray items (Battery, Wi-Fi/Network, Volume,
/// Meet Now, Input Indicator) that GlassDock already renders natively on the right pill,
/// while keeping useful shell utilities like Bluetooth Devices and Safely Remove Hardware.
fn is_duplicate_builtin_shell_tray(exe_lower: &str, tip_lower: &str) -> bool {
    if exe_lower != "explorer.exe" {
        return false;
    }
    if tip_lower.contains("safely remove") || tip_lower.contains("eject media") {
        return false;
    }
    if tip_lower.contains("plugged in")
        || tip_lower.contains("remaining")
        || tip_lower.contains("available (")
        || tip_lower.contains("battery")
        || tip_lower.contains("internet access")
        || tip_lower.contains("no internet")
        || tip_lower.contains("network")
        || tip_lower.contains("speakers")
        || tip_lower.contains("headphones")
        || tip_lower.contains("headset")
        || tip_lower.contains("volume")
        || tip_lower.contains("muted")
        || tip_lower.contains("meet now")
        || tip_lower.contains("input indicator")
        || tip_lower.contains("touch keyboard")
    {
        return true;
    }
    false
}

/// Renders a live Win32 `HICON` to a crisp 32x32 RGBA PNG byte vector.
/// Automatically detects legacy non-alpha icons (such as UniKey's V/E icon) and reconstructs
/// clean per-pixel transparency from `DI_MASK`.
fn hicon_to_png(hicon: HICON) -> Option<Vec<u8>> {
    if hicon.0.is_null() {
        return None;
    }
    unsafe {
        // Verify HICON is valid across processes before drawing
        let mut ii = ICONINFO::default();
        if GetIconInfo(hicon, &mut ii).is_err() {
            return None;
        }
        if !ii.hbmMask.is_invalid() {
            let _ = DeleteObject(ii.hbmMask);
        }
        if !ii.hbmColor.is_invalid() {
            let _ = DeleteObject(ii.hbmColor);
        }

        const SZ: i32 = 32;
        let len = (SZ * SZ * 4) as usize;
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SZ,
                biHeight: -SZ, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let dc = CreateCompatibleDC(HDC::default());
        if dc.is_invalid() {
            return None;
        }
        let mut color_bits: *mut c_void = std::ptr::null_mut();
        let Ok(hbmp_color) = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut color_bits, None, 0)
        else {
            let _ = DeleteDC(dc);
            return None;
        };
        if hbmp_color.is_invalid() || color_bits.is_null() {
            let _ = DeleteDC(dc);
            return None;
        }

        let old = SelectObject(dc, hbmp_color);
        let draw_ok = DrawIconEx(dc, 0, 0, hicon, SZ, SZ, 0, None, DI_NORMAL).is_ok();
        let mut bgra = vec![0u8; len];
        if draw_ok {
            std::ptr::copy_nonoverlapping(color_bits as *const u8, bgra.as_mut_ptr(), len);
        }
        let _ = SelectObject(dc, old);
        let _ = DeleteObject(hbmp_color);

        if !draw_ok {
            let _ = DeleteDC(dc);
            return None;
        }

        let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
        if !has_alpha {
            // Legacy 24-bit icon (e.g. UniKeyNT): derive crisp alpha from DI_MASK on white canvas
            let mut mask_bits: *mut c_void = std::ptr::null_mut();
            if let Ok(hbmp_mask) = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut mask_bits, None, 0)
            {
                if !hbmp_mask.is_invalid() && !mask_bits.is_null() {
                    std::ptr::write_bytes(mask_bits as *mut u8, 0xFF, len);
                    let old_m = SelectObject(dc, hbmp_mask);
                    let _ = DrawIconEx(dc, 0, 0, hicon, SZ, SZ, 0, None, DI_MASK);
                    let mask = std::slice::from_raw_parts(mask_bits as *const u8, len);
                    for (px, m) in bgra.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                        // In AND mask: 0 = opaque icon pixel, 255 = transparent background
                        let a = 255u8.saturating_sub(m[0]);
                        px[3] = a;
                        if a == 0 {
                            px[0] = 0;
                            px[1] = 0;
                            px[2] = 0;
                        }
                    }
                    let _ = SelectObject(dc, old_m);
                    let _ = DeleteObject(hbmp_mask);
                }
            }
        }
        let _ = DeleteDC(dc);

        // Convert BGRA -> RGBA (note: un-premultiply is unnecessary for straight/GDI icons;
        // if alpha==0 clear RGB so there are no dark halos on PNG scaling)
        let mut rgba = vec![0u8; len];
        let mut any_visible = false;
        for (dst, src) in rgba.chunks_exact_mut(4).zip(bgra.chunks_exact(4)) {
            if src[3] > 0 {
                any_visible = true;
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = src[3];
            }
        }
        if !any_visible {
            return None;
        }

        let mut png_bytes = Vec::with_capacity(2048);
        let enc = PngEncoder::new(&mut png_bytes);
        enc.write_image(&rgba, SZ as u32, SZ as u32, ColorType::Rgba8.into()).ok()?;
        Some(png_bytes)
    }
}

fn ensure_tray_icon_cached(
    owner: isize,
    uid: u32,
    hicon_raw: isize,
    exe_path: Option<&str>,
) -> String {
    let key = format!("t_{:x}_{}_{:x}", owner as usize, uid, hicon_raw as usize);
    if let Ok(cache) = icon_cache().lock() {
        if cache.contains_key(&key) {
            return key;
        }
    }

    let png_opt = hicon_to_png(HICON(hicon_raw as *mut _)).or_else(|| {
        // Fallback for apps whose TRAYDATA hIcon isn't readable cross-process (e.g. Zalo)
        let exe = exe_path?;
        let app_icon_key = crate::win::apps::ensure_icon_for_path(exe);
        let path = icon_cache_dir().join(format!("{}.png", app_icon_key));
        fs::read(path).ok()
    });

    if let Some(png) = png_opt {
        if let Ok(mut cache) = icon_cache().lock() {
            if cache.len() > 96 {
                cache.clear();
            }
            cache.insert(key.clone(), png);
        }
    }
    key
}

fn make_app_key(exe_name: &str, tooltip: &str, uid: u32) -> String {
    if !exe_name.is_empty() {
        format!("exe:{}:{}", exe_name.to_lowercase(), uid)
    } else {
        let base = tooltip
            .split(|c: char| c == ':' || c == '-' || c == '\n')
            .next()
            .unwrap_or(tooltip)
            .trim()
            .to_lowercase();
        format!("tip:{}:{}", base, uid)
    }
}

fn scan_toolbar(
    tb: HWND,
    in_visible_tray: bool,
    our_pid: u32,
    pinned_keys: &HashSet<String>,
    seen: &mut HashSet<(isize, u32)>,
    out: &mut Vec<TrayAppItem>,
) {
    if tb.0.is_null() {
        return;
    }
    unsafe {
        let mut explorer_pid = 0u32;
        GetWindowThreadProcessId(tb, Some(&mut explorer_pid));
        if explorer_pid == 0 {
            return;
        }
        let mut count_res = 0usize;
        if SendMessageTimeoutW(
            tb,
            TB_BUTTONCOUNT,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            120,
            Some(&mut count_res),
        )
        .0 == 0
        {
            return;
        }
        let count = (count_res as usize).min(128);
        if count == 0 {
            return;
        }

        let Ok(h_proc) = OpenProcess(PROCESS_VM_READ | PROCESS_VM_OPERATION, false, explorer_pid)
        else {
            return;
        };
        let remote = VirtualAllocEx(
            h_proc,
            None,
            256,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        if remote.is_null() {
            let _ = CloseHandle(h_proc);
            return;
        }

        let mut tb_buf = [0u8; 32];
        let mut td_buf = [0u8; 64];
        let mut str_buf = [0u8; 256];

        for i in 0..count {
            let mut ok_res = 0usize;
            if SendMessageTimeoutW(
                tb,
                TB_GETBUTTON,
                WPARAM(i),
                LPARAM(remote as isize),
                SMTO_ABORTIFHUNG,
                100,
                Some(&mut ok_res),
            )
            .0 == 0
                || ok_res == 0
            {
                continue;
            }
            if ReadProcessMemory(
                h_proc,
                remote,
                tb_buf.as_mut_ptr().cast(),
                tb_buf.len(),
                None,
            )
            .is_err()
            {
                continue;
            }

            let fs_state = tb_buf[8];
            if (fs_state & TBSTATE_HIDDEN) != 0 {
                continue;
            }
            let dw_data = u64::from_le_bytes(tb_buf[16..24].try_into().unwrap());
            let i_string = i64::from_le_bytes(tb_buf[24..32].try_into().unwrap());
            if dw_data == 0 {
                continue;
            }

            if ReadProcessMemory(
                h_proc,
                dw_data as *const c_void,
                td_buf.as_mut_ptr().cast(),
                48,
                None,
            )
            .is_err()
            {
                continue;
            }

            let owner_raw = u64::from_le_bytes(td_buf[0..8].try_into().unwrap()) as isize;
            let owner_hwnd = HWND(owner_raw as *mut _);
            if owner_raw == 0 || !IsWindow(owner_hwnd).as_bool() {
                continue;
            }

            let uid = u32::from_le_bytes(td_buf[8..12].try_into().unwrap());
            let callback_msg = u32::from_le_bytes(td_buf[12..16].try_into().unwrap());
            let version = u32::from_le_bytes(td_buf[20..24].try_into().unwrap());
            let hicon_raw = u64::from_le_bytes(td_buf[24..32].try_into().unwrap()) as isize;

            if !seen.insert((owner_raw, uid)) {
                continue;
            }

            let mut owner_pid = 0u32;
            GetWindowThreadProcessId(owner_hwnd, Some(&mut owner_pid));
            if owner_pid == our_pid {
                continue;
            }

            let mut tooltip = String::new();
            if i_string > 0xFFFF {
                str_buf.fill(0);
                if ReadProcessMemory(
                    h_proc,
                    i_string as *const c_void,
                    str_buf.as_mut_ptr().cast(),
                    str_buf.len(),
                    None,
                )
                .is_ok()
                {
                    let u16s: Vec<u16> = str_buf
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&ch| ch != 0)
                        .collect();
                    tooltip = String::from_utf16_lossy(&u16s)
                        .replace('\r', " ")
                        .replace('\n', " — ")
                        .trim()
                        .to_string();
                }
            }

            let exe_path = query_process_exe_path(owner_pid);
            let exe_name = exe_path
                .as_deref()
                .and_then(|p| Path::new(p).file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();

            let exe_lower = exe_name.to_lowercase();
            let tip_lower = tooltip.to_lowercase();
            if is_duplicate_builtin_shell_tray(&exe_lower, &tip_lower) {
                continue;
            }

            if tooltip.is_empty() && !exe_name.is_empty() {
                tooltip = Path::new(&exe_name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&exe_name)
                    .to_string();
            }

            let icon_key = ensure_tray_icon_cached(owner_raw, uid, hicon_raw, exe_path.as_deref());
            let app_key = make_app_key(&exe_name, &tooltip, uid);
            let pinned = in_visible_tray || pinned_keys.contains(&app_key);

            out.push(TrayAppItem {
                id: format!("{:x}:{}", owner_raw as usize, uid),
                app_key,
                owner_hwnd: owner_raw,
                uid,
                callback_msg,
                version,
                tooltip,
                exe_name,
                icon_key,
                in_visible_tray,
                pinned,
            });
        }

        let _ = VirtualFreeEx(h_proc, remote, 0, MEM_RELEASE);
        let _ = CloseHandle(h_proc);
    }
}

/// Enumerates all live real Windows System Tray icons across both the visible tray
/// (`Shell_TrayWnd` -> `TrayNotifyWnd` -> `SysPager`) and the overflow popup (`NotifyIconOverflowWindow`).
pub fn scan_system_tray(pinned_tray_apps: &[String]) -> Vec<TrayAppItem> {
    let our_pid = std::process::id();
    let pinned_set: HashSet<String> = pinned_tray_apps.iter().cloned().collect();
    let mut seen: HashSet<(isize, u32)> = HashSet::new();
    let mut out: Vec<TrayAppItem> = Vec::new();

    unsafe {
        let w_tray = to_wide("Shell_TrayWnd");
        let w_notify = to_wide("TrayNotifyWnd");
        let w_syspager = to_wide("SysPager");
        let w_toolbar = to_wide("ToolbarWindow32");
        let w_overflow = to_wide("NotifyIconOverflowWindow");

        if let Ok(tray) = FindWindowW(PCWSTR(w_tray.as_ptr()), PCWSTR::null()) {
            if !tray.0.is_null() {
                if let Ok(notify) =
                    FindWindowExW(tray, HWND::default(), PCWSTR(w_notify.as_ptr()), PCWSTR::null())
                {
                    if !notify.0.is_null() {
                        if let Ok(pager) = FindWindowExW(
                            notify,
                            HWND::default(),
                            PCWSTR(w_syspager.as_ptr()),
                            PCWSTR::null(),
                        ) {
                            if let Ok(tb) = FindWindowExW(
                                pager,
                                HWND::default(),
                                PCWSTR(w_toolbar.as_ptr()),
                                PCWSTR::null(),
                            ) {
                                scan_toolbar(tb, true, our_pid, &pinned_set, &mut seen, &mut out);
                            }
                        }
                        if let Ok(tb_prom) = FindWindowExW(
                            notify,
                            HWND::default(),
                            PCWSTR(w_toolbar.as_ptr()),
                            PCWSTR::null(),
                        ) {
                            scan_toolbar(tb_prom, true, our_pid, &pinned_set, &mut seen, &mut out);
                        }
                    }
                }
            }
        }

        if let Ok(ov) = FindWindowW(PCWSTR(w_overflow.as_ptr()), PCWSTR::null()) {
            if !ov.0.is_null() {
                if let Ok(tb_ov) =
                    FindWindowExW(ov, HWND::default(), PCWSTR(w_toolbar.as_ptr()), PCWSTR::null())
                {
                    scan_toolbar(tb_ov, false, our_pid, &pinned_set, &mut seen, &mut out);
                }
            }
        }
    }

    // Keep cached PNGs strictly for live icons so memory never grows over time
    if let Ok(mut cache) = icon_cache().lock() {
        let live_keys: HashSet<&str> = out.iter().map(|i| i.icon_key.as_str()).collect();
        cache.retain(|k, _| live_keys.contains(k.as_str()));
    }

    out
}

fn is_non_focus_toggle_ime_tray(exe_name: &str) -> bool {
    let e = exe_name.to_lowercase();
    e.contains("unikey") || e.contains("evkey") || e.contains("openkey") || e.contains("gonhanh")
}

/// Relays a native Windows System Tray click (`left`, `double`, or `right`) to the owning app.
/// Preserves active typing focus on left-click for Vietnamese IME tools (UniKey/EVKey) while
/// properly activating the owner window on right-click so Win32 context menus open & dismiss cleanly.
pub fn click_tray_icon(
    owner_raw: isize,
    uid: u32,
    callback_msg: u32,
    version: u32,
    exe_name: &str,
    button: &str,
) -> bool {
    let owner = HWND(owner_raw as *mut _);
    unsafe {
        if owner_raw == 0 || !IsWindow(owner).as_bool() || callback_msg == 0 {
            return false;
        }
        let mut owner_pid = 0u32;
        GetWindowThreadProcessId(owner, Some(&mut owner_pid));
        if owner_pid != 0 {
            let _ = AllowSetForegroundWindow(owner_pid);
        }

        let preserve_focus = button == "left" && is_non_focus_toggle_ime_tray(exe_name);
        if !preserve_focus {
            let _ = SetForegroundWindow(owner);
        }

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let pt_wparam = WPARAM((((pt.y as i16 as u16) as usize) << 16) | ((pt.x as i16 as u16) as usize));

        let post = |msg: u32| {
            if version >= 4 {
                let lp = LPARAM((((uid as u16) as isize) << 16) | ((msg as u16) as isize));
                let _ = PostMessageW(owner, callback_msg, pt_wparam, lp);
            } else {
                let _ = PostMessageW(owner, callback_msg, WPARAM(uid as usize), LPARAM(msg as isize));
            }
        };

        match button {
            "right" => {
                post(WM_RBUTTONDOWN);
                post(WM_RBUTTONUP);
                if version >= 4 {
                    post(WM_CONTEXTMENU);
                }
            }
            "double" => {
                post(WM_LBUTTONDBLCLK);
                post(WM_LBUTTONUP);
            }
            _ => {
                post(WM_LBUTTONDOWN);
                post(WM_LBUTTONUP);
                if version >= 4 {
                    post(NIN_SELECT);
                }
                if preserve_focus {
                    crate::win::restore_external_focus_if_ours();
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_duplicate_explorer_widgets_but_keeps_unikey_and_bluetooth() {
        assert!(is_duplicate_builtin_shell_tray("explorer.exe", "80% available (plugged in)"));
        assert!(is_duplicate_builtin_shell_tray("explorer.exe", "tp-link_1980 internet access"));
        assert!(is_duplicate_builtin_shell_tray("explorer.exe", "headphones (bluetooth): 26%"));
        assert!(!is_duplicate_builtin_shell_tray("explorer.exe", "bluetooth devices"));
        assert!(!is_duplicate_builtin_shell_tray("explorer.exe", "safely remove hardware and eject media"));
        assert!(!is_duplicate_builtin_shell_tray("unikeynt.exe", "click to turn off vietnamese mode"));
    }

    #[test]
    fn detects_ime_toggle_tray_apps_for_focus_preservation() {
        assert!(is_non_focus_toggle_ime_tray("UniKeyNT.exe"));
        assert!(is_non_focus_toggle_ime_tray("EVKey64.exe"));
        assert!(!is_non_focus_toggle_ime_tray("Zalo.exe"));
    }
}
