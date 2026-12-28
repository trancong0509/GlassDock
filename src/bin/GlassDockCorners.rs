#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! GlassDockCorners v2 — Authentic macOS Window Corners, Anti-Aliased Glass Rim,
//! Soft Multi-Layer Drop Shadow & Native Edge Resize Proxy for Windows 10.
//!
//! Architecture (pure Win32 + analytical SDF, zero WebView2, < 0.2% idle CPU):
//! 1. Modern custom-chrome apps (Chrome, Edge, VS Code, Antigravity, Electron, Zalo,
//!    Discord, Spotify, Office, Firefox, Qt/Telegram, Windows Terminal, UWP — both
//!    floating AND maximized):
//!    - Exact client-rect `SetWindowRgn` + `DWMNCRP_DISABLED` (removes Win10's 1px
//!      square DWM frame without Win7 Basic borders).
//!    - Anti-aliased macOS Glass Rim (`rim_hwnd`, 100% click-through `WS_EX_TRANSPARENT`,
//!      Z-ordered directly above the target window) paints a sub-pixel smooth dark outer
//!      contour + luminous 1px macOS inner bevel that completely erases 1-bit `SetWindowRgn`
//!      staircase jaggies.
//!    - Soft dual-layer macOS Drop Shadow (`shadow_hwnd`, 100% click-through, Z-ordered
//!      directly behind floating windows) restores realistic elevation & dark-on-dark separation.
//!    - Invisible hollow-ring 7px Resize Proxy (`grip_hwnd`, Z-ordered behind floating resizable
//!      windows) restores effortless mouse edge/corner resizing with native Windows cursors.
//! 2. Safely skips Scenic Ribbon windows (`CabinetWClass` / `UIRibbonCommandBarDock`, which
//!    corrupt into a double Win98 titlebar if given a `SetWindowRgn`) and classic Win32
//!    native-titlebar apps (whose top corners Win10 DWM refuses to clip cleanly).
//! 3. Event-driven via `SetWinEventHook` (`EVENT_OBJECT_LOCATIONCHANGE`, foreground, move/size,
//!    minimize, show/hide/reorder) for frame-locked drag tracking & ultra-low idle CPU.
//! 4. Automatically restores every modified window and destroys all helper layers on exit,
//!    crash (parent pipe EOF), or when `window_corner_radius == 0`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::io::{self, BufRead};
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, COLORREF, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMNCRENDERINGPOLICY, DWMNCRP_DISABLED,
    DWMNCRP_USEWINDOWSTYLE, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_NCRENDERING_ENABLED,
    DWMWA_NCRENDERING_POLICY,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CombineRgn, CreateCompatibleDC, CreateDIBSection, CreateRectRgn, DeleteDC,
    DeleteObject, EqualRgn, ExtCreateRegion, GetMonitorInfoW, GetWindowRgn, MonitorFromWindow,
    SelectObject, SetWindowRgn, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    BLENDFUNCTION, DIB_RGB_COLORS, HBRUSH, HDC, HRGN, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    RDH_RECTANGLES, RGNDATA, RGNDATAHEADER, RGN_DIFF, RGN_ERROR,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::*;

const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const EVENT_SYSTEM_MOVESIZESTART: u32 = 0x000A;
const EVENT_SYSTEM_MOVESIZEEND: u32 = 0x000B;
const EVENT_SYSTEM_MINIMIZESTART: u32 = 0x0016;
const EVENT_SYSTEM_MINIMIZEEND: u32 = 0x0017;
const EVENT_OBJECT_DESTROY: u32 = 0x8001;
const EVENT_OBJECT_REORDER: u32 = 0x8004;
const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

const CLS_RIM: &str = "GlassDockCornerRim";
const CLS_SHADOW: &str = "GlassDockCornerShadow";
const CLS_GRIP: &str = "GlassDockCornerGrip";

type WindowId = (isize, u32);
type Snapshot = (u32, HashSet<WindowId>);

thread_local! {
    static HELPER_HWNDS: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    static EVENT_QUEUE: RefCell<Vec<(u32, isize)>> = RefCell::new(Vec::with_capacity(64));
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn is_helper_hwnd(raw: isize) -> bool {
    HELPER_HWNDS.with(|set| set.borrow().contains(&raw))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Shape {
    // Window-relative clip coordinates (for SetWindowRgn)
    rel_l: i32,
    rel_t: i32,
    rel_r: i32,
    rel_b: i32,
    // Screen coordinates of visible rounded window
    scr_x: i32,
    scr_y: i32,
    width: i32,
    height: i32,
    radius: i32,
    dpi: u32,
    zoomed: bool,
    resizable: bool,
}

impl Shape {
    /// Builds a pixel-exact HRGN via `ExtCreateRegion` using the IDENTICAL SDF curve
    /// (`sd_rounded_rect` at `half_w - 0.5, half_h - 0.5, r`) as `paint_macos_rim` and
    /// `paint_macos_shadow`, eliminating Win32 GDI `CreateRoundRectRgn` ellipse drift
    /// across all radii and DPIs (0 mismatch pixels!).
    fn region(self) -> HRGN {
        let w = self.width;
        let h = self.height;
        if w <= 0 || h <= 0 {
            return HRGN::default();
        }
        let half_w = (w as f32) * 0.5;
        let half_h = (h as f32) * 0.5;
        let r = (self.radius as f32).clamp(2.0, half_w.min(half_h) - 2.0);
        let r_rows = (r.ceil() as i32).min(h / 2);

        let mut rects: Vec<RECT> = Vec::with_capacity((r_rows as usize) * 2 + 1);
        let row_span = |y: i32| -> Option<(i32, i32)> {
            let py = (y as f32 + 0.5) - half_h;
            let mut x0 = 0i32;
            let max_scan = (r_rows + 2).min(w / 2);
            while x0 < max_scan {
                let px = (x0 as f32 + 0.5) - half_w;
                if sd_rounded_rect(px, py, half_w - 0.5, half_h - 0.5, r) <= 0.0 {
                    break;
                }
                x0 += 1;
            }
            let x1 = w - x0;
            (x0 < x1).then_some((x0, x1))
        };

        // Top curved rows
        for y in 0..r_rows {
            if let Some((x0, x1)) = row_span(y) {
                rects.push(RECT {
                    left: self.rel_l + x0,
                    top: self.rel_t + y,
                    right: self.rel_l + x1,
                    bottom: self.rel_t + y + 1,
                });
            }
        }
        // Full-width center band as ONE single RECT
        if r_rows < h - r_rows {
            rects.push(RECT {
                left: self.rel_l,
                top: self.rel_t + r_rows,
                right: self.rel_r,
                bottom: self.rel_b - r_rows,
            });
        }
        // Bottom curved rows
        for y in (h - r_rows)..h {
            if let Some((x0, x1)) = row_span(y) {
                rects.push(RECT {
                    left: self.rel_l + x0,
                    top: self.rel_t + y,
                    right: self.rel_l + x1,
                    bottom: self.rel_t + y + 1,
                });
            }
        }

        if rects.is_empty() {
            return HRGN::default();
        }
        let header_size = std::mem::size_of::<RGNDATAHEADER>();
        let rects_size = rects.len() * std::mem::size_of::<RECT>();
        let mut buf = vec![0u8; header_size + rects_size];
        let header = RGNDATAHEADER {
            dwSize: header_size as u32,
            iType: RDH_RECTANGLES,
            nCount: rects.len() as u32,
            nRgnSize: rects_size as u32,
            rcBound: RECT {
                left: self.rel_l,
                top: self.rel_t,
                right: self.rel_r,
                bottom: self.rel_b,
            },
        };
        unsafe {
            std::ptr::copy_nonoverlapping(
                (&header as *const RGNDATAHEADER).cast::<u8>(),
                buf.as_mut_ptr(),
                header_size,
            );
            std::ptr::copy_nonoverlapping(
                rects.as_ptr().cast::<u8>(),
                buf.as_mut_ptr().add(header_size),
                rects_size,
            );
            ExtCreateRegion(None, buf.len() as u32, buf.as_ptr().cast::<RGNDATA>())
        }
    }

    fn same_clip(self, other: Self) -> bool {
        self.rel_l == other.rel_l
            && self.rel_t == other.rel_t
            && self.rel_r == other.rel_r
            && self.rel_b == other.rel_b
            && self.radius == other.radius
    }

    fn same_visual(self, other: Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.radius == other.radius
            && self.dpi == other.dpi
            && self.zoomed == other.zoomed
    }

    fn still_owned(self, hwnd: HWND) -> bool {
        unsafe {
            let actual = CreateRectRgn(0, 0, 0, 0);
            let expected = self.region();
            let matches = !actual.is_invalid()
                && !expected.is_invalid()
                && GetWindowRgn(hwnd, actual) != RGN_ERROR
                && EqualRgn(actual, expected).as_bool();
            if !actual.is_invalid() {
                let _ = DeleteObject(actual);
            }
            if !expected.is_invalid() {
                let _ = DeleteObject(expected);
            }
            matches
        }
    }

    fn shadow_pad(self) -> i32 {
        ((30 * self.dpi + 48) / 96).clamp(24, 52) as i32
    }

    fn grip_thickness(self) -> i32 {
        ((7 * self.dpi + 48) / 96).clamp(6, 12) as i32
    }
}

// =========================================================================
// ANALYTICAL SDF RENDERING (MACOS ANTI-ALIASED GLASS RIM + SOFT SHADOW)
// =========================================================================

#[inline(always)]
fn sd_rounded_rect(px: f32, py: f32, half_w: f32, half_h: f32, r: f32) -> f32 {
    let qx = px.abs() - (half_w - r);
    let qy = py.abs() - (half_h - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[inline(always)]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Uploads a premultiplied BGRA32 buffer to a layered window via `UpdateLayeredWindow`.
/// Immediately releases GDI bitmap & DC after upload so CPU heap overhead stays ~0 bytes.
unsafe fn upload_layered_bgra(
    hwnd: HWND,
    scr_x: i32,
    scr_y: i32,
    w: i32,
    h: i32,
    render: impl FnOnce(&mut [u8], usize, usize),
) -> bool {
    if w <= 0 || h <= 0 {
        return false;
    }
    let screen_dc = HDC::default();
    let mem_dc = CreateCompatibleDC(screen_dc);
    if mem_dc.is_invalid() {
        return false;
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
    let Ok(hbmp) = hbmp else {
        let _ = DeleteDC(mem_dc);
        return false;
    };
    if hbmp.is_invalid() || bits.is_null() {
        let _ = DeleteDC(mem_dc);
        return false;
    }

    let len = (w as usize) * (h as usize) * 4;
    let slice = std::slice::from_raw_parts_mut(bits as *mut u8, len);
    // CreateDIBSection returns zero-initialized memory; render ONLY the perimeter pixels!
    render(slice, w as usize, h as usize);

    let old_obj = SelectObject(mem_dc, hbmp);
    let pt_dst = POINT { x: scr_x, y: scr_y };
    let size = SIZE { cx: w, cy: h };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };

    let ok = UpdateLayeredWindow(
        hwnd,
        screen_dc,
        Some(&pt_dst),
        Some(&size),
        mem_dc,
        Some(&pt_src),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    )
    .is_ok();

    let _ = SelectObject(mem_dc, old_obj);
    let _ = DeleteObject(hbmp);
    let _ = DeleteDC(mem_dc);
    ok
}

/// Renders the anti-aliased macOS rounded window contour aligned 1:1 with `Shape::region()`:
/// - Outer 1px anti-aliased dark hairline centered on `d = 0.0` (exact clip boundary — smooths
///   1-bit staircase on both light and dark apps without heavy outer black dots)
/// - Inner 1px luminous macOS specular glass rim centered on `d = -1.0` (brighter on active
///   window & top bevel for authentic macOS elevation and dark-on-dark separation)
fn paint_macos_rim(buf: &mut [u8], w: usize, h: usize, radius: f32, active: bool) {
    let fw = w as f32;
    let fh = h as f32;
    let half_w = fw * 0.5;
    let half_h = fh * 0.5;
    let r = radius.clamp(2.0, half_w.min(half_h) - 2.0);
    let margin = (r.ceil() as usize + 5).min(w / 2).min(h / 2);

    let outer_peak = if active { 0.42f32 } else { 0.26f32 };
    let inner_base = if active { 0.20f32 } else { 0.10f32 };
    let top_boost = if active { 0.10f32 } else { 0.04f32 };

    for y in 0..h {
        let in_y_band = y < margin || y >= h - margin;
        let py = (y as f32 + 0.5) - half_h;
        let top_factor = 1.0 - ((y as f32) / (r + 12.0)).clamp(0.0, 1.0);
        let inner_peak = inner_base + top_boost * top_factor;
        let row = y * w * 4;

        let mut paint_px = |x: usize| {
            let px = (x as f32 + 0.5) - half_w;
            let d = sd_rounded_rect(px, py, half_w - 0.5, half_h - 0.5, r);
            if d < -2.3 || d > 0.75 {
                return;
            }
            // Outer anti-aliased dark contour: centered right on d = 0.0, softly feathered [-0.70 .. +0.65]
            let outer_a = smoothstep(-0.75, -0.08, d) * (1.0 - smoothstep(0.05, 0.65, d)) * outer_peak;
            // Inner luminous macOS specular glass bevel: centered at d = -1.0, [-1.90 .. -0.25]
            let inner_a = smoothstep(-1.95, -1.10, d) * (1.0 - smoothstep(-0.85, -0.20, d)) * inner_peak;

            // Porter-Duff source-over: inner specular over outer dark contour
            let out_a = (inner_a + outer_a * (1.0 - inner_a)).clamp(0.0, 1.0);
            if out_a <= 0.004 {
                return;
            }
            // Inner highlight is pure white (255), outer contour is subtle deep charcoal (10)
            let rgb_premul = (255.0 * inner_a + 10.0 * outer_a * (1.0 - inner_a)).clamp(0.0, 255.0) as u8;
            let a_byte = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;

            let idx = row + x * 4;
            buf[idx] = rgb_premul; // B
            buf[idx + 1] = rgb_premul; // G
            buf[idx + 2] = rgb_premul; // R
            buf[idx + 3] = a_byte; // A
        };

        if in_y_band {
            for x in 0..w {
                paint_px(x);
            }
        } else {
            let side = 4usize.min(w / 2);
            for x in 0..side {
                paint_px(x);
            }
            for x in (w - side)..w {
                paint_px(x);
            }
        }
    }
}

/// Renders a true dual-layer macOS Gaussian drop shadow around a floating window.
/// Skips the occluded interior completely for < 1.2ms render time.
fn paint_macos_shadow(
    buf: &mut [u8],
    sw: usize,
    sh: usize,
    pad: usize,
    radius: f32,
    scale: f32,
    active: bool,
) {
    let win_w = (sw.saturating_sub(pad * 2)) as f32;
    let win_h = (sh.saturating_sub(pad * 2)) as f32;
    if win_w <= 4.0 || win_h <= 4.0 {
        return;
    }
    let half_w = win_w * 0.5;
    let half_h = win_h * 0.5;
    let cx = pad as f32 + half_w;
    let cy = pad as f32 + half_h;
    let r = radius.clamp(2.0, half_w.min(half_h) - 2.0);

    let (peak_amb, sig_amb, peak_key, sig_key, dy_key) = if active {
        (0.24f32, 10.5 * scale, 0.34f32, 8.0 * scale, 5.5 * scale)
    } else {
        (0.14f32, 8.5 * scale, 0.18f32, 6.5 * scale, 3.5 * scale)
    };
    let inv_2sig_amb = 1.0 / (2.0 * sig_amb * sig_amb);
    let inv_2sig_key = 1.0 / (2.0 * sig_key * sig_key);

    let inner_x0 = pad + (r.ceil() as usize) + 2;
    let inner_x1 = sw.saturating_sub(inner_x0);
    let inner_y0 = pad + (r.ceil() as usize) + 2;
    let inner_y1 = sh.saturating_sub(inner_y0);
    let fpad = pad as f32;

    for y in 0..sh {
        let in_y_mid = y >= inner_y0 && y < inner_y1;
        let py = (y as f32 + 0.5) - cy;
        let edge_fade_y = smoothstep(0.0, 2.5, (y as f32).min((sh - 1 - y) as f32));
        let row = y * sw * 4;

        let mut paint_px = |x: usize| {
            let px = (x as f32 + 0.5) - cx;
            let d_amb = sd_rounded_rect(px, py, half_w - 0.5, half_h - 0.5, r);
            if d_amb < -2.0 || d_amb > fpad {
                return;
            }
            let d_key = sd_rounded_rect(px, py - dy_key, half_w - 2.5, half_h - 2.5, (r - 1.0).max(2.0));
            let a_amb = if d_amb > 0.0 {
                (-d_amb * d_amb * inv_2sig_amb).exp()
            } else {
                1.0
            } * peak_amb;
            let a_key = if d_key > 0.0 {
                (-d_key * d_key * inv_2sig_key).exp()
            } else {
                1.0
            } * peak_key;

            let edge_fade_x = smoothstep(0.0, 2.5, (x as f32).min((sw - 1 - x) as f32));
            let a = (1.0 - (1.0 - a_amb) * (1.0 - a_key)) * edge_fade_x * edge_fade_y;
            let a_byte = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            if a_byte == 0 {
                return;
            }
            // Premultiplied pure black shadow (RGB = 0, A = a_byte)
            buf[row + x * 4 + 3] = a_byte;
        };

        if !in_y_mid || inner_x0 >= inner_x1 {
            for x in 0..sw {
                paint_px(x);
            }
        } else {
            for x in 0..inner_x0 {
                paint_px(x);
            }
            for x in inner_x1..sw {
                paint_px(x);
            }
        }
    }
}

// =========================================================================
// HELPER WINDOW CLASSES (RIM, SHADOW, AND 7PX INVISIBLE RESIZE GRIP PROXY)
// =========================================================================

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn grip_hit_test(hwnd: HWND, screen_x: i32, screen_y: i32) -> isize {
    let mut r = RECT::default();
    if GetWindowRect(hwnd, &mut r).is_err() {
        return HTNOWHERE as isize;
    }
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let lx = screen_x - r.left;
    let ly = screen_y - r.top;
    let corner = 22i32;
    let edge = 16i32;
    let left = lx < corner;
    let right = lx >= w - corner;
    let top = ly < corner;
    let bottom = ly >= h - corner;

    if top && left {
        HTTOPLEFT as isize
    } else if top && right {
        HTTOPRIGHT as isize
    } else if bottom && left {
        HTBOTTOMLEFT as isize
    } else if bottom && right {
        HTBOTTOMRIGHT as isize
    } else if lx < edge {
        HTLEFT as isize
    } else if lx >= w - edge {
        HTRIGHT as isize
    } else if ly < edge {
        HTTOP as isize
    } else if ly >= h - edge {
        HTBOTTOM as isize
    } else {
        HTNOWHERE as isize
    }
}

unsafe extern "system" fn grip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            LRESULT(grip_hit_test(hwnd, sx, sy))
        }
        WM_SETCURSOR => {
            let ht = (lparam.0 & 0xFFFF) as u32;
            let cursor_id = match ht {
                HTLEFT | HTRIGHT => IDC_SIZEWE,
                HTTOP | HTBOTTOM => IDC_SIZENS,
                HTTOPLEFT | HTBOTTOMRIGHT => IDC_SIZENWSE,
                HTTOPRIGHT | HTBOTTOMLEFT => IDC_SIZENESW,
                _ => IDC_ARROW,
            };
            if let Ok(cur) = LoadCursorW(None, cursor_id) {
                SetCursor(cur);
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCLBUTTONDOWN => {
            let target_raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            if target_raw != 0 {
                let target = HWND(target_raw as *mut _);
                if IsWindow(target).as_bool() && !IsZoomed(target).as_bool() {
                    let _ = ReleaseCapture();
                    let _ = SetForegroundWindow(target);
                    let _ = PostMessageW(target, WM_NCLBUTTONDOWN, wparam, lparam);
                    return LRESULT(0);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn register_helper_classes() {
    let hinst: HINSTANCE = GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into();
    for (name, proc_fn) in [
        (CLS_RIM, overlay_wnd_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
        (CLS_SHADOW, overlay_wnd_proc),
        (CLS_GRIP, grip_wnd_proc),
    ] {
        let wide = to_wide(name);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc_fn),
            hInstance: hinst,
            hbrBackground: HBRUSH::default(),
            lpszClassName: PCWSTR(wide.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
    }
}

unsafe fn create_helper_window(cls_name: &str, ex_style: WINDOW_EX_STYLE) -> Option<HWND> {
    let hinst: HINSTANCE = GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into();
    let wide = to_wide(cls_name);
    let hwnd = CreateWindowExW(
        ex_style,
        PCWSTR(wide.as_ptr()),
        PCWSTR::null(),
        WS_POPUP,
        0,
        0,
        1,
        1,
        None,
        None,
        hinst,
        None,
    )
    .ok()?;
    if hwnd.0.is_null() {
        return None;
    }
    HELPER_HWNDS.with(|set| {
        set.borrow_mut().insert(hwnd.0 as isize);
    });
    Some(hwnd)
}

unsafe fn destroy_helper_window(hwnd: HWND) {
    if !hwnd.0.is_null() {
        HELPER_HWNDS.with(|set| {
            set.borrow_mut().remove(&(hwnd.0 as isize));
        });
        let _ = DestroyWindow(hwnd);
    }
}

// =========================================================================
// WINDOW INSPECTION & CLASSIFICATION
// =========================================================================

fn is_nc_enabled(hwnd: HWND) -> bool {
    let mut enabled = BOOL(0);
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_ENABLED,
            (&mut enabled as *mut BOOL).cast(),
            std::mem::size_of::<BOOL>() as u32,
        )
        .is_ok()
            && enabled.as_bool()
    }
}

fn set_nc_policy(hwnd: HWND, policy: DWMNCRENDERINGPOLICY) -> bool {
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            (&policy as *const DWMNCRENDERINGPOLICY).cast(),
            std::mem::size_of_val(&policy) as u32,
        )
        .is_ok()
    }
}

fn disable_nc_if_enabled(hwnd: HWND) -> bool {
    is_nc_enabled(hwnd) && set_nc_policy(hwnd, DWMNCRP_DISABLED)
}

/// On Windows 10, transitioning a Chromium/Electron window from `DWMNCRP_ENABLED` to
/// `DWMNCRP_DISABLED` leaves its child `Intermediate D3D Window` DirectComposition surface
/// offset by `-SM_CXFRAME` (-8..-9px) until a child `SetWindowPos` re-binds the DWM visual.
/// Nudging ONLY the child D3D window by (+1, 0) -> (0, 0) in one frame snaps the D3D swapchain
/// back to exact client coordinates with zero parent reflow and zero flicker!
unsafe fn resync_d3d_children(hwnd: HWND) {
    let cls = to_wide("Intermediate D3D Window");
    let mut child = HWND::default();
    loop {
        match FindWindowExW(hwnd, child, PCWSTR(cls.as_ptr()), PCWSTR::null()) {
            Ok(next) if !next.0.is_null() => {
                child = next;
                let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = SetWindowPos(child, HWND::default(), 1, 0, 0, 0, flags);
                let _ = SetWindowPos(child, HWND::default(), 0, 0, 0, 0, flags);
            }
            _ => break,
        }
    }
}

fn window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 96];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn has_scenic_ribbon(hwnd: HWND) -> bool {
    let wide = to_wide("UIRibbonCommandBarDock");
    unsafe {
        FindWindowExW(hwnd, HWND::default(), PCWSTR(wide.as_ptr()), PCWSTR::null())
            .map(|h| !h.0.is_null())
            .unwrap_or(false)
    }
}

fn client_bounds_in_window(hwnd: HWND, wr: RECT) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let mut cr = RECT::default();
        if GetClientRect(hwnd, &mut cr).is_err() || cr.right <= 0 || cr.bottom <= 0 {
            return None;
        }
        let mut tl = POINT { x: 0, y: 0 };
        let mut br = POINT {
            x: cr.right,
            y: cr.bottom,
        };
        if !ClientToScreen(hwnd, &mut tl).as_bool() || !ClientToScreen(hwnd, &mut br).as_bool() {
            return None;
        }
        let width = (wr.right - wr.left).max(0);
        let height = (wr.bottom - wr.top).max(0);
        let left = (tl.x - wr.left).clamp(0, width);
        let top = (tl.y - wr.top).clamp(0, height);
        let right = (br.x - wr.left).clamp(left, width);
        let bottom = (br.y - wr.top).clamp(top, height);
        Some((left, top, right, bottom))
    }
}

fn is_moving_or_sizing(hwnd: HWND, thread_id: u32) -> bool {
    unsafe {
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(thread_id, &mut gui).is_ok() && gui.hwndMoveSize == hwnd
    }
}

fn is_transparent_layered_widget(hwnd: HWND, style: u32, ex: u32) -> bool {
    if (ex & WS_EX_LAYERED.0) == 0 {
        return false;
    }
    let mut key = COLORREF(0);
    let mut alpha = 0u8;
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
    let ok = unsafe {
        GetLayeredWindowAttributes(hwnd, Some(&mut key), Some(&mut alpha), Some(&mut flags)).is_ok()
    };
    if !ok {
        return true;
    }
    if (flags.0 & LWA_ALPHA.0) != 0 && alpha < 230 {
        return true;
    }
    (style & WS_CAPTION.0 != WS_CAPTION.0) && (style & WS_THICKFRAME.0 == 0)
}

fn desired_shape(hwnd: HWND, radius: u32) -> Option<Shape> {
    unsafe {
        if is_helper_hwnd(hwnd.0 as isize) {
            return None;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if radius == 0
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || style & WS_CHILD.0 != 0
            || (style & WS_CAPTION.0 != WS_CAPTION.0 && style & WS_THICKFRAME.0 == 0)
            || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0 | WS_EX_TOPMOST.0)
                != 0
            || is_transparent_layered_widget(hwnd, style, ex)
        {
            return None;
        }

        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }

        let cls = window_class_name(hwnd);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
                | "Windows.UI.Core.CoreWindow"
                | "ForegroundStaging"
                | "MultitaskingViewFrame"
                | "TaskSwitcherWnd"
                | "XamlExplorerHostIslandWindow"
                | "#32768"
                | "tooltips_class32"
                | "CabinetWClass"
                | "ExploreWClass"
                | "GlassDockCornerRim"
                | "GlassDockCornerShadow"
                | "GlassDockCornerGrip"
        ) || has_scenic_ribbon(hwnd)
        {
            return None;
        }

        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok()?;
        let win_w = rect.right - rect.left;
        let win_h = rect.bottom - rect.top;
        if win_w < 180 || win_h < 100 || win_w > 32766 || win_h > 32766 {
            return None;
        }

        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }

        let zoomed = IsZoomed(hwnd).as_bool();
        let mut ext = RECT::default();
        let has_ext = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut ext as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
            && ext.right > ext.left
            && ext.bottom > ext.top;
        let check_rect = if has_ext { ext } else { rect };

        // Never round true borderless/exclusive fullscreen video or games
        let m = info.rcMonitor;
        let is_borderless =
            (style & WS_CAPTION.0 != WS_CAPTION.0) || (style & WS_THICKFRAME.0 == 0);
        if !zoomed
            && is_borderless
            && check_rect.left <= m.left + 1
            && check_rect.top <= m.top + 1
            && check_rect.right >= m.right - 1
            && check_rect.bottom >= m.bottom - 1
        {
            return None;
        }

        // Clamp off-screen frame (-8px on maximized windows) strictly to visible workarea/monitor bounds
        let clip_frame = if zoomed { info.rcWork } else { info.rcMonitor };
        let vis_screen = RECT {
            left: check_rect.left.max(clip_frame.left),
            top: check_rect.top.max(clip_frame.top),
            right: check_rect.right.min(clip_frame.right),
            bottom: check_rect.bottom.min(clip_frame.bottom),
        };
        let vis_l = (vis_screen.left - rect.left).clamp(0, win_w);
        let vis_t = (vis_screen.top - rect.top).clamp(0, win_h);
        let vis_r = (vis_screen.right - rect.left).clamp(vis_l, win_w);
        let vis_b = (vis_screen.bottom - rect.top).clamp(vis_t, win_h);

        // Only round modern custom-chrome apps whose client area covers the titlebar (ct <= vis_t + 4).
        // Classic Win32 native-titlebar apps (Notepad, dialogs) cannot clip their top titlebar on Win10
        // without reverting to blue Win7 Basic frames, so leaving them clean native avoids half-rounded bugs!
        let (cl, ct, cr, cb) = client_bounds_in_window(hwnd, rect)?;
        if ct > vis_t + 4 {
            return None;
        }
        let rel_l = cl.max(vis_l);
        let rel_t = ct.max(vis_t);
        let rel_r = cr.min(vis_r);
        let rel_b = cb.min(vis_b);
        let width = rel_r - rel_l;
        let height = rel_b - rel_t;
        if width < 140 || height < 80 {
            return None;
        }

        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let radius_px = ((radius.min(24) * dpi + 48) / 96) as i32;

        Some(Shape {
            rel_l,
            rel_t,
            rel_r,
            rel_b,
            scr_x: rect.left + rel_l,
            scr_y: rect.top + rel_t,
            width,
            height,
            radius: radius_px.max(4),
            dpi,
            zoomed,
            resizable: !zoomed && (style & WS_THICKFRAME.0 != 0),
        })
    }
}

fn same_window((raw, pid): WindowId) -> Option<(HWND, u32)> {
    let hwnd = HWND(raw as *mut _);
    let mut owner = 0;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
    (tid != 0 && pid == owner && pid != 0).then_some((hwnd, tid))
}

struct EnumAllCtx {
    our_pid: u32,
    dock_pid: u32,
    out: HashSet<WindowId>,
}

unsafe extern "system" fn enum_all_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumAllCtx);
    if is_helper_hwnd(hwnd.0 as isize) || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool()
    {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == ctx.our_pid || (ctx.dock_pid != 0 && pid == ctx.dock_pid) {
        return BOOL(1);
    }
    ctx.out.insert((hwnd.0 as isize, pid));
    BOOL(1)
}

fn enumerate_visible_windows(dock_pid: u32) -> HashSet<WindowId> {
    let mut ctx = EnumAllCtx {
        our_pid: std::process::id(),
        dock_pid,
        out: HashSet::with_capacity(64),
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_all_windows_proc),
            LPARAM(&mut ctx as *mut _ as isize),
        );
    }
    ctx.out
}

// =========================================================================
// PER-WINDOW DECORATOR STATE (RIM + SHADOW + 7PX RESIZE GRIP)
// =========================================================================

struct WindowEntry {
    shape: Shape,
    nc_changed: bool,
    active: bool,
    rim: Option<HWND>,
    shadow: Option<HWND>,
    grip: Option<HWND>,
    rim_visible: bool,
    shadow_visible: bool,
    grip_visible: bool,
    last_grip_size: (i32, i32, i32),
}

impl WindowEntry {
    unsafe fn ensure_helpers(&mut self, target: HWND) {
        if self.rim.is_none() {
            self.rim = create_helper_window(
                CLS_RIM,
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            );
        }
        if self.shadow.is_none() {
            self.shadow = create_helper_window(
                CLS_SHADOW,
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            );
        }
        if self.grip.is_none() {
            if let Some(gh) = create_helper_window(
                CLS_GRIP,
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            ) {
                let _ = SetLayeredWindowAttributes(gh, COLORREF(0), 1, LWA_ALPHA);
                SetWindowLongPtrW(gh, GWLP_USERDATA, target.0 as isize);
                self.grip = Some(gh);
            }
        }
    }

    unsafe fn hide_all(&mut self) {
        if let Some(h) = self.rim {
            if self.rim_visible {
                let _ = ShowWindow(h, SW_HIDE);
                self.rim_visible = false;
            }
        }
        if let Some(h) = self.shadow {
            if self.shadow_visible {
                let _ = ShowWindow(h, SW_HIDE);
                self.shadow_visible = false;
            }
        }
        if let Some(h) = self.grip {
            if self.grip_visible {
                let _ = ShowWindow(h, SW_HIDE);
                self.grip_visible = false;
            }
        }
    }

    unsafe fn destroy_all(&mut self) {
        if let Some(h) = self.rim.take() {
            destroy_helper_window(h);
        }
        if let Some(h) = self.shadow.take() {
            destroy_helper_window(h);
        }
        if let Some(h) = self.grip.take() {
            destroy_helper_window(h);
        }
        self.rim_visible = false;
        self.shadow_visible = false;
        self.grip_visible = false;
    }

    /// Repaint layered bitmaps ONLY when dimensions, radius, DPI, zoomed, or active state changed.
    unsafe fn redraw_layers(&mut self, shape: Shape, active: bool) {
        let scale = (shape.dpi as f32) / 96.0;
        let r_f = shape.radius as f32;

        if let Some(rim_hwnd) = self.rim {
            let _ = upload_layered_bgra(
                rim_hwnd,
                shape.scr_x,
                shape.scr_y,
                shape.width,
                shape.height,
                |buf, w, h| paint_macos_rim(buf, w, h, r_f, active),
            );
        }

        if let Some(sh_hwnd) = self.shadow {
            if !shape.zoomed {
                let pad = shape.shadow_pad();
                let sw = shape.width + pad * 2;
                let sh = shape.height + pad * 2;
                let _ = upload_layered_bgra(
                    sh_hwnd,
                    shape.scr_x - pad,
                    shape.scr_y - pad,
                    sw,
                    sh,
                    |buf, w, h| paint_macos_shadow(buf, w, h, pad as usize, r_f, scale, active),
                );
            } else if self.shadow_visible {
                let _ = ShowWindow(sh_hwnd, SW_HIDE);
                self.shadow_visible = false;
            }
        }

        if let Some(g_hwnd) = self.grip {
            if shape.resizable {
                let g = shape.grip_thickness();
                let gw = shape.width + g * 2;
                let gh = shape.height + g * 2;
                if self.last_grip_size != (gw, gh, g) {
                    let outer = CreateRectRgn(0, 0, gw, gh);
                    let inner = CreateRectRgn(g, g, gw - g, gh - g);
                    let ring = CreateRectRgn(0, 0, 0, 0);
                    if !outer.is_invalid() && !inner.is_invalid() && !ring.is_invalid() {
                        let _ = CombineRgn(ring, outer, inner, RGN_DIFF);
                        if SetWindowRgn(g_hwnd, ring, false) == 0 {
                            let _ = DeleteObject(ring);
                        }
                    } else if !ring.is_invalid() {
                        let _ = DeleteObject(ring);
                    }
                    if !outer.is_invalid() {
                        let _ = DeleteObject(outer);
                    }
                    if !inner.is_invalid() {
                        let _ = DeleteObject(inner);
                    }
                    self.last_grip_size = (gw, gh, g);
                }
            } else if self.grip_visible {
                let _ = ShowWindow(g_hwnd, SW_HIDE);
                self.grip_visible = false;
            }
        }
    }

    fn is_own_helper(&self, raw: isize) -> bool {
        self.rim.is_some_and(|h| h.0 as isize == raw)
            || self.shadow.is_some_and(|h| h.0 as isize == raw)
            || self.grip.is_some_and(|h| h.0 as isize == raw)
    }

    /// Position & Z-order helper layers strictly adjacent to `target` without stealing focus.
    /// Keeps `rim(target)` strictly BELOW other windows' shadows/grips so an overlapping top
    /// window's macOS drop shadow falls cleanly over the lower window's glass rim!
    unsafe fn sync_pos_and_z(&mut self, target: HWND, shape: Shape) {
        // Find the first window immediately ABOVE target that is NOT one of target's own helpers
        let mut above = GetWindow(target, GW_HWNDPREV).unwrap_or_default();
        while !above.0.is_null() && self.is_own_helper(above.0 as isize) {
            above = GetWindow(above, GW_HWNDPREV).unwrap_or_default();
        }
        let rim_after = if above.0.is_null()
            || (GetWindowLongW(above, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0) != 0
        {
            HWND_TOP
        } else {
            above
        };

        if let Some(rim_hwnd) = self.rim {
            let need_z = !self.rim_visible || !is_immediately_above(rim_hwnd, target);
            let mut flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            if !need_z {
                flags |= SWP_NOZORDER;
            }
            let _ = SetWindowPos(
                rim_hwnd,
                rim_after,
                shape.scr_x,
                shape.scr_y,
                0,
                0,
                flags,
            );
            self.rim_visible = true;
        }

        if let Some(sh_hwnd) = self.shadow {
            if !shape.zoomed {
                let pad = shape.shadow_pad();
                let need_z = !self.shadow_visible || !is_immediately_above(target, sh_hwnd);
                let mut flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                if !need_z {
                    flags |= SWP_NOZORDER;
                }
                let _ = SetWindowPos(
                    sh_hwnd,
                    target,
                    shape.scr_x - pad,
                    shape.scr_y - pad,
                    0,
                    0,
                    flags,
                );
                self.shadow_visible = true;
            } else if self.shadow_visible {
                let _ = ShowWindow(sh_hwnd, SW_HIDE);
                self.shadow_visible = false;
            }
        }

        if let Some(g_hwnd) = self.grip {
            if shape.resizable {
                let g = shape.grip_thickness();
                let anchor = self.shadow.filter(|_| self.shadow_visible).unwrap_or(target);
                let need_z = !self.grip_visible || !is_immediately_above(anchor, g_hwnd);
                let mut flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                if !need_z {
                    flags |= SWP_NOZORDER;
                }
                let _ = SetWindowPos(
                    g_hwnd,
                    anchor,
                    shape.scr_x - g,
                    shape.scr_y - g,
                    shape.width + g * 2,
                    shape.height + g * 2,
                    flags,
                );
                self.grip_visible = true;
            } else if self.grip_visible {
                let _ = ShowWindow(g_hwnd, SW_HIDE);
                self.grip_visible = false;
            }
        }
    }

    /// Ultra-fast drag-move reposition (0 redraws, 0 Z-order churn — 120fps locked tracking!)
    unsafe fn fast_move(&mut self, shape: Shape) {
        if let Some(rim_hwnd) = self.rim {
            if self.rim_visible {
                let _ = SetWindowPos(
                    rim_hwnd,
                    HWND::default(),
                    shape.scr_x,
                    shape.scr_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        if let Some(sh_hwnd) = self.shadow {
            if self.shadow_visible && !shape.zoomed {
                let pad = shape.shadow_pad();
                let _ = SetWindowPos(
                    sh_hwnd,
                    HWND::default(),
                    shape.scr_x - pad,
                    shape.scr_y - pad,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        if let Some(g_hwnd) = self.grip {
            if self.grip_visible && shape.resizable {
                let g = shape.grip_thickness();
                let _ = SetWindowPos(
                    g_hwnd,
                    HWND::default(),
                    shape.scr_x - g,
                    shape.scr_y - g,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
}

unsafe fn is_immediately_above(upper: HWND, lower: HWND) -> bool {
    GetWindow(upper, GW_HWNDNEXT).unwrap_or_default() == lower
}

// =========================================================================
// MAIN CORNERS MANAGER
// =========================================================================

#[derive(Default)]
struct Corners {
    applied: HashMap<WindowId, WindowEntry>,
    retry_after: HashMap<WindowId, Instant>,
}

impl Corners {
    /// Instant WinEvent fast-path when a tracked window moves or starts resizing.
    fn on_location_change(&mut self, raw: isize, radius: u32) {
        if radius == 0 {
            return;
        }
        let hwnd = HWND(raw as *mut _);
        let mut pid = 0u32;
        let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if tid == 0 || pid == 0 {
            return;
        }
        let key = (raw, pid);
        let Some(entry) = self.applied.get_mut(&key) else {
            return;
        };
        let Some(new_shape) = desired_shape(hwnd, radius) else {
            unsafe {
                entry.hide_all();
            }
            return;
        };

        if new_shape.same_visual(entry.shape) {
            // Pure move (no resize!) -> 120fps instant reposition!
            entry.shape = new_shape;
            unsafe {
                entry.fast_move(new_shape);
            }
        } else if is_moving_or_sizing(hwnd, tid) {
            // Active drag-resize -> hide rim/shadow/grip cleanly until mouse release!
            unsafe {
                entry.hide_all();
                if entry.shape.still_owned(hwnd) {
                    let _ = SetWindowRgn(hwnd, None, true);
                }
            }
        } else {
            // Programmatic / snap / maximize resize -> immediate crisp update!
            let active = unsafe { GetForegroundWindow() == hwnd };
            let was_zoomed = entry.shape.zoomed;
            unsafe {
                let nc_toggled = disable_nc_if_enabled(hwnd);
                if nc_toggled {
                    entry.nc_changed = true;
                }
                let mask = new_shape.region();
                if !mask.is_invalid() {
                    if SetWindowRgn(hwnd, mask, true) != 0 {
                        if nc_toggled || (was_zoomed && !new_shape.zoomed) {
                            resync_d3d_children(hwnd);
                        }
                        entry.shape = new_shape;
                        entry.active = active;
                        entry.redraw_layers(new_shape, active);
                        entry.sync_pos_and_z(hwnd, new_shape);
                    } else {
                        let _ = DeleteObject(mask);
                    }
                }
            }
        }
    }

    fn update(&mut self, radius: u32, targets: &HashSet<WindowId>) {
        let now = Instant::now();
        self.retry_after
            .retain(|key, until| targets.contains(key) && *until > now);

        let fg_raw = unsafe { GetForegroundWindow().0 as isize };

        // 1. Reconcile all tracked windows
        self.applied.retain(|&key, entry| {
            let Some((hwnd, tid)) = same_window(key) else {
                unsafe {
                    entry.destroy_all();
                }
                return false;
            };
            let want = if targets.contains(&key) && radius > 0 {
                desired_shape(hwnd, radius)
            } else {
                None
            };

            if let Some(shape) = want {
                // During active drag-resize (size changing), keep helpers hidden cleanly
                if !shape.same_visual(entry.shape) && is_moving_or_sizing(hwnd, tid) {
                    unsafe {
                        entry.hide_all();
                        if entry.shape.still_owned(hwnd) {
                            let _ = SetWindowRgn(hwnd, None, true);
                        }
                    }
                    return true;
                }

                let active = key.0 == fg_raw;
                let clip_ok = shape.same_clip(entry.shape) && entry.shape.still_owned(hwnd);
                let nc_ok = !is_nc_enabled(hwnd);
                let visual_ok = shape.same_visual(entry.shape) && active == entry.active;
                let was_zoomed = entry.shape.zoomed;

                unsafe {
                    if IsHungAppWindow(hwnd).as_bool() {
                        return true;
                    }
                    let mut nc_toggled = false;
                    if !nc_ok && disable_nc_if_enabled(hwnd) {
                        entry.nc_changed = true;
                        nc_toggled = true;
                    }
                    if !clip_ok {
                        let mask = shape.region();
                        if !mask.is_invalid() {
                            if SetWindowRgn(hwnd, mask, true) == 0 {
                                let _ = DeleteObject(mask);
                                if entry.nc_changed {
                                    set_nc_policy(hwnd, DWMNCRP_USEWINDOWSTYLE);
                                }
                                entry.destroy_all();
                                return false;
                            }
                        }
                    }
                    if nc_toggled || (was_zoomed && !shape.zoomed) {
                        resync_d3d_children(hwnd);
                    }
                    entry.ensure_helpers(hwnd);
                    if !visual_ok || !entry.rim_visible {
                        entry.redraw_layers(shape, active);
                    }
                    entry.sync_pos_and_z(hwnd, shape);
                    entry.shape = shape;
                    entry.active = active;
                }
                return true;
            }

            // No longer eligible (minimized / hidden / fullscreen / radius=0 / exit) -> restore cleanly!
            unsafe {
                entry.destroy_all();
                if IsWindow(hwnd).as_bool() && !IsHungAppWindow(hwnd).as_bool() {
                    if entry.shape.still_owned(hwnd) {
                        let _ = SetWindowRgn(hwnd, None, true);
                    }
                    if entry.nc_changed {
                        set_nc_policy(hwnd, DWMNCRP_USEWINDOWSTYLE);
                    }
                }
            }
            false
        });

        if radius == 0 {
            return;
        }

        // 2. Apply to newly eligible windows
        for &key in targets {
            if self.applied.contains_key(&key) || self.retry_after.contains_key(&key) {
                continue;
            }
            let Some((hwnd, tid)) = same_window(key) else {
                continue;
            };
            if is_moving_or_sizing(hwnd, tid) {
                continue;
            }
            let Some(shape) = desired_shape(hwnd, radius) else {
                continue;
            };
            unsafe {
                if IsHungAppWindow(hwnd).as_bool() {
                    continue;
                }
                let mask = shape.region();
                if mask.is_invalid() {
                    continue;
                }
                let nc_changed = disable_nc_if_enabled(hwnd);
                if SetWindowRgn(hwnd, mask, true) != 0 {
                    if nc_changed {
                        resync_d3d_children(hwnd);
                    }
                    let active = key.0 == fg_raw;
                    let mut entry = WindowEntry {
                        shape,
                        nc_changed,
                        active,
                        rim: None,
                        shadow: None,
                        grip: None,
                        rim_visible: false,
                        shadow_visible: false,
                        grip_visible: false,
                        last_grip_size: (0, 0, 0),
                    };
                    entry.ensure_helpers(hwnd);
                    entry.redraw_layers(shape, active);
                    entry.sync_pos_and_z(hwnd, shape);
                    self.applied.insert(key, entry);
                } else {
                    if nc_changed {
                        set_nc_policy(hwnd, DWMNCRP_USEWINDOWSTYLE);
                    }
                    let _ = DeleteObject(mask);
                    self.retry_after.insert(key, now + Duration::from_secs(5));
                }
            }
        }
    }
}

impl Drop for Corners {
    fn drop(&mut self) {
        self.update(0, &HashSet::new());
    }
}

// =========================================================================
// WINEVENT HOOKS & MAIN LOOP
// =========================================================================

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != 0 || id_child != 0 || hwnd.0.is_null() {
        return;
    }
    let raw = hwnd.0 as isize;
    if is_helper_hwnd(raw) {
        return;
    }
    EVENT_QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        if q.len() < 256 {
            q.push((event, raw));
        }
    });
}

fn parse_dock_pid() -> u32 {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--dock-pid" {
            if let Some(val) = args.next() {
                if let Ok(pid) = val.parse::<u32>() {
                    return pid;
                }
            }
        }
    }
    0
}

fn main() {
    if !std::env::args().any(|a| a == "--follow-dock") {
        return;
    }
    let dock_pid = parse_dock_pid();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        register_helper_classes();
    }

    let hook_ranges = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_OBJECT_DESTROY, EVENT_OBJECT_REORDER),
        (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
    ];
    let hooks: Vec<HWINEVENTHOOK> = unsafe {
        hook_ranges
            .iter()
            .map(|&(a, b)| {
                SetWinEventHook(
                    a,
                    b,
                    HMODULE::default(),
                    Some(win_event_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            })
            .collect()
    };

    let (send, recv) = mpsc::channel::<Snapshot>();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(snapshot) = serde_json::from_str(&line) else {
                break;
            };
            if send.send(snapshot).is_err() {
                break;
            }
        }
    });

    let mut corners = Corners::default();
    let mut radius: u32 = 0;
    let mut pipe_targets: HashSet<WindowId> = HashSet::new();
    let mut last_full_sync = Instant::now() - Duration::from_secs(10);
    let mut last_activity = Instant::now();

    loop {
        // 1. Check pipe from GlassDock (non-blocking)
        let mut pipe_changed = false;
        let mut disconnected = false;
        loop {
            match recv.try_recv() {
                Ok((next_radius, next_targets)) => {
                    if next_radius != radius {
                        pipe_changed = true;
                    }
                    radius = next_radius;
                    pipe_targets = next_targets;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
        if disconnected {
            break;
        }

        // 2. Pump Win32 messages (delivers WinEvent hooks & handles Grip resize proxy!)
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        // 3. Process queued WinEvents
        let events: Vec<(u32, isize)> =
            EVENT_QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
        let mut need_full_sync = pipe_changed;
        if !events.is_empty() {
            last_activity = Instant::now();
            // Deduplicate location changes per HWND in this frame
            let mut loc_seen: HashSet<isize> = HashSet::new();
            for (ev, raw) in events {
                if ev == EVENT_OBJECT_LOCATIONCHANGE {
                    if loc_seen.insert(raw) {
                        corners.on_location_change(raw, radius);
                    }
                } else {
                    need_full_sync = true;
                }
            }
        }

        // 4. Full reconciliation on WinEvent or gentle 180ms tick (catches Chrome ResetWindowRegion)
        if need_full_sync || last_full_sync.elapsed() >= Duration::from_millis(180) {
            last_full_sync = Instant::now();
            if radius == 0 {
                corners.update(0, &HashSet::new());
            } else {
                let mut targets = enumerate_visible_windows(dock_pid);
                for &(h, p) in &pipe_targets {
                    if p != dock_pid {
                        targets.insert((h, p));
                    }
                }
                corners.update(radius, &targets);
            }
        }

        // Adaptive sleep: 8ms during active dragging/events for 120fps tracking, 45ms when calm
        let sleep_ms = if last_activity.elapsed() < Duration::from_millis(500) {
            8
        } else {
            45
        };
        std::thread::sleep(Duration::from_millis(sleep_ms));
    }

    drop(corners);
    for h in hooks {
        if !h.is_invalid() {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdf_rounded_rect_boundary_is_accurate() {
        // Center is negative (inside)
        assert!(sd_rounded_rect(0.0, 0.0, 50.0, 50.0, 12.0) < -40.0);
        // Midpoint of right edge (x = 50, y = 0) is exactly 0
        assert!(sd_rounded_rect(50.0, 0.0, 50.0, 50.0, 12.0).abs() < 1e-4);
        // Outer square corner (50, 50) is outside by (sqrt(2) - 1) * r ≈ 4.97
        let d = sd_rounded_rect(50.0, 50.0, 50.0, 50.0, 12.0);
        assert!((d - 4.9705).abs() < 0.05);
    }

    #[test]
    fn rim_renders_perimeter_and_leaves_center_transparent() {
        let mut buf = vec![0u8; 80 * 80 * 4];
        paint_macos_rim(&mut buf, 80, 80, 12.0, true);
        // Center pixel (40, 40) must remain 100% transparent
        let center_a = buf[(40 * 80 + 40) * 4 + 3];
        assert_eq!(center_a, 0);
        // Top-middle edge pixel (40, 1) must have non-zero anti-aliased alpha
        let edge_a = buf[(1 * 80 + 40) * 4 + 3];
        assert!(edge_a > 20);
        // Extreme outer corner (0, 0) outside the 12px curve must be 0
        assert_eq!(buf[3], 0);
    }

    #[test]
    fn ext_region_matches_sdf_with_zero_pixel_error() {
        use windows::Win32::Graphics::Gdi::PtInRegion;
        for r in [8, 10, 12, 14, 15, 16, 20] {
            let s = Shape {
                rel_l: 9,
                rel_t: 0,
                rel_r: 209,
                rel_b: 160,
                scr_x: 0,
                scr_y: 0,
                width: 200,
                height: 160,
                radius: r,
                dpi: 96,
                zoomed: false,
                resizable: true,
            };
            let hrgn = s.region();
            assert!(!hrgn.is_invalid());
            let half_w = 100.0f32;
            let half_h = 80.0f32;
            let rf = r as f32;
            let mut mismatches = 0;
            for y in 0..160 {
                for x in 0..200 {
                    let in_rgn = unsafe { PtInRegion(hrgn, s.rel_l + x, s.rel_t + y).as_bool() };
                    let px = (x as f32 + 0.5) - half_w;
                    let py = (y as f32 + 0.5) - half_h;
                    let in_sdf = sd_rounded_rect(px, py, half_w - 0.5, half_h - 0.5, rf) <= 0.0;
                    if in_rgn != in_sdf {
                        mismatches += 1;
                    }
                }
            }
            unsafe {
                let _ = DeleteObject(hrgn);
            }
            assert_eq!(mismatches, 0, "ExtCreateRegion drifted from SDF at radius {r}");
        }
    }

    #[test]
    fn shadow_renders_outer_halo_and_leaves_center_empty() {
        let mut buf = vec![0u8; 120 * 120 * 4];
        paint_macos_shadow(&mut buf, 120, 120, 20, 12.0, 1.0, true);
        // Center inside window is untouched (0)
        assert_eq!(buf[(60 * 120 + 60) * 4 + 3], 0);
        // 4px below bottom edge of window (y = 104, x = 60) must have soft shadow alpha
        let sh_a = buf[(104 * 120 + 60) * 4 + 3];
        assert!(sh_a > 30);
    }
}
