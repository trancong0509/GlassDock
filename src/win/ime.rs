//! Native Windows Keyboard Layout & Japanese MS-IME Mode Bridge.
//! Reads live language + IME conversion state (Hiragana あ / Full-width Katakana ア /
//! Half-width Katakana ｱ / Full-width Alphanumeric Ａ / Direct Alphanumeric A) for the
//! active external application window, and switches modes cleanly without losing typing focus.

use serde::Serialize;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::GetLocaleInfoW;
use windows::Win32::UI::Input::Ime::ImmGetDefaultIMEWnd;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, SendInput, HKL, INPUT, INPUT_0, INPUT_KEYBOARD,
    KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_LMENU, VK_LSHIFT, VK_OEM_3,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, PostMessageW, SendMessageTimeoutW, SetForegroundWindow, GUITHREADINFO,
    SMTO_ABORTIFHUNG, WM_INPUTLANGCHANGEREQUEST,
};

const WM_IME_CONTROL: u32 = 0x0283;
const IMC_GETCONVERSIONMODE: usize = 0x0001;
const IMC_SETCONVERSIONMODE: usize = 0x0002;
const IMC_GETOPENSTATUS: usize = 0x0005;
const IMC_SETOPENSTATUS: usize = 0x0006;

const IME_CMODE_NATIVE: u32 = 0x0001;
const IME_CMODE_KATAKANA: u32 = 0x0002;
const IME_CMODE_FULLSHAPE: u32 = 0x0008;
const IME_CMODE_ROMAN: u32 = 0x0010;

const LOCALE_SLOCALIZEDDISPLAYNAME: u32 = 0x00000002;
const LOCALE_SISO639LANGNAME2: u32 = 0x00000067;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct InputLanguageItem {
    pub hkl: String,
    pub code: String,
    pub name: String,
    pub is_japanese: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ImeState {
    pub lang_code: String,
    pub active_hkl: String,
    pub is_japanese: bool,
    pub is_ime_lang: bool,
    pub ime_open: bool,
    pub conversion_mode: u32,
    pub mode_id: String,
    pub mode_badge: String,
    pub mode_label: String,
    pub languages: Vec<InputLanguageItem>,
}

fn lang_code_from_id(lang_id: u32) -> String {
    if lang_id == 0 {
        return "ENG".into();
    }
    let primary = lang_id & 0x3FF;
    match primary {
        0x09 => return "ENG".into(),
        0x2A => return "VIE".into(),
        0x11 => return "JPN".into(),
        0x12 => return "KOR".into(),
        0x04 => return "ZHO".into(),
        0x0C => return "FRA".into(),
        0x07 => return "DEU".into(),
        0x0A => return "SPA".into(),
        0x19 => return "RUS".into(),
        _ => {}
    }
    unsafe {
        let mut buf = [0u16; 16];
        let len = GetLocaleInfoW(lang_id, LOCALE_SISO639LANGNAME2, Some(&mut buf));
        if len > 1 {
            return String::from_utf16_lossy(&buf[..(len as usize - 1)]).to_uppercase();
        }
    }
    "ENG".into()
}

fn lang_display_name(lang_id: u32) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let len = GetLocaleInfoW(lang_id, LOCALE_SLOCALIZEDDISPLAYNAME, Some(&mut buf));
        if len > 1 {
            return String::from_utf16_lossy(&buf[..(len as usize - 1)]);
        }
    }
    lang_code_from_id(lang_id)
}

/// Decodes Windows Japanese MS-IME `(open, conversion_mode)` into `(mode_id, short_badge, display_label)`.
pub fn decode_japanese_ime_mode(open: bool, conv: u32) -> (&'static str, &'static str, &'static str) {
    if !open {
        return ("alpha_half", "A", "Half-width Alphanumeric");
    }
    let native = (conv & IME_CMODE_NATIVE) != 0;
    let katakana = (conv & IME_CMODE_KATAKANA) != 0;
    let full = (conv & IME_CMODE_FULLSHAPE) != 0;

    if native {
        if katakana {
            if full {
                ("katakana_full", "ア", "Full-width Katakana")
            } else {
                ("katakana_half", "ｱ", "Half-width Katakana")
            }
        } else {
            ("hiragana", "あ", "Hiragana")
        }
    } else if full {
        ("alpha_full", "Ａ", "Full-width Alphanumeric")
    } else {
        ("alpha_half", "A", "Half-width Alphanumeric")
    }
}

/// Resolves `(top_hwnd, focus_hwnd, thread_id)` for the active external application window.
fn resolve_target_window() -> (HWND, HWND, u32) {
    unsafe {
        let top = HWND(crate::win::effective_external_foreground() as *mut _);
        if top.0.is_null() || !IsWindow(top).as_bool() {
            return (HWND::default(), HWND::default(), 0);
        }
        let tid = GetWindowThreadProcessId(top, None);
        if tid == 0 {
            return (top, top, 0);
        }
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let focus = if GetGUIThreadInfo(tid, &mut gui).is_ok()
            && !gui.hwndFocus.0.is_null()
            && IsWindow(gui.hwndFocus).as_bool()
        {
            gui.hwndFocus
        } else {
            top
        };
        (top, focus, tid)
    }
}

unsafe fn query_ime_control(ime_wnd: HWND, cmd: usize) -> Option<usize> {
    if ime_wnd.0.is_null() {
        return None;
    }
    let mut res = 0usize;
    let ok = SendMessageTimeoutW(
        ime_wnd,
        WM_IME_CONTROL,
        WPARAM(cmd),
        LPARAM(0),
        SMTO_ABORTIFHUNG,
        60,
        Some(&mut res),
    )
    .0 != 0;
    ok.then_some(res)
}

unsafe fn set_ime_control(ime_wnd: HWND, cmd: usize, val: isize) -> bool {
    if ime_wnd.0.is_null() {
        return false;
    }
    let mut res = 0usize;
    SendMessageTimeoutW(
        ime_wnd,
        WM_IME_CONTROL,
        WPARAM(cmd),
        LPARAM(val),
        SMTO_ABORTIFHUNG,
        80,
        Some(&mut res),
    )
    .0 != 0
}

fn make_key_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { Default::default() },
                ..Default::default()
            },
        },
    }
}

fn send_alt_tilde_toggle() {
    unsafe {
        let inputs = [
            make_key_input(VK_LMENU, false),
            make_key_input(VK_OEM_3, false),
            make_key_input(VK_OEM_3, true),
            make_key_input(VK_LMENU, true),
        ];
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Reads the live keyboard language list, active HKL, and Japanese/CJK IME mode of the
/// active external app without ever blocking on hung windows.
pub fn get_ime_state() -> ImeState {
    unsafe {
        let (top, focus, tid) = resolve_target_window();
        let active_hkl_val = GetKeyboardLayout(tid).0 as usize;
        let active_lang_id = (active_hkl_val & 0xFFFF) as u32;
        let active_primary = active_lang_id & 0x3FF;
        let lang_code = lang_code_from_id(active_lang_id);
        let is_japanese = active_primary == 0x11;
        let is_ime_lang = matches!(active_primary, 0x11 | 0x12 | 0x04);

        // Enumerate all installed Windows keyboard layouts
        let count = GetKeyboardLayoutList(None);
        let mut hkls = vec![HKL::default(); count.max(0) as usize];
        if count > 0 {
            let _ = GetKeyboardLayoutList(Some(&mut hkls));
        }
        let mut languages = Vec::with_capacity(hkls.len());
        for h in hkls {
            let val = h.0 as usize;
            let lid = (val & 0xFFFF) as u32;
            let primary = lid & 0x3FF;
            languages.push(InputLanguageItem {
                hkl: format!("{:016X}", val),
                code: lang_code_from_id(lid),
                name: lang_display_name(lid),
                is_japanese: primary == 0x11,
                active: val == active_hkl_val,
            });
        }

        let mut ime_open = false;
        let mut conv_mode = 0u32;
        if is_ime_lang {
            let ime_wnd = if !focus.0.is_null() {
                let w = ImmGetDefaultIMEWnd(focus);
                if !w.0.is_null() { w } else { ImmGetDefaultIMEWnd(top) }
            } else {
                ImmGetDefaultIMEWnd(top)
            };
            if let Some(open_v) = query_ime_control(ime_wnd, IMC_GETOPENSTATUS) {
                ime_open = open_v != 0;
            }
            if let Some(conv_v) = query_ime_control(ime_wnd, IMC_GETCONVERSIONMODE) {
                conv_mode = conv_v as u32;
            }
        }

        let (mode_id, mode_badge, mode_label) = if is_japanese {
            decode_japanese_ime_mode(ime_open, conv_mode)
        } else if is_ime_lang {
            if ime_open {
                ("native", "漢", "IME On")
            } else {
                ("alpha_half", "A", "Direct Input")
            }
        } else {
            ("alpha_half", "A", "Direct Input")
        };

        ImeState {
            lang_code,
            active_hkl: format!("{:016X}", active_hkl_val),
            is_japanese,
            is_ime_lang,
            ime_open,
            conversion_mode: conv_mode,
            mode_id: mode_id.to_string(),
            mode_badge: mode_badge.to_string(),
            mode_label: mode_label.to_string(),
            languages,
        }
    }
}

fn ensure_external_focus_if_ours(top: HWND) {
    unsafe {
        if top.0.is_null() || !IsWindowVisible(top).as_bool() || IsIconic(top).as_bool() {
            return;
        }
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let mut fg_pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            if fg_pid == std::process::id() {
                let _ = SetForegroundWindow(top);
                std::thread::sleep(std::time::Duration::from_millis(45));
            }
        }
    }
}

/// Switches the active external application directly to a specific keyboard layout (`hkl_hex`).
pub fn set_input_language(hkl_hex: &str) -> ImeState {
    let parsed = usize::from_str_radix(hkl_hex.trim().trim_start_matches("0x"), 16).ok();
    if let Some(hkl_val) = parsed {
        let (top, focus, _) = resolve_target_window();
        ensure_external_focus_if_ours(top);
        unsafe {
            if !focus.0.is_null() {
                let _ = PostMessageW(focus, WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(hkl_val as isize));
            }
            if !top.0.is_null() && top != focus {
                let _ = PostMessageW(top, WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(hkl_val as isize));
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    get_ime_state()
}

/// Cycles to the next installed Windows keyboard layout cleanly (or falls back to Alt+Shift).
pub fn cycle_input_language() -> ImeState {
    let cur = get_ime_state();
    if cur.languages.len() >= 2 {
        if let Some(pos) = cur.languages.iter().position(|l| l.active) {
            let next = &cur.languages[(pos + 1) % cur.languages.len()];
            return set_input_language(&next.hkl);
        }
    }
    let (top, focus, _) = resolve_target_window();
    ensure_external_focus_if_ours(top);
    unsafe {
        if !focus.0.is_null() {
            let _ = PostMessageW(focus, WM_INPUTLANGCHANGEREQUEST, WPARAM(0x0002), LPARAM(0));
        } else if !top.0.is_null() {
            let _ = PostMessageW(top, WM_INPUTLANGCHANGEREQUEST, WPARAM(0x0002), LPARAM(0));
        }
        let inputs = [
            make_key_input(VK_LMENU, false),
            make_key_input(VK_LSHIFT, false),
            make_key_input(VK_LSHIFT, true),
            make_key_input(VK_LMENU, true),
        ];
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
    std::thread::sleep(std::time::Duration::from_millis(80));
    get_ime_state()
}

/// Sets Japanese MS-IME conversion mode directly on the active external application:
/// `"hiragana"`, `"katakana_full"`, `"katakana_half"`, `"alpha_full"`, `"alpha_half"`, or `"toggle"`.
pub fn set_ime_mode(mode: &str) -> ImeState {
    let cur = get_ime_state();
    // If user clicked a Japanese mode while on ENG, switch to installed JPN layout first!
    if !cur.is_japanese {
        if let Some(jpn) = cur.languages.iter().find(|l| l.is_japanese) {
            let _ = set_input_language(&jpn.hkl);
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
    }

    let want_mode = if mode == "toggle" {
        if cur.ime_open && cur.mode_id != "alpha_half" {
            "alpha_half"
        } else {
            "hiragana"
        }
    } else {
        mode
    };

    let (want_open, want_conv): (bool, Option<u32>) = match want_mode {
        "hiragana" => (true, Some(IME_CMODE_NATIVE | IME_CMODE_FULLSHAPE | IME_CMODE_ROMAN)), // 0x19
        "katakana_full" => (
            true,
            Some(IME_CMODE_NATIVE | IME_CMODE_KATAKANA | IME_CMODE_FULLSHAPE | IME_CMODE_ROMAN), // 0x1B
        ),
        "katakana_half" => (
            true,
            Some(IME_CMODE_NATIVE | IME_CMODE_KATAKANA | IME_CMODE_ROMAN), // 0x13
        ),
        "alpha_full" => (true, Some(IME_CMODE_FULLSHAPE | IME_CMODE_ROMAN)), // 0x18
        "alpha_half" => (false, None),
        _ => (true, Some(IME_CMODE_NATIVE | IME_CMODE_FULLSHAPE | IME_CMODE_ROMAN)),
    };

    let (top, focus, _) = resolve_target_window();
    ensure_external_focus_if_ours(top);

    unsafe {
        let ime_focus = ImmGetDefaultIMEWnd(focus);
        let ime_top = ImmGetDefaultIMEWnd(top);

        // Step 1: Set open status first and allow Windows 10 MS-IME's async TSF compartment
        // to settle (~35ms) before applying conversion mode, so opening the IME doesn't clobber it.
        if !ime_focus.0.is_null() {
            let _ = set_ime_control(ime_focus, IMC_SETOPENSTATUS, if want_open { 1 } else { 0 });
        }
        if !ime_top.0.is_null() && ime_top != ime_focus {
            let _ = set_ime_control(ime_top, IMC_SETOPENSTATUS, if want_open { 1 } else { 0 });
        }

        if let Some(conv) = want_conv {
            std::thread::sleep(std::time::Duration::from_millis(35));
            if !ime_focus.0.is_null() {
                let _ = set_ime_control(ime_focus, IMC_SETCONVERSIONMODE, conv as isize);
            }
            if !ime_top.0.is_null() && ime_top != ime_focus {
                let _ = set_ime_control(ime_top, IMC_SETCONVERSIONMODE, conv as isize);
            }
        }

        // Wait for TSF state propagation before verifying open status readback so we never
        // double-toggle with Alt+~ when WM_IME_CONTROL already succeeded.
        std::thread::sleep(std::time::Duration::from_millis(45));

        let check_wnd = if !ime_focus.0.is_null() { ime_focus } else { ime_top };
        if !check_wnd.0.is_null() {
            if let Some(actual_open) = query_ime_control(check_wnd, IMC_GETOPENSTATUS) {
                if (actual_open != 0) != want_open {
                    send_alt_tilde_toggle();
                    std::thread::sleep(std::time::Duration::from_millis(70));
                    if let Some(conv) = want_conv {
                        let _ = set_ime_control(check_wnd, IMC_SETCONVERSIONMODE, conv as isize);
                    }
                }
            }
        }
    }

    std::thread::sleep(std::time::Duration::from_millis(35));
    ensure_external_focus_if_ours(top);
    get_ime_state()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_all_five_japanese_ime_modes_accurately() {
        assert_eq!(decode_japanese_ime_mode(false, 0x19), ("alpha_half", "A", "Half-width Alphanumeric"));
        assert_eq!(decode_japanese_ime_mode(true, 0x19), ("hiragana", "あ", "Hiragana"));
        assert_eq!(decode_japanese_ime_mode(true, 0x1B), ("katakana_full", "ア", "Full-width Katakana"));
        assert_eq!(decode_japanese_ime_mode(true, 0x13), ("katakana_half", "ｱ", "Half-width Katakana"));
        assert_eq!(decode_japanese_ime_mode(true, 0x18), ("alpha_full", "Ａ", "Full-width Alphanumeric"));
        assert_eq!(decode_japanese_ime_mode(true, 0x10), ("alpha_half", "A", "Half-width Alphanumeric"));
    }
}
