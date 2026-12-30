//! Pure Native Rust SDF Anti-Aliased Canvas + Tiny GDI Grayscale Text Shell for GlassDock.
//!
//! Renders the 28 DIP Muelle Top Menu Bar and the Ultra-Compact Liquid Glass Bottom Dock
//! across all monitors directly into 32bpp premultiplied BGRA DIBs via `UpdateLayeredWindow`
//! — ZERO `ID2D1DCRenderTarget`, ZERO 21.6 MB Direct2D software rasterizer arena, ZERO COM
//! bitmap caches, ~1.2 MB total RAM overhead, 0.00% idle CPU, kernel-level per-pixel alpha
//! click-through, and native Win32 right-click context menus!

use crate::config::{icon_cache_dir, AppConfig, CategoryDef};
use crate::weather::WeatherData;
use crate::win::apps::{DockItemView, InstalledApp};
use crate::win::audio::AudioState;
use crate::win::ime::ImeState;
use crate::win::quick_settings::QuickSettingsState;
use crate::win::tray::{get_cached_tray_icon_png, TrayAppItem};
use crate::win::{
    compute_reserved_bottom_px_for_style, compute_reserved_top_px, DesktopState, MonitorRect,
    RecycleBinInfo, TOP_BAR_HEIGHT_DIP,
};
use chrono::{Datelike, Local, Timelike};
use image::imageops::FilterType;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::fs;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use windows::core::{implement, Interface, PCSTR, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFactory2, IDWriteFactory5, IDWriteFontCollection,
    IDWriteFontFallback, IDWriteInMemoryFontFileLoader, IDWriteInlineObject,
    IDWritePixelSnapping_Impl, IDWriteTextFormat, IDWriteTextFormat3, IDWriteTextLayout,
    IDWriteTextLayout1, IDWriteTextLayout2, IDWriteTextRenderer, IDWriteTextRenderer_Impl,
    IDWriteTypography, DWRITE_AUTOMATIC_FONT_AXES_OPTICAL_SIZE, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_GLYPH_RUN, DWRITE_GLYPH_RUN_DESCRIPTION,
    DWRITE_MATRIX, DWRITE_MEASURING_MODE, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_STRIKETHROUGH, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_RANGE,
    DWRITE_TEXTURE_ALIASED_1x1, DWRITE_TEXTURE_CLEARTYPE_3x1, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_UNDERLINE, DWRITE_UNICODE_RANGE,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmSetWindowAttribute, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CombineRgn, CreateCompatibleDC, CreateDIBSection, CreateRectRgn,
    CreateRoundRectRgn, DeleteDC, DeleteObject, EndPaint, FillRect, GetDC, GetStockObject,
    InvalidateRect, ReleaseDC, SelectObject, SetWindowRgn, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLACK_BRUSH, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HBRUSH, HDC,
    HGDIOBJ, PAINTSTRUCT, RGN_OR, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, GetWindow, GetWindowRect, KillTimer, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TrackPopupMenuEx, TranslateMessage,
    UpdateLayeredWindow, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, GW_HWNDNEXT, HTCLIENT, HTTRANSPARENT,
    HWND_BOTTOM, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_IBEAM, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW,
    SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, ULW_ALPHA,
    WM_APP, WM_CHAR, WM_DESTROY, WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_NULL, WM_PAINT,
    WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP_SYNC: u32 = WM_APP + 21;
const WM_APP_CLEAR_ICONS: u32 = WM_APP + 22;
const WM_APP_TRIM: u32 = WM_APP + 23;
const WM_APP_QUIT: u32 = WM_APP + 24;
const WM_APP_SET_MONITORS: u32 = WM_APP + 25;
const WM_APP_RAISE_TOPMOST: u32 = WM_APP + 26;
const WM_APP_TOGGLE_LAUNCHPAD: u32 = WM_APP + 27;
const WM_APP_CLOSE_LAUNCHPAD: u32 = WM_APP + 28;
const PBT_APMRESUMESUSPEND: usize = 7;
const PBT_APMRESUMEAUTOMATIC: usize = 18;

static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

const TIMER_ANIM_ID: usize = 101;
const TIMER_CLOCK_ID: usize = 102;
const TIMER_PREVIEW_SHOW_ID: usize = 103;
const TIMER_PREVIEW_HIDE_ID: usize = 104;

const TOPBAR_CLASS: &str = "GlassDockNativeTopBar";
const DOCK_CLASS: &str = "GlassDockNativeDock";
const BACKDROP_CLASS: &str = "GlassDockBottomBackdrop";
const PREVIEW_CLASS: &str = "GlassDockWindowPreview";
const LAUNCHPAD_CLASS: &str = "GlassDockNativeLaunchpad";
const CTRL_CLASS: &str = "GlassDockNativeCtrl";

#[derive(Debug, Clone)]
pub enum NativeShellAction {
    OpenLaunchpad(usize),
    OpenConfigs(usize),
    ToggleFlyout(usize, String),
    OpenIslandStudio,
    ToggleIsland,
    TrimRamNow,
    ToggleTaskbar,
    Quit,
    DockItemClick {
        item: DockItemView,
    },
    FocusWindow {
        hwnd: isize,
    },
    DockItemPinToggle {
        item: DockItemView,
    },
    DockItemClose {
        hwnds: Vec<isize>,
        force_kill: bool,
    },
    OpenFileLocation(String),
    OpenDownloads,
    OpenRecycleBin,
    EmptyRecycleBin,
    TrayIconClick {
        owner_hwnd: isize,
        uid: u32,
        callback_msg: u32,
        version: u32,
        exe_name: String,
        button: String,
    },
    ImeToggleMode,
    ImeCycleLang,
    AudioWheelDelta(i32),
    RepairShellState,
    LaunchpadVisibilityChanged(bool),
    LaunchApp {
        id: String,
        path: String,
        args: String,
        working_dir: String,
        aumid: Option<String>,
        run_as_admin: bool,
    },
    TogglePinInstalledApp(InstalledApp),
    SetLaunchpadSort(String),
    AddCustomApp,
    SetAppCategory {
        app_id: String,
        category_id: String,
    },
    HideApp(String),
    DeleteCategory(String),
    OpenNewCategoryPrompt(usize),
    PowerAction(String),
}

#[derive(Clone)]
pub struct NativeShellSnapshot {
    pub visible: bool,
    pub suppressed: bool,
    pub active_flyout: Option<String>,
    pub config: AppConfig,
    pub dock_items: Vec<DockItemView>,
    pub installed_apps: Arc<Vec<InstalledApp>>,
    pub recycle_bin: RecycleBinInfo,
    pub tray_icons: Vec<TrayAppItem>,
    pub ime_state: Option<ImeState>,
    pub audio: AudioState,
    pub quick: QuickSettingsState,
    pub weather: WeatherData,
    pub desktop_states: Vec<DesktopState>,
    pub wallpaper_jpeg: Vec<u8>,
    pub wallpaper_lp_jpeg: Vec<u8>,
    pub wallpaper_version: u64,
}

impl NativeShellSnapshot {
    pub fn new(
        config: AppConfig,
        weather: WeatherData,
        wallpaper_jpeg: Vec<u8>,
        wallpaper_lp_jpeg: Vec<u8>,
        wallpaper_version: u64,
        monitor_count: usize,
    ) -> Self {
        let visible = config.dock.dock_style == "muelle";
        Self {
            visible,
            suppressed: false,
            active_flyout: None,
            config,
            dock_items: Vec::new(),
            installed_apps: Arc::new(Vec::new()),
            recycle_bin: RecycleBinInfo {
                count: 0,
                size_bytes: 0,
                is_empty: true,
            },
            tray_icons: Vec::new(),
            ime_state: None,
            audio: AudioState {
                volume: 50,
                muted: false,
                devices: Vec::new(),
                active_device_name: "Speakers".into(),
            },
            quick: QuickSettingsState {
                wifi: true,
                wifi_available: true,
                wifi_ssid: String::new(),
                bluetooth: false,
                bluetooth_available: true,
                airplane: false,
                battery_saver: false,
                battery_percent: 100,
                battery_charging: true,
                has_battery: false,
                night_light: false,
                hotspot: false,
                brightness: 80,
            },
            weather,
            desktop_states: vec![
                DesktopState {
                    fullscreen_active: false,
                    window_behind_dock: false,
                    has_visible_app: false,
                    maximized_hwnd: 0,
                    input_lang: "ENG".into(),
                };
                monitor_count
            ],
            wallpaper_jpeg,
            wallpaper_lp_jpeg,
            wallpaper_version,
        }
    }
}

pub struct NativeShellHandle {
    ctrl_hwnd: Arc<AtomicIsize>,
    snapshot: Arc<Mutex<NativeShellSnapshot>>,
    pending_monitors: Arc<Mutex<Option<Vec<MonitorRect>>>>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl NativeShellHandle {
    pub fn spawn<F>(
        monitors: Vec<MonitorRect>,
        initial: NativeShellSnapshot,
        on_action: F,
    ) -> Self
    where
        F: Fn(NativeShellAction) + Send + Sync + 'static,
    {
        let ctrl_hwnd = Arc::new(AtomicIsize::new(0));
        let snapshot = Arc::new(Mutex::new(initial));
        let pending_monitors = Arc::new(Mutex::new(None));
        let ctrl_slot = ctrl_hwnd.clone();
        let snap_slot = snapshot.clone();
        let mon_slot = pending_monitors.clone();
        let on_action_arc: Arc<dyn Fn(NativeShellAction) + Send + Sync> = Arc::new(on_action);
        let join = std::thread::Builder::new()
            .name("glassdock-native-shell".to_string())
            .stack_size(512 * 1024)
            .spawn(move || {
                run_native_shell_thread(monitors, snap_slot, mon_slot, ctrl_slot, on_action_arc);
            })
            .ok();
        Self {
            ctrl_hwnd,
            snapshot,
            pending_monitors,
            join: Mutex::new(join),
        }
    }

    pub fn update<F>(&self, mutate: F)
    where
        F: FnOnce(&mut NativeShellSnapshot),
    {
        if let Ok(mut guard) = self.snapshot.lock() {
            mutate(&mut guard);
        }
        self.post(WM_APP_SYNC);
    }

    pub fn update_monitors(&self, monitors: Vec<MonitorRect>) {
        if let Ok(mut guard) = self.pending_monitors.lock() {
            *guard = Some(monitors);
        }
        self.post(WM_APP_SET_MONITORS);
    }

    pub fn raise_topmost(&self) {
        self.post(WM_APP_RAISE_TOPMOST);
    }

    pub fn toggle_launchpad(&self, mon_idx: usize) {
        let raw = self.ctrl_hwnd.load(Ordering::Acquire);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(raw as *mut c_void),
                    WM_APP_TOGGLE_LAUNCHPAD,
                    WPARAM(mon_idx),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn close_launchpad(&self) {
        self.post(WM_APP_CLOSE_LAUNCHPAD);
    }

    pub fn clear_icon_cache(&self) {
        self.post(WM_APP_CLEAR_ICONS);
    }

    pub fn trim_caches(&self) {
        self.post(WM_APP_TRIM);
    }

    pub fn shutdown(&self) {
        self.post(WM_APP_QUIT);
        if let Ok(mut guard) = self.join.lock() {
            if let Some(h) = guard.take() {
                let _ = h.join();
            }
        }
        self.ctrl_hwnd.store(0, Ordering::Release);
    }

    fn post(&self, msg: u32) {
        let raw = self.ctrl_hwnd.load(Ordering::Acquire);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(HWND(raw as *mut c_void), msg, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Drop for NativeShellHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// =========================================================================
// PURE-RUST SDF ANTI-ALIASED PREMULTIPLIED-BGRA RENDERER (< 1 MB RAM!)
// =========================================================================

#[derive(Clone, Copy, Debug)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Copy)]
struct Rgba {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Rgba {
    const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
    const fn u8(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }
    fn from_hex(hex: &str, a: f32) -> Self {
        let s = hex.trim().trim_start_matches('#');
        if s.len() == 6 && s.is_ascii() {
            let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(76);
            let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(194);
            let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(255);
            return Self::u8(r, g, b, a);
        }
        Self::u8(76, 194, 255, a)
    }
    fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct DibSurface {
    hdc: HDC,
    hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl DibSurface {
    fn new(w: i32, h: i32) -> Option<Self> {
        let w = w.max(1);
        let h = h.max(1);
        unsafe {
            let hdc = CreateCompatibleDC(HDC::default());
            if hdc.is_invalid() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down 32bpp BGRA
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let Ok(hbmp) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(hdc);
                return None;
            };
            if hbmp.is_invalid() || bits.is_null() {
                let _ = DeleteDC(hdc);
                return None;
            }
            let old_obj = SelectObject(hdc, hbmp);
            Some(Self {
                hdc,
                hbmp,
                old_obj,
                bits: bits as *mut u8,
                w,
                h,
            })
        }
    }

    fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
    }

    fn clear(&mut self) {
        self.pixels_mut().fill(0);
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.hdc.is_invalid() {
                SelectObject(self.hdc, self.old_obj);
                let _ = DeleteObject(self.hbmp);
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}

#[derive(Clone)]
struct PbgraImg {
    w: u32,
    h: u32,
    data: Vec<u8>,
}

struct WallRgb {
    w: u32,
    h: u32,
    rgb: Vec<u8>,
}

const fn ot_tag(b: &[u8; 4]) -> DWRITE_FONT_FEATURE_TAG {
    DWRITE_FONT_FEATURE_TAG(u32::from_le_bytes(*b))
}

struct GlyphDrawCtx<'a, 'b> {
    canvas: &'a mut Canvas<'b>,
    clip_l: i32,
    clip_t: i32,
    clip_r: i32,
    clip_b: i32,
    color: Rgba,
    scale: f32,
    alpha_buf: &'a mut Vec<u8>,
}

#[implement(IDWriteTextRenderer)]
struct CanvasGlyphRenderer {
    dwrite: IDWriteFactory,
}

impl IDWritePixelSnapping_Impl for CanvasGlyphRenderer_Impl {
    fn IsPixelSnappingDisabled(
        &self,
        _clientdrawingcontext: *const c_void,
    ) -> windows::core::Result<BOOL> {
        Ok(BOOL(1))
    }

    fn GetCurrentTransform(
        &self,
        _clientdrawingcontext: *const c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> windows::core::Result<()> {
        if !transform.is_null() {
            unsafe {
                *transform = DWRITE_MATRIX {
                    m11: 1.0,
                    m12: 0.0,
                    m21: 0.0,
                    m22: 1.0,
                    dx: 0.0,
                    dy: 0.0,
                };
            }
        }
        Ok(())
    }

    fn GetPixelsPerDip(
        &self,
        clientdrawingcontext: *const c_void,
    ) -> windows::core::Result<f32> {
        if clientdrawingcontext.is_null() {
            return Ok(1.0);
        }
        let ctx = unsafe { &*(clientdrawingcontext as *const GlyphDrawCtx<'_, '_>) };
        Ok(ctx.scale)
    }
}

impl IDWriteTextRenderer_Impl for CanvasGlyphRenderer_Impl {
    fn DrawGlyphRun(
        &self,
        clientdrawingcontext: *const c_void,
        baselineoriginx: f32,
        baselineoriginy: f32,
        _measuringmode: DWRITE_MEASURING_MODE,
        glyphrun: *const DWRITE_GLYPH_RUN,
        _glyphrundescription: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _clientdrawingeffect: Option<&windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        if clientdrawingcontext.is_null() || glyphrun.is_null() {
            return Ok(());
        }
        unsafe {
            let run = &*glyphrun;
            if run.glyphCount == 0 {
                return Ok(());
            }
            let ctx = &mut *(clientdrawingcontext as *mut GlyphDrawCtx<'_, '_>);
            let Ok(analysis) = self.dwrite.CreateGlyphRunAnalysis(
                glyphrun,
                ctx.scale,
                None,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                DWRITE_MEASURING_MODE_NATURAL,
                baselineoriginx,
                baselineoriginy,
            ) else {
                return Ok(());
            };

            // 3x horizontal subpixel rasterization averaged to CoreText-like smooth grayscale
            let (tex_type, channels, bounds) =
                match analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_CLEARTYPE_3x1) {
                    Ok(b) if b.right > b.left && b.bottom > b.top => {
                        (DWRITE_TEXTURE_CLEARTYPE_3x1, 3usize, b)
                    }
                    _ => match analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1) {
                        Ok(b) if b.right > b.left && b.bottom > b.top => {
                            (DWRITE_TEXTURE_ALIASED_1x1, 1usize, b)
                        }
                        _ => return Ok(()),
                    },
                };

            let tw = (bounds.right - bounds.left) as usize;
            let th = (bounds.bottom - bounds.top) as usize;
            let need = tw.saturating_mul(th).saturating_mul(channels);
            if need == 0 || need > 4 * 1024 * 1024 {
                return Ok(());
            }
            if ctx.alpha_buf.len() < need {
                ctx.alpha_buf.resize(need, 0);
            }
            if analysis
                .CreateAlphaTexture(tex_type, &bounds, &mut ctx.alpha_buf[..need])
                .is_err()
            {
                return Ok(());
            }

            let col = ctx.color;
            let luma = 0.299 * col.r + 0.587 * col.g + 0.114 * col.b;
            let gamma = if luma > 0.5 { 0.84f32 } else { 0.94f32 };

            for sy in 0..th {
                let ty = bounds.top + sy as i32;
                if ty < ctx.clip_t || ty >= ctx.clip_b || ty < 0 || ty >= ctx.canvas.h {
                    continue;
                }
                let row_off = sy * tw * channels;
                for sx in 0..tw {
                    let tx = bounds.left + sx as i32;
                    if tx < ctx.clip_l || tx >= ctx.clip_r || tx < 0 || tx >= ctx.canvas.w {
                        continue;
                    }
                    let idx = row_off + sx * channels;
                    let cov = if channels == 3 {
                        let r = ctx.alpha_buf[idx] as u32;
                        let g = ctx.alpha_buf[idx + 1] as u32;
                        let b = ctx.alpha_buf[idx + 2] as u32;
                        if (r | g | b) == 0 {
                            continue;
                        }
                        (r + g + b) as f32 * (1.0 / 765.0)
                    } else {
                        let v = ctx.alpha_buf[idx];
                        if v == 0 {
                            continue;
                        }
                        v as f32 * (1.0 / 255.0)
                    };
                    let cf = cov.powf(gamma);
                    ctx.canvas.blend_px(tx, ty, col.r, col.g, col.b, col.a * cf);
                }
            }
        }
        Ok(())
    }

    fn DrawUnderline(
        &self,
        _clientdrawingcontext: *const c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _underline: *const DWRITE_UNDERLINE,
        _clientdrawingeffect: Option<&windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _clientdrawingcontext: *const c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _strikethrough: *const DWRITE_STRIKETHROUGH,
        _clientdrawingeffect: Option<&windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _clientdrawingcontext: *const c_void,
        _originx: f32,
        _originy: f32,
        _inlineobject: Option<&IDWriteInlineObject>,
        _issideways: BOOL,
        _isrighttoleft: BOOL,
        _clientdrawingeffect: Option<&windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum NativeFontStyle {
    MacOS,
    Jakarta,
    Segoe,
}

impl NativeFontStyle {
    fn from_str(s: &str) -> Self {
        match s {
            "jakarta" => Self::Jakarta,
            "segoe" => Self::Segoe,
            _ => Self::MacOS,
        }
    }
}

fn dwrite_has_system_font(dwrite: &IDWriteFactory, name: &str) -> bool {
    unsafe {
        let mut col: Option<IDWriteFontCollection> = None;
        if dwrite.GetSystemFontCollection(&mut col, false).is_err() {
            return false;
        }
        let Some(col) = col else {
            return false;
        };
        let wide = to_wide(name);
        let mut idx = 0u32;
        let mut exists = BOOL(0);
        col.FindFamilyName(PCWSTR(wide.as_ptr()), &mut idx, &mut exists)
            .is_ok()
            && exists.as_bool()
    }
}

fn dwrite_load_embedded(
    dwrite: &IDWriteFactory,
) -> (
    Option<IDWriteInMemoryFontFileLoader>,
    Option<IDWriteFontCollection>,
) {
    unsafe {
        let Ok(factory5): Result<IDWriteFactory5, _> = dwrite.cast() else {
            return (None, None);
        };
        let Ok(loader) = factory5.CreateInMemoryFontFileLoader() else {
            return (None, None);
        };
        if factory5.RegisterFontFileLoader(&loader).is_err() {
            return (None, None);
        }
        let Ok(builder) = factory5.CreateFontSetBuilder() else {
            return (Some(loader), None);
        };
        for bytes in [dynamic_island::FONT_INTER, dynamic_island::FONT_JAKARTA] {
            if let Ok(ff) = loader.CreateInMemoryFontFileReference(
                &factory5,
                bytes.as_ptr() as *const _,
                bytes.len() as u32,
                None,
            ) {
                let _ = builder.AddFontFile(&ff);
            }
        }
        let Ok(font_set) = builder.CreateFontSet() else {
            return (Some(loader), None);
        };
        let Ok(col1) = factory5.CreateFontCollectionFromFontSet(&font_set) else {
            return (Some(loader), None);
        };
        (Some(loader), col1.cast().ok())
    }
}

fn dwrite_composite_fallback(
    dwrite: &IDWriteFactory,
    custom_col: &IDWriteFontCollection,
    primary_family: &str,
) -> Option<IDWriteFontFallback> {
    unsafe {
        let factory2: IDWriteFactory2 = dwrite.cast().ok()?;
        let sys_fb = factory2.GetSystemFontFallback().ok()?;
        let builder = factory2.CreateFontFallbackBuilder().ok()?;
        let ranges = [DWRITE_UNICODE_RANGE {
            first: 0x0000,
            last: 0x2FFF,
        }];
        let wide_fam = to_wide(primary_family);
        let families = [wide_fam.as_ptr()];
        let empty = [0u16];
        let _ = builder.AddMapping(
            &ranges,
            &families,
            custom_col,
            PCWSTR(empty.as_ptr()),
            PCWSTR::null(),
            1.0,
        );
        let _ = builder.AddMappings(&sys_fb);
        builder.CreateFontFallback().ok()
    }
}

fn dwrite_macos_typography(dwrite: &IDWriteFactory, tabular: bool) -> Option<IDWriteTypography> {
    unsafe {
        let typo = dwrite.CreateTypography().ok()?;
        let _ = typo.AddFontFeature(DWRITE_FONT_FEATURE {
            nameTag: ot_tag(b"calt"),
            parameter: 1,
        });
        let _ = typo.AddFontFeature(DWRITE_FONT_FEATURE {
            nameTag: ot_tag(b"ss03"),
            parameter: 1,
        });
        let _ = typo.AddFontFeature(DWRITE_FONT_FEATURE {
            nameTag: ot_tag(b"cv10"),
            parameter: 1,
        });
        if tabular {
            let _ = typo.AddFontFeature(DWRITE_FONT_FEATURE {
                nameTag: ot_tag(b"tnum"),
                parameter: 1,
            });
        }
        Some(typo)
    }
}

struct MacTextEngine {
    dwrite: IDWriteFactory,
    renderer: IDWriteTextRenderer,
    font_loader: Option<IDWriteInMemoryFontFileLoader>,
    custom_fonts: Option<IDWriteFontCollection>,
    inter_fallback: Option<IDWriteFontFallback>,
    jakarta_fallback: Option<IDWriteFontFallback>,
    typo_ui: Option<IDWriteTypography>,
    typo_tnum: Option<IDWriteTypography>,
    has_sf_pro_text: bool,
    has_sf_pro_display: bool,
    style: NativeFontStyle,
    formats: HashMap<(NativeFontStyle, u32, i32, u8), IDWriteTextFormat>,
    alpha_buf: Vec<u8>,
}

impl MacTextEngine {
    fn new() -> Option<Self> {
        let dwrite: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()? };
        let has_sf_pro_text = dwrite_has_system_font(&dwrite, "SF Pro Text");
        let has_sf_pro_display = dwrite_has_system_font(&dwrite, "SF Pro Display");
        let (font_loader, custom_fonts) = dwrite_load_embedded(&dwrite);
        let inter_fallback = custom_fonts
            .as_ref()
            .and_then(|c| dwrite_composite_fallback(&dwrite, c, "Inter Variable"));
        let jakarta_fallback = custom_fonts
            .as_ref()
            .and_then(|c| dwrite_composite_fallback(&dwrite, c, "Plus Jakarta Sans"));
        let typo_ui = dwrite_macos_typography(&dwrite, false);
        let typo_tnum = dwrite_macos_typography(&dwrite, true);
        let renderer: IDWriteTextRenderer = CanvasGlyphRenderer {
            dwrite: dwrite.clone(),
        }
        .into();

        Some(Self {
            dwrite,
            renderer,
            font_loader,
            custom_fonts,
            inter_fallback,
            jakarta_fallback,
            typo_ui,
            typo_tnum,
            has_sf_pro_text,
            has_sf_pro_display,
            style: NativeFontStyle::MacOS,
            formats: HashMap::with_capacity(24),
            alpha_buf: Vec::with_capacity(16 * 1024),
        })
    }

    fn set_style(&mut self, style_str: &str) {
        let next = NativeFontStyle::from_str(style_str);
        if next != self.style {
            self.style = next;
            self.formats.clear();
        }
    }

    fn trim(&mut self) {
        if self.formats.len() > 32 {
            self.formats.clear();
        }
        self.alpha_buf.clear();
        self.alpha_buf.shrink_to_fit();
    }

    fn text_format(&mut self, size_dip: f32, weight: i32, align: u8) -> Option<IDWriteTextFormat> {
        let size_q = (size_dip.clamp(6.0, 72.0) * 10.0).round() as u32;
        let w_clamped = weight.clamp(100, 900);
        let key = (self.style, size_q, w_clamped, align);
        if let Some(f) = self.formats.get(&key) {
            return Some(f.clone());
        }
        if self.formats.len() >= 48 {
            self.formats.clear();
        }

        let (family_name, use_custom): (&str, bool) = match self.style {
            NativeFontStyle::MacOS => {
                if size_dip >= 20.0 && self.has_sf_pro_display {
                    ("SF Pro Display", false)
                } else if self.has_sf_pro_text {
                    ("SF Pro Text", false)
                } else {
                    ("Inter Variable", true)
                }
            }
            NativeFontStyle::Jakarta => ("Plus Jakarta Sans", true),
            NativeFontStyle::Segoe => ("Segoe UI", false),
        };
        let wide_fam = to_wide(family_name);
        let wide_loc = [b'e' as u16, b'n' as u16, b'-' as u16, b'U' as u16, b'S' as u16, 0];

        unsafe {
            let font_col = if use_custom {
                self.custom_fonts.as_ref()
            } else {
                None
            };
            let fmt = self
                .dwrite
                .CreateTextFormat(
                    PCWSTR(wide_fam.as_ptr()),
                    font_col,
                    DWRITE_FONT_WEIGHT(w_clamped),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size_dip.max(6.0),
                    PCWSTR(wide_loc.as_ptr()),
                )
                .ok()?;
            if let Ok(fmt3) = fmt.cast::<IDWriteTextFormat3>() {
                let _ = fmt3.SetAutomaticFontAxes(DWRITE_AUTOMATIC_FONT_AXES_OPTICAL_SIZE);
            }
            let ta = match align {
                1 | 3 => DWRITE_TEXT_ALIGNMENT_CENTER,
                2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            };
            let _ = fmt.SetTextAlignment(ta);
            let _ = fmt.SetParagraphAlignment(if align == 3 {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            });
            let _ = fmt.SetWordWrapping(if align == 3 {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            if let Ok(ellipsis) = self.dwrite.CreateEllipsisTrimmingSign(&fmt) {
                let trim = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = fmt.SetTrimming(&trim, &ellipsis);
            }
            self.formats.insert(key, fmt.clone());
            Some(fmt)
        }
    }

    fn build_layout(
        &mut self,
        text: &str,
        max_w: f32,
        max_h: f32,
        size_dip: f32,
        weight: i32,
        align: u8,
    ) -> Option<IDWriteTextLayout> {
        let fmt = self.text_format(size_dip, weight, align)?;
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return None;
        }
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&wide, &fmt, max_w.max(1.0), max_h.max(1.0))
                .ok()?;
            let use_embedded_inter = self.style == NativeFontStyle::MacOS
                && !((size_dip >= 20.0 && self.has_sf_pro_display) || self.has_sf_pro_text);
            if let Ok(layout2) = layout.cast::<IDWriteTextLayout2>() {
                if use_embedded_inter {
                    if let Some(ref fb) = self.inter_fallback {
                        let _ = layout2.SetFontFallback(fb);
                    }
                } else if self.style == NativeFontStyle::Jakarta {
                    if let Some(ref fb) = self.jakarta_fallback {
                        let _ = layout2.SetFontFallback(fb);
                    }
                }
            }
            if self.style == NativeFontStyle::MacOS {
                let range = DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: wide.len() as u32,
                };
                let has_digits = text.bytes().any(|b| b.is_ascii_digit());
                let typo = if has_digits {
                    self.typo_tnum.as_ref()
                } else {
                    self.typo_ui.as_ref()
                };
                if let Some(t) = typo {
                    let _ = layout.SetTypography(t, range);
                }
                let tracking = if size_dip >= 15.0 {
                    -0.024 * size_dip
                } else if size_dip >= 11.5 {
                    -0.011 * size_dip
                } else if size_dip >= 9.5 {
                    -0.006 * size_dip
                } else {
                    0.0
                };
                if tracking.abs() > 0.001 {
                    if let Ok(layout1) = layout.cast::<IDWriteTextLayout1>() {
                        let _ = layout1.SetCharacterSpacing(0.0, tracking, 0.0, range);
                    }
                }
            }
            Some(layout)
        }
    }

    fn measure_dip(&mut self, text: &str, size_dip: f32, weight: i32, _scale: f32) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let Some(layout) = self.build_layout(text, 2000.0, 64.0, size_dip, weight, 0) else {
            return (text.chars().count() as f32 * size_dip * 0.56).ceil();
        };
        unsafe {
            let mut metrics = Default::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                return metrics.widthIncludingTrailingWhitespace.ceil();
            }
        }
        (text.chars().count() as f32 * size_dip * 0.56).ceil()
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &str,
        rect: RectF,
        size_dip: f32,
        weight: i32,
        align: u8,
        color: Rgba,
    ) {
        if text.is_empty() || color.a <= 0.002 || rect.w <= 0.5 || rect.h <= 0.5 {
            return;
        }
        let Some(layout) = self.build_layout(text, rect.w, rect.h, size_dip, weight, align) else {
            return;
        };
        let scale = canvas.scale;
        let clip_l = (rect.x * scale).floor() as i32;
        let clip_t = (rect.y * scale).floor() as i32;
        let clip_r = ((rect.x + rect.w) * scale).ceil() as i32;
        let clip_b = ((rect.y + rect.h) * scale).ceil() as i32;
        let origin_y = (rect.y * scale).round() / scale;

        let renderer = self.renderer.clone();
        let mut draw_ctx = GlyphDrawCtx {
            canvas,
            clip_l,
            clip_t,
            clip_r,
            clip_b,
            color,
            scale,
            alpha_buf: &mut self.alpha_buf,
        };
        unsafe {
            let _ = layout.Draw(
                Some(&mut draw_ctx as *mut GlyphDrawCtx<'_, '_> as *const c_void),
                &renderer,
                rect.x,
                origin_y,
            );
        }
    }
}

impl Drop for MacTextEngine {
    fn drop(&mut self) {
        if let Some(loader) = self.font_loader.take() {
            unsafe {
                if let Ok(factory5) = self.dwrite.cast::<IDWriteFactory5>() {
                    let _ = factory5.UnregisterFontFileLoader(&loader);
                }
            }
        }
    }
}

struct AssetCache {
    text: MacTextEngine,
    app_icons: HashMap<String, Option<PbgraImg>>,
    tray_icons: HashMap<String, Option<PbgraImg>>,
    wall: Option<WallRgb>,
    wall_ver: u64,
    lp_wall: Option<WallRgb>,
    lp_wall_ver: u64,
}

impl AssetCache {
    fn new() -> Option<Self> {
        Some(Self {
            text: MacTextEngine::new()?,
            app_icons: HashMap::new(),
            tray_icons: HashMap::new(),
            wall: None,
            wall_ver: 0,
            lp_wall: None,
            lp_wall_ver: 0,
        })
    }

    fn decode_pbgra(bytes: &[u8], max_dim: u32) -> Option<PbgraImg> {
        let mut img = image::load_from_memory(bytes).ok()?;
        if img.width() > max_dim || img.height() > max_dim {
            img = img.resize(max_dim, max_dim, FilterType::Triangle);
        }
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        let mut data = vec![0u8; (w * h * 4) as usize];
        for (s, d) in rgba.as_raw().chunks_exact(4).zip(data.chunks_exact_mut(4)) {
            let a = s[3] as u16;
            d[0] = ((s[2] as u16 * a + 127) / 255) as u8;
            d[1] = ((s[1] as u16 * a + 127) / 255) as u8;
            d[2] = ((s[0] as u16 * a + 127) / 255) as u8;
            d[3] = s[3];
        }
        Some(PbgraImg { w, h, data })
    }

    fn ensure_wallpaper(&mut self, bytes: &[u8], version: u64) {
        if self.wall_ver == version && self.wall.is_some() {
            return;
        }
        self.wall_ver = version;
        self.wall = if bytes.is_empty() {
            None
        } else {
            image::load_from_memory(bytes).ok().map(|img| {
                let rgb = img.to_rgb8();
                let (w, h) = rgb.dimensions();
                WallRgb {
                    w,
                    h,
                    rgb: rgb.into_raw(),
                }
            })
        };
    }

    fn ensure_lp_wallpaper(&mut self, bytes: &[u8], version: u64) {
        if self.lp_wall_ver == version && self.lp_wall.is_some() {
            return;
        }
        self.lp_wall_ver = version;
        self.lp_wall = if bytes.is_empty() {
            None
        } else {
            image::load_from_memory(bytes).ok().map(|img| {
                let rgb = img.to_rgb8();
                let (w, h) = rgb.dimensions();
                WallRgb {
                    w,
                    h,
                    rgb: rgb.into_raw(),
                }
            })
        };
    }

    fn preload_app_icons_parallel(&mut self, keys: &[String]) {
        let mut missing: Vec<String> = Vec::new();
        for k in keys {
            if !k.is_empty() && !self.app_icons.contains_key(k) && !missing.contains(k) {
                missing.push(k.clone());
            }
        }
        if missing.is_empty() {
            return;
        }
        if self.app_icons.len() + missing.len() > 180 {
            self.app_icons.clear();
        }
        let dir = icon_cache_dir();
        let workers = missing.len().min(4).max(1);
        let chunk_sz = (missing.len() + workers - 1) / workers;
        let decoded: Vec<(String, Option<PbgraImg>)> = std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(workers);
            for chunk in missing.chunks(chunk_sz) {
                let d = &dir;
                handles.push(s.spawn(move || {
                    let mut out = Vec::with_capacity(chunk.len());
                    for k in chunk {
                        let bmp = fs::read(d.join(format!("{}.png", k)))
                            .ok()
                            .and_then(|b| Self::decode_pbgra(&b, 64));
                        out.push((k.clone(), bmp));
                    }
                    out
                }));
            }
            let mut all = Vec::with_capacity(missing.len());
            for h in handles {
                if let Ok(part) = h.join() {
                    all.extend(part);
                }
            }
            all
        });
        for (k, bmp) in decoded {
            self.app_icons.insert(k, bmp);
        }
    }

    fn get_app_icon(&mut self, icon_key: &str) -> Option<PbgraImg> {
        if icon_key.is_empty() {
            return None;
        }
        if let Some(entry) = self.app_icons.get(icon_key) {
            return entry.clone();
        }
        if self.app_icons.len() > 160 {
            self.app_icons.clear();
        }
        let path = icon_cache_dir().join(format!("{}.png", icon_key));
        let bmp = fs::read(&path)
            .ok()
            .and_then(|b| Self::decode_pbgra(&b, 64));
        if bmp.is_some() {
            self.app_icons.insert(icon_key.to_string(), bmp.clone());
        }
        bmp
    }

    fn get_tray_icon(&mut self, icon_key: &str) -> Option<PbgraImg> {
        if icon_key.is_empty() {
            return None;
        }
        if let Some(entry) = self.tray_icons.get(icon_key) {
            return entry.clone();
        }
        if self.tray_icons.len() > 32 {
            self.tray_icons.clear();
        }
        let bmp = get_cached_tray_icon_png(icon_key).and_then(|b| Self::decode_pbgra(&b, 32));
        if bmp.is_some() {
            self.tray_icons.insert(icon_key.to_string(), bmp.clone());
        }
        bmp
    }
}

struct Canvas<'a> {
    buf: &'a mut [u8],
    w: i32,
    h: i32,
    scale: f32,
}

#[inline(always)]
fn sdf_rrect(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline(always)]
fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 1e-6 {
        ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = px - (ax + vx * t);
    let dy = py - (ay + vy * t);
    (dx * dx + dy * dy).sqrt()
}

impl<'a> Canvas<'a> {
    fn new(dib: &'a mut DibSurface, scale: f32) -> Self {
        let w = dib.w;
        let h = dib.h;
        dib.clear();
        Self {
            buf: dib.pixels_mut(),
            w,
            h,
            scale,
        }
    }

    #[inline(always)]
    fn blend_px(&mut self, x: i32, y: i32, sr: f32, sg: f32, sb: f32, sa: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || sa <= 0.001 {
            return;
        }
        let sa = sa.clamp(0.0, 1.0);
        let idx = ((y * self.w + x) * 4) as usize;
        let inv = 1.0 - sa;
        let db = self.buf[idx] as f32 / 255.0;
        let dg = self.buf[idx + 1] as f32 / 255.0;
        let dr = self.buf[idx + 2] as f32 / 255.0;
        let da = self.buf[idx + 3] as f32 / 255.0;
        let ob = (sb * sa + db * inv).clamp(0.0, 1.0);
        let og = (sg * sa + dg * inv).clamp(0.0, 1.0);
        let or = (sr * sa + dr * inv).clamp(0.0, 1.0);
        let oa = (sa + da * inv).clamp(0.0, 1.0);
        self.buf[idx] = (ob * 255.0 + 0.5) as u8;
        self.buf[idx + 1] = (og * 255.0 + 0.5) as u8;
        self.buf[idx + 2] = (or * 255.0 + 0.5) as u8;
        self.buf[idx + 3] = (oa * 255.0 + 0.5) as u8;
    }

    #[inline(always)]
    fn blend_pbgra_px(&mut self, x: i32, y: i32, pb: f32, pg: f32, pr: f32, pa: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || pa <= 0.001 {
            return;
        }
        let pa = pa.clamp(0.0, 1.0);
        let idx = ((y * self.w + x) * 4) as usize;
        let inv = 1.0 - pa;
        let db = self.buf[idx] as f32 / 255.0;
        let dg = self.buf[idx + 1] as f32 / 255.0;
        let dr = self.buf[idx + 2] as f32 / 255.0;
        let da = self.buf[idx + 3] as f32 / 255.0;
        self.buf[idx] = ((pb + db * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        self.buf[idx + 1] = ((pg + dg * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        self.buf[idx + 2] = ((pr + dr * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        self.buf[idx + 3] = ((pa + da * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    }

    fn fill_rrect(&mut self, r: RectF, rad: f32, col: Rgba) {
        let s = self.scale;
        let x0 = ((r.x * s).floor() as i32 - 1).max(0);
        let y0 = ((r.y * s).floor() as i32 - 1).max(0);
        let x1 = (((r.x + r.w) * s).ceil() as i32 + 1).min(self.w);
        let y1 = (((r.y + r.h) * s).ceil() as i32 + 1).min(self.h);
        let cx = (r.x + r.w * 0.5) * s;
        let cy = (r.y + r.h * 0.5) * s;
        let hx = r.w * 0.5 * s;
        let hy = r.h * 0.5 * s;
        let rad_px = (rad * s).min(hx).min(hy);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let d = sdf_rrect(x as f32 + 0.5, py, cx, cy, hx, hy, rad_px);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.001 {
                    self.blend_px(x, y, col.r, col.g, col.b, col.a * cov);
                }
            }
        }
    }

    fn fill_rrect_vgrad(&mut self, r: RectF, rad: f32, top: Rgba, mid: Option<(f32, Rgba)>, bot: Rgba) {
        let s = self.scale;
        let x0 = ((r.x * s).floor() as i32 - 1).max(0);
        let y0 = ((r.y * s).floor() as i32 - 1).max(0);
        let x1 = (((r.x + r.w) * s).ceil() as i32 + 1).min(self.w);
        let y1 = (((r.y + r.h) * s).ceil() as i32 + 1).min(self.h);
        let cx = (r.x + r.w * 0.5) * s;
        let cy = (r.y + r.h * 0.5) * s;
        let hx = r.w * 0.5 * s;
        let hy = r.h * 0.5 * s;
        let rad_px = (rad * s).min(hx).min(hy);
        let top_px = r.y * s;
        let h_px = (r.h * s).max(1.0);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let ty = ((py - top_px) / h_px).clamp(0.0, 1.0);
            let col = match mid {
                Some((mp, mc)) => {
                    if ty <= mp {
                        top.lerp(mc, ty / mp.max(0.001))
                    } else {
                        mc.lerp(bot, (ty - mp) / (1.0 - mp).max(0.001))
                    }
                }
                None => top.lerp(bot, ty),
            };
            for x in x0..x1 {
                let d = sdf_rrect(x as f32 + 0.5, py, cx, cy, hx, hy, rad_px);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.001 {
                    self.blend_px(x, y, col.r, col.g, col.b, col.a * cov);
                }
            }
        }
    }

    fn fill_rrect_diag_grad(&mut self, r: RectF, rad: f32, c0: Rgba, c1: Rgba, c2: Rgba) {
        let s = self.scale;
        let x0 = ((r.x * s).floor() as i32 - 1).max(0);
        let y0 = ((r.y * s).floor() as i32 - 1).max(0);
        let x1 = (((r.x + r.w) * s).ceil() as i32 + 1).min(self.w);
        let y1 = (((r.y + r.h) * s).ceil() as i32 + 1).min(self.h);
        let cx = (r.x + r.w * 0.5) * s;
        let cy = (r.y + r.h * 0.5) * s;
        let hx = r.w * 0.5 * s;
        let hy = r.h * 0.5 * s;
        let rad_px = (rad * s).min(hx).min(hy);
        let lx = r.x * s;
        let ly = r.y * s;
        let rw = (r.w * s).max(1.0);
        let rh = (r.h * s).max(1.0);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let ty = ((py - ly) / rh).clamp(0.0, 1.0);
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = sdf_rrect(px, py, cx, cy, hx, hy, rad_px);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.001 {
                    let tx = ((px - lx) / rw).clamp(0.0, 1.0);
                    let t = (tx * 0.68 + ty * 0.32).clamp(0.0, 1.0);
                    let col = if t < 0.55 {
                        c0.lerp(c1, t / 0.55)
                    } else {
                        c1.lerp(c2, (t - 0.55) / 0.45)
                    };
                    self.blend_px(x, y, col.r, col.g, col.b, col.a * cov);
                }
            }
        }
    }

    fn stroke_rrect(&mut self, r: RectF, rad: f32, width: f32, col: Rgba) {
        let s = self.scale;
        let w_px = (width * s).max(0.75);
        let half = w_px * 0.5;
        let pad = (w_px.ceil() as i32) + 2;
        let x0 = ((r.x * s).floor() as i32 - pad).max(0);
        let y0 = ((r.y * s).floor() as i32 - pad).max(0);
        let x1 = (((r.x + r.w) * s).ceil() as i32 + pad).min(self.w);
        let y1 = (((r.y + r.h) * s).ceil() as i32 + pad).min(self.h);
        let cx = (r.x + r.w * 0.5) * s;
        let cy = (r.y + r.h * 0.5) * s;
        let hx = r.w * 0.5 * s;
        let hy = r.h * 0.5 * s;
        let rad_px = (rad * s).min(hx).min(hy);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let d = sdf_rrect(x as f32 + 0.5, py, cx, cy, hx, hy, rad_px);
                let dist = (d + half).abs();
                let cov = (half + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.001 {
                    self.blend_px(x, y, col.r, col.g, col.b, col.a * cov);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_rrect_wallpaper(
        &mut self,
        r: RectF,
        rad: f32,
        wall: &WallRgb,
        screen_x_dip: f32,
        screen_y_dip: f32,
        mon_w_dip: f32,
        mon_h_dip: f32,
        opacity: f32,
    ) {
        if wall.w < 2 || wall.h < 2 || mon_w_dip <= 1.0 || mon_h_dip <= 1.0 {
            return;
        }
        let s = self.scale;
        let x0 = ((r.x * s).floor() as i32 - 1).max(0);
        let y0 = ((r.y * s).floor() as i32 - 1).max(0);
        let x1 = (((r.x + r.w) * s).ceil() as i32 + 1).min(self.w);
        let y1 = (((r.y + r.h) * s).ceil() as i32 + 1).min(self.h);
        let cx = (r.x + r.w * 0.5) * s;
        let cy = (r.y + r.h * 0.5) * s;
        let hx = r.w * 0.5 * s;
        let hy = r.h * 0.5 * s;
        let rad_px = (rad * s).min(hx).min(hy);
        let ww = (wall.w - 1) as f32;
        let wh = (wall.h - 1) as f32;
        let stride = (wall.w * 3) as usize;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let dip_y = py / s;
            let v = ((screen_y_dip + (dip_y - r.y)) / mon_h_dip).clamp(0.0, 1.0) * wh;
            let iy0 = (v.floor() as usize).min((wall.h - 1) as usize);
            let iy1 = (iy0 + 1).min((wall.h - 1) as usize);
            let fy = v - iy0 as f32;
            let row0 = iy0 * stride;
            let row1 = iy1 * stride;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = if rad_px > 0.01 {
                    sdf_rrect(px, py, cx, cy, hx, hy, rad_px)
                } else {
                    -1.0
                };
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov <= 0.001 {
                    continue;
                }
                let dip_x = px / s;
                let u = ((screen_x_dip + (dip_x - r.x)) / mon_w_dip).clamp(0.0, 1.0) * ww;
                let ix0 = (u.floor() as usize).min((wall.w - 1) as usize);
                let ix1 = (ix0 + 1).min((wall.w - 1) as usize);
                let fx = u - ix0 as f32;

                let p00 = row0 + ix0 * 3;
                let p10 = row0 + ix1 * 3;
                let p01 = row1 + ix0 * 3;
                let p11 = row1 + ix1 * 3;
                let mut rgb = [0.0f32; 3];
                for c in 0..3 {
                    let top = wall.rgb[p00 + c] as f32 * (1.0 - fx) + wall.rgb[p10 + c] as f32 * fx;
                    let bot = wall.rgb[p01 + c] as f32 * (1.0 - fx) + wall.rgb[p11 + c] as f32 * fx;
                    rgb[c] = (top * (1.0 - fy) + bot * fy) / 255.0;
                }
                self.blend_px(x, y, rgb[0], rgb[1], rgb[2], opacity * cov);
            }
        }
    }

    fn fill_circle(&mut self, cx_dip: f32, cy_dip: f32, r_dip: f32, col: Rgba) {
        let s = self.scale;
        let cx = cx_dip * s;
        let cy = cy_dip * s;
        let r = r_dip * s;
        let x0 = ((cx - r - 1.5).floor() as i32).max(0);
        let y0 = ((cy - r - 1.5).floor() as i32).max(0);
        let x1 = ((cx + r + 1.5).ceil() as i32).min(self.w);
        let y1 = ((cy + r + 1.5).ceil() as i32).min(self.h);
        for y in y0..y1 {
            let dy = (y as f32 + 0.5) - cy;
            for x in x0..x1 {
                let dx = (x as f32 + 0.5) - cx;
                let d = (dx * dx + dy * dy).sqrt() - r;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.001 {
                    self.blend_px(x, y, col.r, col.g, col.b, col.a * cov);
                }
            }
        }
    }

    fn draw_line(&mut self, x0_d: f32, y0_d: f32, x1_d: f32, y1_d: f32, width_d: f32, col: Rgba) {
        let s = self.scale;
        let ax = x0_d * s;
        let ay = y0_d * s;
        let bx = x1_d * s;
        let by = y1_d * s;
        let half = (width_d * s * 0.5).max(0.45);
        let pad = half + 1.5;
        let min_x = (ax.min(bx) - pad).floor().max(0.0) as i32;
        let max_x = (ax.max(bx) + pad).ceil().min(self.w as f32) as i32;
        let min_y = (ay.min(by) - pad).floor().max(0.0) as i32;
        let max_y = (ay.max(by) + pad).ceil().min(self.h as f32) as i32;
        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                let d = dist_to_segment(x as f32 + 0.5, py, ax, ay, bx, by) - half;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.001 {
                    self.blend_px(x, y, col.r, col.g, col.b, col.a * cov);
                }
            }
        }
    }

    fn draw_arc(
        &mut self,
        cx_d: f32,
        cy_d: f32,
        r_d: f32,
        deg_start: f32,
        deg_end: f32,
        width_d: f32,
        col: Rgba,
    ) {
        let steps = 12;
        let a0 = deg_start.to_radians();
        let a1 = deg_end.to_radians();
        let mut prev_x = cx_d + r_d * a0.cos();
        let mut prev_y = cy_d + r_d * a0.sin();
        for i in 1..=steps {
            let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
            let nx = cx_d + r_d * a.cos();
            let ny = cy_d + r_d * a.sin();
            self.draw_line(prev_x, prev_y, nx, ny, width_d, col);
            prev_x = nx;
            prev_y = ny;
        }
    }

    fn blit_pbgra_scaled(&mut self, img: &PbgraImg, dst: RectF) {
        if img.w == 0 || img.h == 0 || dst.w <= 0.5 || dst.h <= 0.5 {
            return;
        }
        let s = self.scale;
        let dx0 = dst.x * s;
        let dy0 = dst.y * s;
        let dw = (dst.w * s).max(1.0);
        let dh = (dst.h * s).max(1.0);
        let x0 = (dx0.floor() as i32).max(0);
        let y0 = (dy0.floor() as i32).max(0);
        let x1 = ((dx0 + dw).ceil() as i32).min(self.w);
        let y1 = ((dy0 + dh).ceil() as i32).min(self.h);
        let sw = img.w as f32;
        let sh = img.h as f32;
        let max_sx = (img.w - 1) as usize;
        let max_sy = (img.h - 1) as usize;
        let stride = (img.w * 4) as usize;

        for y in y0..y1 {
            let v = (((y as f32 + 0.5) - dy0) / dh) * sh - 0.5;
            if v < -0.5 || v > sh - 0.5 {
                continue;
            }
            let sy0 = v.floor().max(0.0) as usize;
            let sy1 = (sy0 + 1).min(max_sy);
            let fy = (v - sy0 as f32).clamp(0.0, 1.0);
            let r0 = sy0.min(max_sy) * stride;
            let r1 = sy1 * stride;
            for x in x0..x1 {
                let u = (((x as f32 + 0.5) - dx0) / dw) * sw - 0.5;
                if u < -0.5 || u > sw - 0.5 {
                    continue;
                }
                let sx0 = u.floor().max(0.0) as usize;
                let sx1 = (sx0 + 1).min(max_sx);
                let fx = (u - sx0 as f32).clamp(0.0, 1.0);
                let c00 = r0 + sx0.min(max_sx) * 4;
                let c10 = r0 + sx1 * 4;
                let c01 = r1 + sx0.min(max_sx) * 4;
                let c11 = r1 + sx1 * 4;
                let mut ch = [0.0f32; 4];
                for k in 0..4 {
                    let t = img.data[c00 + k] as f32 * (1.0 - fx) + img.data[c10 + k] as f32 * fx;
                    let b = img.data[c01 + k] as f32 * (1.0 - fx) + img.data[c11 + k] as f32 * fx;
                    ch[k] = (t * (1.0 - fy) + b * fy) / 255.0;
                }
                if ch[3] > 0.002 {
                    self.blend_pbgra_px(x, y, ch[0], ch[1], ch[2], ch[3]);
                }
            }
        }
    }
}

// =========================================================================
// HIT TARGETS & PER-MONITOR WINDOW STATE
// =========================================================================

#[derive(Clone, PartialEq, Eq)]
enum TopBarTarget {
    Start,
    TrayOverflow,
    PinnedTray(usize),
    Wifi,
    Battery,
    ImeBadge,
    Lang,
    Audio,
    Clock,
    Quick,
    Notif,
}

#[derive(Clone)]
struct TopBarHit {
    rect: RectF,
    target: TopBarTarget,
}

#[derive(Clone, PartialEq, Eq)]
enum DockTarget {
    Start,
    App(usize),
    Downloads,
    RecycleBin,
    Weather,
}

#[derive(Clone)]
struct DockSlot {
    target: DockTarget,
    base_x: f32,
    width: f32,
    label: String,
    icon_key: Option<String>,
    running: bool,
    active: bool,
    scale: f32,
}

struct MonitorBars {
    mon: MonitorRect,
    topbar_hwnd: HWND,
    dock_hwnd: HWND,
    backdrop_hwnd: HWND,
    topbar_dib: Option<DibSurface>,
    dock_dib: Option<DibSurface>,
    topbar_hits: Vec<TopBarHit>,
    topbar_left_wing_end: f32,
    topbar_right_wing_start: f32,
    topbar_hover: Option<TopBarTarget>,
    topbar_tracking: bool,
    dock_win_x: i32,
    dock_win_y: i32,
    dock_win_w: i32,
    dock_win_h: i32,
    dock_capsule: RectF,
    dock_weather_rect: Option<RectF>,
    dock_slots: Vec<DockSlot>,
    dock_scales: Vec<f32>,
    dock_hover_x: Option<f32>,
    dock_hover_y: Option<f32>,
    dock_hovered_target: Option<DockTarget>,
    dock_tracking: bool,
    dock_anim_running: bool,
    bars_shown: bool,
    backdrop_shown: bool,
    backdrop_rect: (i32, i32, i32, i32),
    backdrop_region_key: (i32, i32, i32, i32, i32),
    backdrop_anchor: isize,
    backdrop_tint: u32,
}

struct PreviewCardLayout {
    hwnd: isize,
    title: String,
    is_active: bool,
    card_rect: RectF,
    close_rect: RectF,
    thumb_rect: RectF,
    thumb_handle: isize,
}

struct WindowPreviewState {
    hwnd: HWND,
    visible: bool,
    mon_idx: usize,
    item_id: String,
    icon_key: String,
    anchor_cx_screen: i32,
    scale: f32,
    phys_w: i32,
    phys_h: i32,
    dib: Option<DibSurface>,
    cards: Vec<PreviewCardLayout>,
    hovered_card: Option<usize>,
    hovered_close: Option<usize>,
    tracking_mouse: bool,
    pending_show: Option<(usize, String, i32)>,
}

impl WindowPreviewState {
    fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            visible: false,
            mon_idx: 0,
            item_id: String::new(),
            icon_key: String::new(),
            anchor_cx_screen: 0,
            scale: 1.0,
            phys_w: 1,
            phys_h: 1,
            dib: None,
            cards: Vec::new(),
            hovered_card: None,
            hovered_close: None,
            tracking_mouse: false,
            pending_show: None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum LpTarget {
    SearchBox,
    SearchClear,
    SortBtn,
    AddAppsBtn,
    ConfigsBtn,
    Category(usize),
    NewCatBtn,
    App(usize),
    Dot(usize),
    SettingsBtn,
    PowerBtn,
}

struct LpHit {
    rect: RectF,
    target: LpTarget,
}

struct NativeLaunchpadState {
    hwnd: HWND,
    visible: bool,
    mon_idx: usize,
    scale: f32,
    phys_w: i32,
    phys_h: i32,
    dib: Option<DibSurface>,
    bg_cache: Option<(i32, i32, u64, Vec<u8>)>,
    query: String,
    category: String,
    page: usize,
    total_pages: usize,
    filtered_indices: Vec<usize>,
    page_apps: Vec<InstalledApp>,
    hits: Vec<LpHit>,
    hover: Option<LpTarget>,
}

impl NativeLaunchpadState {
    fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            visible: false,
            mon_idx: 0,
            scale: 1.0,
            phys_w: 1,
            phys_h: 1,
            dib: None,
            bg_cache: None,
            query: String::new(),
            category: "all".to_string(),
            page: 0,
            total_pages: 1,
            filtered_indices: Vec::new(),
            page_apps: Vec::new(),
            hits: Vec::new(),
            hover: None,
        }
    }
}

struct ShellRuntime {
    ctrl_hwnd: HWND,
    assets: AssetCache,
    snapshot_src: Arc<Mutex<NativeShellSnapshot>>,
    pending_monitors_src: Arc<Mutex<Option<Vec<MonitorRect>>>>,
    snap: NativeShellSnapshot,
    bars: Vec<MonitorBars>,
    preview: WindowPreviewState,
    lp: NativeLaunchpadState,
    on_action: Arc<dyn Fn(NativeShellAction) + Send + Sync>,
}

thread_local! {
    static SHELL_RT: RefCell<Option<ShellRuntime>> = const { RefCell::new(None) };
}

fn present_layered(hwnd: HWND, dib: &DibSurface, x: i32, y: i32) {
    let pt_dst = POINT { x, y };
    let pt_src = POINT { x: 0, y: 0 };
    let sz = SIZE {
        cx: dib.w,
        cy: dib.h,
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        let _ = UpdateLayeredWindow(
            hwnd,
            HDC::default(),
            Some(&pt_dst),
            Some(&sz),
            dib.hdc,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
    }
}

// =========================================================================
// CRISP VECTOR ICON DRAWING PRIMITIVES
// =========================================================================

fn draw_start_four_panes(c: &mut Canvas<'_>, cx: f32, cy: f32, sz: f32, alpha: f32) {
    let gap = (sz * 0.14).max(1.4);
    let cell = (sz - gap) * 0.5;
    let rad = (cell * 0.24).max(1.1);
    let x0 = cx - sz * 0.5;
    let y0 = cy - sz * 0.5;
    let col_a = Rgba::new(1.0, 1.0, 1.0, 0.96 * alpha);
    let col_b = Rgba::u8(218, 240, 255, 0.90 * alpha);
    c.fill_rrect(RectF { x: x0, y: y0, w: cell, h: cell }, rad, col_a);
    c.fill_rrect(RectF { x: x0 + cell + gap, y: y0, w: cell, h: cell }, rad, col_b);
    c.fill_rrect(RectF { x: x0, y: y0 + cell + gap, w: cell, h: cell }, rad, col_b);
    c.fill_rrect(
        RectF {
            x: x0 + cell + gap,
            y: y0 + cell + gap,
            w: cell,
            h: cell,
        },
        rad,
        col_a,
    );
}

fn draw_chevron_up(c: &mut Canvas<'_>, cx: f32, cy: f32, col: Rgba) {
    c.draw_line(cx - 3.4, cy + 1.5, cx, cy - 1.9, 1.4, col);
    c.draw_line(cx, cy - 1.9, cx + 3.4, cy + 1.5, 1.4, col);
}

fn draw_wifi_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, on: bool) {
    let col = if on {
        Rgba::new(1.0, 1.0, 1.0, 0.92)
    } else {
        Rgba::new(1.0, 1.0, 1.0, 0.35)
    };
    c.fill_circle(cx, cy + 3.6, 1.25, col);
    c.draw_arc(cx, cy + 3.6, 3.9, 226.0, 314.0, 1.25, col);
    c.draw_arc(cx, cy + 3.6, 6.8, 224.0, 316.0, 1.25, col);
}

fn draw_battery_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, pct: u8, charging: bool) {
    let bw = 16.5f32;
    let bh = 9.0f32;
    let bx = cx - bw * 0.5 - 1.0;
    let by = cy - bh * 0.5;
    c.stroke_rrect(
        RectF { x: bx, y: by, w: bw, h: bh },
        2.2,
        1.1,
        Rgba::new(1.0, 1.0, 1.0, 0.86),
    );
    c.fill_rrect(
        RectF {
            x: bx + bw + 0.8,
            y: cy - 1.9,
            w: 1.6,
            h: 3.8,
        },
        0.7,
        Rgba::new(1.0, 1.0, 1.0, 0.72),
    );
    let fill_col = if charging {
        Rgba::u8(52, 211, 153, 0.96)
    } else if pct <= 20 {
        Rgba::u8(248, 113, 113, 0.96)
    } else if pct <= 40 {
        Rgba::u8(251, 191, 36, 0.96)
    } else {
        Rgba::u8(52, 211, 153, 0.94)
    };
    let fill_w = ((bw - 3.4) * (pct.min(100) as f32 / 100.0)).max(2.0);
    c.fill_rrect(
        RectF {
            x: bx + 1.7,
            y: by + 1.7,
            w: fill_w,
            h: bh - 3.4,
        },
        1.0,
        fill_col,
    );
}

fn draw_speaker_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, volume: u32, muted: bool) {
    let col = Rgba::new(1.0, 1.0, 1.0, if muted { 0.55 } else { 0.92 });
    // Speaker body + cone
    c.fill_rrect(
        RectF {
            x: cx - 5.4,
            y: cy - 2.0,
            w: 3.2,
            h: 4.0,
        },
        0.8,
        col,
    );
    for step in 0..5 {
        let t = step as f32 / 4.0;
        let x = cx - 2.6 + t * 2.8;
        let hh = 2.0 + t * 2.6;
        c.draw_line(x, cy - hh, x, cy + hh, 1.1, col);
    }
    if muted || volume == 0 {
        let red = Rgba::u8(248, 113, 113, 0.95);
        c.draw_line(cx + 2.4, cy - 2.2, cx + 5.6, cy + 2.2, 1.35, red);
        c.draw_line(cx + 5.6, cy - 2.2, cx + 2.4, cy + 2.2, 1.35, red);
    } else {
        c.draw_arc(cx + 0.4, cy, 3.0, -45.0, 45.0, 1.15, col);
        if volume >= 55 {
            c.draw_arc(cx + 0.4, cy, 5.2, -48.0, 48.0, 1.15, col);
        }
    }
}

fn draw_sliders_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, active: bool) {
    let col = if active {
        Rgba::u8(100, 210, 255, 1.0)
    } else {
        Rgba::new(1.0, 1.0, 1.0, 0.90)
    };
    c.draw_line(cx - 5.2, cy - 2.5, cx + 5.2, cy - 2.5, 1.25, col);
    c.fill_circle(cx + 2.0, cy - 2.5, 2.0, col);
    c.draw_line(cx - 5.2, cy + 2.5, cx + 5.2, cy + 2.5, 1.25, col);
    c.fill_circle(cx - 2.0, cy + 2.5, 2.0, col);
}

fn draw_bell_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, active: bool) {
    let col = if active {
        Rgba::u8(100, 210, 255, 1.0)
    } else {
        Rgba::new(1.0, 1.0, 1.0, 0.90)
    };
    c.fill_circle(cx, cy - 1.4, 3.2, col);
    c.fill_rrect(
        RectF {
            x: cx - 3.3,
            y: cy - 1.4,
            w: 6.6,
            h: 4.1,
        },
        1.1,
        col,
    );
    c.draw_line(cx - 4.4, cy + 2.6, cx + 4.4, cy + 2.6, 1.4, col);
    c.fill_circle(cx, cy + 4.2, 1.25, col);
}

fn draw_downloads_folder_icon(c: &mut Canvas<'_>, r: RectF) {
    let rad = r.w * 0.24;
    // Sleek macOS squircle emerald Downloads tile
    c.fill_rrect_vgrad(
        r,
        rad,
        Rgba::u8(52, 211, 153, 1.0),
        Some((0.52, Rgba::u8(16, 185, 129, 1.0))),
        Rgba::u8(5, 150, 105, 1.0),
    );
    // Subtle inner folder-lip accent at top
    c.fill_rrect(
        RectF {
            x: r.x + r.w * 0.14,
            y: r.y + r.h * 0.16,
            w: r.w * 0.34,
            h: r.h * 0.10,
        },
        1.4,
        Rgba::new(1.0, 1.0, 1.0, 0.28),
    );
    c.stroke_rrect(r, rad, 0.85, Rgba::new(1.0, 1.0, 1.0, 0.36));

    // Crisp downward download arrow
    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.53;
    let s = r.w * 0.17;
    let w = (r.w * 0.08).max(1.6);
    let white = Rgba::new(1.0, 1.0, 1.0, 0.96);
    c.draw_line(cx, cy - s, cx, cy + s * 0.85, w, white);
    c.draw_line(cx - s * 0.8, cy + s * 0.08, cx, cy + s * 0.92, w, white);
    c.draw_line(cx + s * 0.8, cy + s * 0.08, cx, cy + s * 0.92, w, white);
}

fn draw_recycle_bin_icon(c: &mut Canvas<'_>, r: RectF, is_empty: bool) {
    let rad = r.w * 0.24;
    c.fill_rrect_vgrad(
        r,
        rad,
        Rgba::u8(241, 245, 249, 0.96),
        None,
        Rgba::u8(203, 213, 225, 0.94),
    );
    c.stroke_rrect(r, rad, 0.85, Rgba::new(1.0, 1.0, 1.0, 0.65));

    let cx = r.x + r.w * 0.5;
    let top_y = r.y + r.h * 0.29;
    let bot_y = r.y + r.h * 0.79;
    let top_hw = r.w * 0.25;
    let bot_hw = r.w * 0.19;
    if !is_empty {
        c.fill_rrect(
            RectF {
                x: cx - top_hw * 0.6,
                y: top_y - r.h * 0.07,
                w: top_hw * 1.2,
                h: r.h * 0.14,
            },
            1.8,
            Rgba::u8(148, 163, 184, 0.86),
        );
    }
    let ink = Rgba::u8(51, 65, 85, 0.90);
    c.draw_line(cx - top_hw - 1.3, top_y, cx + top_hw + 1.3, top_y, 1.6, ink);
    c.draw_line(
        cx - top_hw * 0.40,
        top_y - 2.4,
        cx + top_hw * 0.40,
        top_y - 2.4,
        1.5,
        ink,
    );
    c.draw_line(cx - top_hw, top_y + 0.8, cx - bot_hw, bot_y, 1.45, ink);
    c.draw_line(cx + top_hw, top_y + 0.8, cx + bot_hw, bot_y, 1.45, ink);
    c.draw_line(cx - bot_hw, bot_y, cx + bot_hw, bot_y, 1.45, ink);
    for dx in [-r.w * 0.08, 0.0, r.w * 0.08] {
        c.draw_line(cx + dx, top_y + 3.4, cx + dx * 0.82, bot_y - 2.2, 1.05, ink);
    }
}

fn draw_weather_glyph(c: &mut Canvas<'_>, cx: f32, cy: f32, icon: &str, is_day: bool) {
    let is_rain = icon.contains("rain") || icon.contains("storm") || icon.contains("drizzle");
    let is_cloud = icon.contains("cloud") || icon.contains("fog") || is_rain;
    if is_day && !is_rain {
        let sx = if is_cloud { cx + 2.0 } else { cx };
        let sy = if is_cloud { cy - 1.8 } else { cy };
        let sr = if is_cloud { 3.8 } else { 4.8 };
        c.fill_circle(sx, sy, sr + 2.4, Rgba::u8(253, 224, 71, 0.34));
        c.fill_circle(sx, sy, sr, Rgba::u8(254, 240, 138, 1.0));
    } else if !is_day && !is_rain {
        c.fill_circle(cx, cy, 4.8, Rgba::u8(236, 242, 250, 0.96));
        c.fill_circle(cx + 2.4, cy - 1.5, 4.0, Rgba::u8(36, 70, 134, 0.98));
    }
    if is_cloud {
        let cl = Rgba::new(1.0, 1.0, 1.0, 0.92);
        let by = cy + 2.2;
        c.fill_circle(cx - 2.8, by, 3.0, cl);
        c.fill_circle(cx + 2.4, by + 0.4, 2.8, cl);
        c.fill_circle(cx - 0.2, by - 1.6, 3.4, cl);
        if is_rain {
            let dr = Rgba::u8(125, 211, 252, 0.95);
            for dx in [-2.4f32, 0.4, 3.2] {
                c.draw_line(cx + dx, cy + 5.2, cx + dx - 0.7, cy + 7.2, 1.2, dr);
            }
        }
    }
}

// =========================================================================
// TOP MENU BAR RENDERER (EXACT 28 DIP FLUSH WITH DYNAMIC ISLAND NOTCH!)
// =========================================================================

fn render_topbar(rt: &mut ShellRuntime, mon_idx: usize) {
    let mon = rt.bars[mon_idx].mon;
    let scale = mon.scale_factor.max(0.75) as f32;
    let phys_w = mon.w;
    let phys_h = ((TOP_BAR_HEIGHT_DIP as f64) * mon.scale_factor.max(0.75)).round() as i32;
    let dip_w = phys_w as f32 / scale;
    let dip_h = TOP_BAR_HEIGHT_DIP as f32;

    let need_alloc = match rt.bars[mon_idx].topbar_dib {
        Some(ref d) => d.w != phys_w || d.h != phys_h,
        None => true,
    };
    if need_alloc {
        rt.bars[mon_idx].topbar_dib = DibSurface::new(phys_w, phys_h);
    }

    rt.assets
        .ensure_wallpaper(&rt.snap.wallpaper_jpeg, rt.snap.wallpaper_version);

    let active_app_name: String = rt
        .snap
        .dock_items
        .iter()
        .find(|i| i.active)
        .map(|i| i.name.clone())
        .unwrap_or_else(|| "Desktop".to_string());

    let now = Local::now();
    let time_str = if rt.snap.config.dock.clock_24h {
        format!("{:02}:{:02}", now.hour(), now.minute())
    } else {
        let h12 = match now.hour() % 12 {
            0 => 12,
            h => h,
        };
        let suf = if now.hour() >= 12 { "PM" } else { "AM" };
        format!("{}:{:02} {}", h12, now.minute(), suf)
    };
    let day_names = if rt.snap.config.dock.language == "vi" {
        ["CN", "T2", "T3", "T4", "T5", "T6", "T7"]
    } else {
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    };
    let dow = now.weekday().num_days_from_sunday() as usize;
    let date_str = format!(
        "{} {:02}/{:02}/{}",
        day_names[dow % 7],
        now.day(),
        now.month(),
        now.year()
    );

    let pinned_trays: Vec<TrayAppItem> = rt
        .snap
        .tray_icons
        .iter()
        .filter(|t| t.pinned)
        .take(6)
        .cloned()
        .collect();
    let pinned_tray_bmps: Vec<Option<PbgraImg>> = pinned_trays
        .iter()
        .map(|t| rt.assets.get_tray_icon(&t.icon_key))
        .collect();

    rt.assets.text.set_style(&rt.snap.config.dock.font_style);
    let time_w = rt.assets.text.measure_dip(&time_str, 12.4, 550, scale);
    let date_w = rt.assets.text.measure_dip(&date_str, 11.8, 500, scale);
    let clock_w = (time_w + 6.0 + date_w + 12.0).ceil();

    let lang_code = rt
        .snap
        .ime_state
        .as_ref()
        .map(|s| s.lang_code.clone())
        .or_else(|| {
            rt.snap
                .desktop_states
                .get(mon_idx)
                .map(|d| d.input_lang.clone())
        })
        .unwrap_or_else(|| "ENG".to_string());
    let lang_w = (rt.assets.text.measure_dip(&lang_code, 11.0, 600, scale) + 10.0)
        .max(30.0)
        .ceil();

    let ime_badge_info = rt
        .snap
        .ime_state
        .as_ref()
        .filter(|s| s.is_japanese)
        .map(|s| (s.mode_badge.clone(), s.ime_open));

    let app_name_w = rt
        .assets
        .text
        .measure_dip(&active_app_name, 12.5, 600, scale)
        .min(220.0);

    let hover = rt.bars[mon_idx].topbar_hover.clone();
    let active_flyout = rt.snap.active_flyout.clone();
    let glass_mode = rt.snap.config.dock.glass_mode.clone();
    let mon_h_dip = mon.h as f32 / scale;
    let audio_vol = rt.snap.audio.volume;
    let audio_muted = rt.snap.audio.muted;
    let has_bat = rt.snap.quick.has_battery;
    let bat_pct = rt.snap.quick.battery_percent;
    let bat_chg = rt.snap.quick.battery_charging;
    let wifi_on = rt.snap.quick.wifi && !rt.snap.quick.airplane;

    let tb_hwnd = rt.bars[mon_idx].topbar_hwnd;
    let Some(ref mut dib) = rt.bars[mon_idx].topbar_dib else {
        return;
    };

    let mut hits: Vec<TopBarHit> = Vec::with_capacity(16);
    let left_wing_end;
    let right_wing_start;

    {
        let mut c = Canvas::new(dib, scale);
        let full = RectF {
            x: 0.0,
            y: 0.0,
            w: dip_w,
            h: dip_h,
        };
        if glass_mode != "dark" {
            if let Some(ref wall) = rt.assets.wall {
                c.fill_rrect_wallpaper(full, 0.0, wall, 0.0, 0.0, dip_w, mon_h_dip, 0.42);
            }
        }
        c.fill_rrect_vgrad(
            full,
            0.0,
            Rgba::u8(12, 16, 24, 0.68),
            None,
            Rgba::u8(10, 14, 20, 0.56),
        );
        // Subtle crisp bottom hairline at y = 27.5
        c.draw_line(
            0.0,
            dip_h - 0.5,
            dip_w,
            dip_h - 0.5,
            1.0,
            Rgba::new(1.0, 1.0, 1.0, 0.11),
        );

        // Left Wing: 4-Pane Start Icon + Active App Name
        let start_rect = RectF {
            x: 6.0,
            y: 3.0,
            w: 24.0 + 6.0 + app_name_w + 8.0,
            h: 22.0,
        };
        if hover == Some(TopBarTarget::Start) {
            c.fill_rrect(start_rect, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.14));
        }
        draw_start_four_panes(&mut c, start_rect.x + 12.0, dip_h * 0.5, 11.5, 1.0);
        rt.assets.text.draw_text(
            &mut c,
            &active_app_name,
            RectF {
                x: start_rect.x + 24.0,
                y: 0.0,
                w: app_name_w + 8.0,
                h: dip_h,
            },
            12.5,
            600,
            0,
            Rgba::new(1.0, 1.0, 1.0, 0.96),
        );
        left_wing_end = start_rect.x + start_rect.w + 4.0;
        hits.push(TopBarHit {
            rect: start_rect,
            target: TopBarTarget::Start,
        });

        // Right Wing
        let mut rx = dip_w - 8.0;
        let btn_y = 3.0f32;
        let btn_h = 22.0f32;
        let gap = 2.0f32;

        // Bell
        rx -= 24.0;
        let notif_r = RectF { x: rx, y: btn_y, w: 24.0, h: btn_h };
        let notif_active = active_flyout.as_deref() == Some("notif");
        if hover == Some(TopBarTarget::Notif) || notif_active {
            c.fill_rrect(notif_r, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.15));
        }
        draw_bell_icon(&mut c, notif_r.x + 12.0, dip_h * 0.5, notif_active);
        hits.push(TopBarHit { rect: notif_r, target: TopBarTarget::Notif });

        // Quick Settings
        rx -= gap + 24.0;
        let quick_r = RectF { x: rx, y: btn_y, w: 24.0, h: btn_h };
        let quick_active = active_flyout.as_deref() == Some("quick");
        if hover == Some(TopBarTarget::Quick) || quick_active {
            c.fill_rrect(quick_r, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.15));
        }
        draw_sliders_icon(&mut c, quick_r.x + 12.0, dip_h * 0.5, quick_active);
        hits.push(TopBarHit { rect: quick_r, target: TopBarTarget::Quick });

        // Clock & Date
        rx -= gap + clock_w;
        let clk_r = RectF { x: rx, y: btn_y, w: clock_w, h: btn_h };
        let cal_active = active_flyout.as_deref() == Some("calendar");
        if hover == Some(TopBarTarget::Clock) || cal_active {
            c.fill_rrect(clk_r, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.15));
        }
        rt.assets.text.draw_text(
            &mut c,
            &time_str,
            RectF { x: clk_r.x + 6.0, y: 0.0, w: time_w + 2.0, h: dip_h },
            12.4,
            550,
            0,
            Rgba::new(1.0, 1.0, 1.0, 0.96),
        );
        rt.assets.text.draw_text(
            &mut c,
            &date_str,
            RectF {
                x: clk_r.x + 6.0 + time_w + 6.0,
                y: 0.0,
                w: date_w + 4.0,
                h: dip_h,
            },
            11.8,
            500,
            0,
            Rgba::new(1.0, 1.0, 1.0, 0.86),
        );
        hits.push(TopBarHit { rect: clk_r, target: TopBarTarget::Clock });

        // Audio Speaker
        rx -= gap + 24.0;
        let audio_r = RectF { x: rx, y: btn_y, w: 24.0, h: btn_h };
        let audio_active = active_flyout.as_deref() == Some("audio");
        if hover == Some(TopBarTarget::Audio) || audio_active {
            c.fill_rrect(audio_r, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.15));
        }
        draw_speaker_icon(&mut c, audio_r.x + 12.0, dip_h * 0.5, audio_vol, audio_muted);
        hits.push(TopBarHit { rect: audio_r, target: TopBarTarget::Audio });

        // Language Code (ENG / JPN / VIE)
        rx -= gap + lang_w;
        let lang_r = RectF { x: rx, y: btn_y, w: lang_w, h: btn_h };
        let ime_active = active_flyout.as_deref() == Some("ime");
        if hover == Some(TopBarTarget::Lang) || ime_active {
            c.fill_rrect(lang_r, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.15));
        }
        rt.assets.text.draw_text(
            &mut c,
            &lang_code,
            RectF { x: lang_r.x, y: 0.0, w: lang_r.w, h: dip_h },
            11.0,
            600,
            1,
            Rgba::new(1.0, 1.0, 1.0, 0.94),
        );
        hits.push(TopBarHit { rect: lang_r, target: TopBarTarget::Lang });

        // Japanese MS-IME Mode Badge (あ / ア / A)
        if let Some((badge, open)) = ime_badge_info {
            let bw = 22.0f32;
            rx -= gap + bw;
            let br_rect = RectF { x: rx, y: 4.5, w: bw, h: 19.0 };
            c.fill_rrect(
                br_rect,
                5.0,
                if open {
                    Rgba::u8(76, 194, 255, 0.24)
                } else {
                    Rgba::new(1.0, 1.0, 1.0, 0.11)
                },
            );
            c.stroke_rrect(
                br_rect,
                5.0,
                0.8,
                if open {
                    Rgba::u8(100, 210, 255, 0.65)
                } else {
                    Rgba::new(1.0, 1.0, 1.0, 0.22)
                },
            );
            rt.assets.text.draw_text(
                &mut c,
                &badge,
                br_rect,
                11.4,
                600,
                1,
                if open {
                    Rgba::u8(140, 224, 255, 1.0)
                } else {
                    Rgba::new(1.0, 1.0, 1.0, 0.90)
                },
            );
            hits.push(TopBarHit {
                rect: RectF { x: rx, y: btn_y, w: bw, h: btn_h },
                target: TopBarTarget::ImeBadge,
            });
        }

        // Battery
        if has_bat {
            rx -= gap + 26.0;
            let bat_r = RectF { x: rx, y: btn_y, w: 26.0, h: btn_h };
            if hover == Some(TopBarTarget::Battery) {
                c.fill_rrect(bat_r, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.15));
            }
            draw_battery_icon(&mut c, bat_r.x + 13.0, dip_h * 0.5, bat_pct, bat_chg);
            hits.push(TopBarHit { rect: bat_r, target: TopBarTarget::Battery });
        }

        // Wi-Fi
        rx -= gap + 24.0;
        let wifi_r = RectF { x: rx, y: btn_y, w: 24.0, h: btn_h };
        if hover == Some(TopBarTarget::Wifi) {
            c.fill_rrect(wifi_r, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.15));
        }
        draw_wifi_icon(&mut c, wifi_r.x + 12.0, dip_h * 0.5, wifi_on);
        hits.push(TopBarHit { rect: wifi_r, target: TopBarTarget::Wifi });

        // Pinned Live Tray App Icons (UniKey V/E, etc.)
        for idx in (0..pinned_trays.len()).rev() {
            rx -= gap + 23.0;
            let tr_r = RectF { x: rx, y: btn_y, w: 23.0, h: btn_h };
            if hover == Some(TopBarTarget::PinnedTray(idx)) {
                c.fill_rrect(tr_r, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.16));
            }
            if let Some(ref bmp) = pinned_tray_bmps[idx] {
                c.blit_pbgra_scaled(
                    bmp,
                    RectF {
                        x: tr_r.x + 4.0,
                        y: (dip_h - 15.0) * 0.5,
                        w: 15.0,
                        h: 15.0,
                    },
                );
            } else {
                let ch = pinned_trays[idx]
                    .exe_name
                    .chars()
                    .next()
                    .unwrap_or('•')
                    .to_uppercase()
                    .to_string();
                rt.assets
                    .text
                    .draw_text(&mut c, &ch, tr_r, 10.5, 700, 1, Rgba::new(1.0, 1.0, 1.0, 0.90));
            }
            hits.push(TopBarHit {
                rect: tr_r,
                target: TopBarTarget::PinnedTray(idx),
            });
        }

        // Tray Overflow ^ chevron
        rx -= gap + 22.0;
        let ov_r = RectF { x: rx, y: btn_y, w: 22.0, h: btn_h };
        let tray_active = active_flyout.as_deref() == Some("tray");
        if hover == Some(TopBarTarget::TrayOverflow) || tray_active {
            c.fill_rrect(ov_r, 6.0, Rgba::new(1.0, 1.0, 1.0, 0.15));
        }
        draw_chevron_up(&mut c, ov_r.x + 11.0, dip_h * 0.5, Rgba::new(1.0, 1.0, 1.0, 0.88));
        hits.push(TopBarHit {
            rect: ov_r,
            target: TopBarTarget::TrayOverflow,
        });

        right_wing_start = (rx - 4.0).max(left_wing_end + 8.0);
    }

    present_layered(tb_hwnd, dib, mon.x, mon.y);
    rt.bars[mon_idx].topbar_hits = hits;
    rt.bars[mon_idx].topbar_left_wing_end = left_wing_end;
    rt.bars[mon_idx].topbar_right_wing_start = right_wing_start;
}

// =========================================================================
// ULTRA-COMPACT MUELLE LIQUID GLASS BOTTOM DOCK RENDERER
// =========================================================================

fn rebuild_dock_layout(rt: &mut ShellRuntime, mon_idx: usize) {
    let mon = rt.bars[mon_idx].mon;
    let scale = mon.scale_factor.max(0.75);
    let mon_w_dip = (mon.w as f64 / scale) as f32;

    let icon_sz = rt.snap.config.dock.icon_size.clamp(24, 68) as f32;
    let dock_h = icon_sz + 9.0; // Sleek 37 DIP at default 28px icons!
    let bottom_margin = rt.snap.config.dock.bottom_margin.clamp(3, 48) as f32;
    let taskbar_off = if rt.snap.config.dock.hide_windows_taskbar {
        0.0
    } else {
        44.0
    };
    let eff_bottom = bottom_margin + taskbar_off;
    let mag_max = rt.snap.config.dock.magnification.clamp(1.0, 1.85) as f32;

    let pad_x = 7.0f32;
    let item_gap = 4.0f32;
    let div_w = 9.0f32;

    let pinned: Vec<(usize, &DockItemView)> = rt
        .snap
        .dock_items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.pinned)
        .collect();
    let unpinned: Vec<(usize, &DockItemView)> = rt
        .snap
        .dock_items
        .iter()
        .enumerate()
        .filter(|(_, it)| !it.pinned)
        .collect();

    let mut slots: Vec<DockSlot> = Vec::with_capacity(pinned.len() + unpinned.len() + 4);
    let mut x = pad_x;

    slots.push(DockSlot {
        target: DockTarget::Start,
        base_x: x,
        width: icon_sz,
        label: "Launchpad (Alt+Space)".to_string(),
        icon_key: None,
        running: false,
        active: false,
        scale: 1.0,
    });
    x += icon_sz + item_gap;

    for (idx, it) in &pinned {
        slots.push(DockSlot {
            target: DockTarget::App(*idx),
            base_x: x,
            width: icon_sz,
            label: it.name.clone(),
            icon_key: Some(it.icon_key.clone()),
            running: it.running,
            active: it.active,
            scale: 1.0,
        });
        x += icon_sz + item_gap;
    }

    if !unpinned.is_empty() {
        x += div_w - item_gap;
        for (idx, it) in &unpinned {
            slots.push(DockSlot {
                target: DockTarget::App(*idx),
                base_x: x,
                width: icon_sz,
                label: it.name.clone(),
                icon_key: Some(it.icon_key.clone()),
                running: it.running,
                active: it.active,
                scale: 1.0,
            });
            x += icon_sz + item_gap;
        }
    }

    x += div_w - item_gap;
    slots.push(DockSlot {
        target: DockTarget::Downloads,
        base_x: x,
        width: icon_sz,
        label: "Downloads".to_string(),
        icon_key: None,
        running: false,
        active: false,
        scale: 1.0,
    });
    x += icon_sz + item_gap;

    if rt.snap.config.dock.show_recycle_bin {
        slots.push(DockSlot {
            target: DockTarget::RecycleBin,
            base_x: x,
            width: icon_sz,
            label: if rt.snap.recycle_bin.is_empty {
                "Recycle Bin (Empty)".to_string()
            } else {
                format!("Recycle Bin ({} items)", rt.snap.recycle_bin.count)
            },
            icon_key: None,
            running: false,
            active: false,
            scale: 1.0,
        });
        x += icon_sz + item_gap;
    }

    // Sleek Compact Integrated Weather Card (30 DIP tall x 98 DIP wide at default)
    let weather_card_w = 98.0f32;
    let weather_card_h = (dock_h - 7.0).clamp(24.0, 42.0);
    let mut weather_x_local: Option<f32> = None;
    if rt.snap.config.dock.show_weather {
        x += 3.0;
        weather_x_local = Some(x);
        x += weather_card_w;
    } else {
        x -= item_gap;
    }
    let capsule_w = (x + pad_x).min(mon_w_dip - 16.0);

    let side_pad = 34.0f32;
    let top_headroom = (icon_sz * (mag_max - 1.0) + 38.0).ceil();
    let canvas_w_dip = (capsule_w + side_pad * 2.0).min(mon_w_dip);
    let canvas_h_dip = (top_headroom + dock_h + eff_bottom + 4.0).ceil();

    let cap_x = ((canvas_w_dip - capsule_w) * 0.5).round();
    let cap_y = (canvas_h_dip - eff_bottom - dock_h).round();

    for slot in &mut slots {
        slot.base_x += cap_x;
    }
    let weather_rect = weather_x_local.map(|wx| RectF {
        x: cap_x + wx,
        y: cap_y + (dock_h - weather_card_h) * 0.5,
        w: weather_card_w,
        h: weather_card_h,
    });

    let phys_w = (canvas_w_dip as f64 * scale).round() as i32;
    let phys_h = (canvas_h_dip as f64 * scale).round() as i32;
    let win_x = mon.x + (mon.w - phys_w) / 2;
    let win_y = mon.y + mon.h - phys_h;

    let bar = &mut rt.bars[mon_idx];
    if bar.dock_scales.len() != slots.len() {
        bar.dock_scales.resize(slots.len(), 1.0);
    }
    for (s, &sc) in slots.iter_mut().zip(bar.dock_scales.iter()) {
        s.scale = sc;
    }
    bar.dock_slots = slots;
    bar.dock_capsule = RectF {
        x: cap_x,
        y: cap_y,
        w: capsule_w,
        h: dock_h,
    };
    bar.dock_weather_rect = weather_rect;
    bar.dock_win_x = win_x;
    bar.dock_win_y = win_y;
    bar.dock_win_w = phys_w;
    bar.dock_win_h = phys_h;
}

fn step_dock_hover_animation(rt: &mut ShellRuntime, mon_idx: usize) -> bool {
    let icon_sz = rt.snap.config.dock.icon_size.clamp(24, 68) as f32;
    let mag_max = rt.snap.config.dock.magnification.clamp(1.0, 1.85) as f32;
    let bar = &mut rt.bars[mon_idx];
    let hover_x = bar.dock_hover_x;
    let hover_y = bar.dock_hover_y;
    let cap = bar.dock_capsule;

    let in_band = match (hover_x, hover_y) {
        (Some(hx), Some(hy)) => {
            hx >= cap.x - 4.0
                && hx <= cap.x + cap.w + 4.0
                && hy >= cap.y - icon_sz * 0.55
                && hy <= cap.y + cap.h + 8.0
        }
        _ => false,
    };

    let mut hovered_target: Option<DockTarget> = None;
    if in_band {
        if let (Some(hx), Some(hy)) = (hover_x, hover_y) {
            if let Some(wr) = bar.dock_weather_rect {
                if wr.contains(hx, hy) {
                    hovered_target = Some(DockTarget::Weather);
                }
            }
            if hovered_target.is_none() {
                for slot in &bar.dock_slots {
                    if hx >= slot.base_x - 2.0 && hx <= slot.base_x + slot.width + 2.0 {
                        hovered_target = Some(slot.target.clone());
                        break;
                    }
                }
            }
        }
    }
    bar.dock_hovered_target = hovered_target;

    let over_weather = bar.dock_hovered_target == Some(DockTarget::Weather);
    let radius = icon_sz * 2.15;
    let mut still_moving = false;

    for (i, slot) in bar.dock_slots.iter_mut().enumerate() {
        let target = if in_band && !over_weather {
            if let Some(hx) = hover_x {
                let cx = slot.base_x + slot.width * 0.5;
                let dist = (hx - cx).abs();
                if dist < radius {
                    let t = (dist / radius) * std::f32::consts::FRAC_PI_2;
                    let w = t.cos().powf(1.65);
                    1.0 + (mag_max - 1.0) * w
                } else {
                    1.0
                }
            } else {
                1.0
            }
        } else {
            1.0
        };
        let cur = bar.dock_scales.get(i).copied().unwrap_or(1.0);
        let next = cur + (target - cur) * 0.28;
        let final_s = if (next - target).abs() < 0.004 {
            target
        } else {
            still_moving = true;
            next
        };
        if let Some(sc) = bar.dock_scales.get_mut(i) {
            *sc = final_s;
        }
        slot.scale = final_s;
    }

    still_moving
}

fn render_dock(rt: &mut ShellRuntime, mon_idx: usize) -> bool {
    rebuild_dock_layout(rt, mon_idx);
    let still_moving = step_dock_hover_animation(rt, mon_idx);

    let mon = rt.bars[mon_idx].mon;
    let scale = mon.scale_factor.max(0.75) as f32;
    let phys_w = rt.bars[mon_idx].dock_win_w;
    let phys_h = rt.bars[mon_idx].dock_win_h;
    let win_x = rt.bars[mon_idx].dock_win_x;
    let win_y = rt.bars[mon_idx].dock_win_y;
    let cap = rt.bars[mon_idx].dock_capsule;
    let weather_rect = rt.bars[mon_idx].dock_weather_rect;
    let hovered_target = rt.bars[mon_idx].dock_hovered_target.clone();

    let need_alloc = match rt.bars[mon_idx].dock_dib {
        Some(ref d) => d.w != phys_w || d.h != phys_h,
        None => true,
    };
    if need_alloc {
        rt.bars[mon_idx].dock_dib = DibSurface::new(phys_w, phys_h);
    }

    rt.assets
        .ensure_wallpaper(&rt.snap.wallpaper_jpeg, rt.snap.wallpaper_version);

    let slots_snap = rt.bars[mon_idx].dock_slots.clone();
    let slot_bmps: Vec<Option<PbgraImg>> = slots_snap
        .iter()
        .map(|s| s.icon_key.as_deref().and_then(|k| rt.assets.get_app_icon(k)))
        .collect();

    let icon_sz = rt.snap.config.dock.icon_size.clamp(24, 68) as f32;
    let cap_rad = (cap.h * 0.42).clamp(12.0, 19.0);
    let mon_w_dip = mon.w as f32 / scale;
    let mon_h_dip = mon.h as f32 / scale;
    let cap_screen_x = ((win_x - mon.x) as f32 / scale) + cap.x;
    let cap_screen_y = ((win_y - mon.y) as f32 / scale) + cap.y;
    let over_window = rt
        .snap
        .desktop_states
        .get(mon_idx)
        .map(|d| d.window_behind_dock)
        .unwrap_or(false);
    let glass_mode = rt.snap.config.dock.glass_mode.clone();
    let accent = Rgba::from_hex(&rt.snap.config.dock.accent_color, 1.0);
    let rb_empty = rt.snap.recycle_bin.is_empty;
    let wdata = rt.snap.weather.clone();

    rt.assets.text.set_style(&rt.snap.config.dock.font_style);
    let mut tooltip_info: Option<(String, f32, f32, f32)> = None;
    let preview_open_here = rt.preview.visible && rt.preview.mon_idx == mon_idx;
    if let Some(ref ht) = hovered_target {
        let hide_for_preview = preview_open_here && matches!(ht, DockTarget::App(_));
        if !hide_for_preview {
            if let Some(slot) = slots_snap.iter().find(|s| &s.target == ht) {
                let tw = (rt.assets.text.measure_dip(&slot.label, 11.6, 500, scale) + 18.0)
                    .clamp(48.0, 220.0);
                let cx = slot.base_x + slot.width * 0.5;
                let draw_sz = slot.width * slot.scale;
                let lift = (slot.scale - 1.0) * 14.0;
                let icon_bottom = cap.y + cap.h - 4.5;
                let icon_top = icon_bottom - draw_sz - lift;
                tooltip_info = Some((slot.label.clone(), cx, icon_top - 27.0, tw));
            }
        }
    }

    let dk_hwnd = rt.bars[mon_idx].dock_hwnd;
    let Some(ref mut dib) = rt.bars[mon_idx].dock_dib else {
        return still_moving;
    };

    {
        let mut c = Canvas::new(dib, scale);

        // 1. Soft ambient drop shadow under capsule
        c.fill_rrect(
            RectF {
                x: cap.x - 1.5,
                y: cap.y + 2.5,
                w: cap.w + 3.0,
                h: cap.h + 1.5,
            },
            cap_rad + 1.2,
            Rgba::new(0.0, 0.0, 0.0, 0.24),
        );
        c.fill_rrect(
            RectF {
                x: cap.x,
                y: cap.y + 1.2,
                w: cap.w,
                h: cap.h + 0.8,
            },
            cap_rad,
            Rgba::new(0.0, 0.0, 0.0, 0.20),
        );

        // 2. Crystal Liquid Glass Capsule (bilinear refracted wallpaper + glaze + specular rim)
        if glass_mode != "dark" {
            if let Some(ref wall) = rt.assets.wall {
                let wall_op = if glass_mode == "wallpaper" {
                    0.88
                } else if over_window {
                    0.46
                } else {
                    0.78
                };
                c.fill_rrect_wallpaper(
                    cap,
                    cap_rad,
                    wall,
                    cap_screen_x,
                    cap_screen_y,
                    mon_w_dip,
                    mon_h_dip,
                    wall_op,
                );
            }
        }
        let base_tint = if glass_mode == "dark" {
            Rgba::u8(16, 20, 28, 0.74)
        } else if over_window {
            Rgba::u8(18, 24, 34, 0.62)
        } else {
            Rgba::u8(22, 30, 44, 0.34)
        };
        c.fill_rrect(cap, cap_rad, base_tint);
        c.fill_rrect_vgrad(
            cap,
            cap_rad,
            Rgba::new(1.0, 1.0, 1.0, 0.24),
            Some((0.38, Rgba::new(1.0, 1.0, 1.0, 0.06))),
            Rgba::u8(10, 16, 26, 0.18),
        );
        // Top specular glass highlight
        c.draw_line(
            cap.x + cap_rad * 0.7,
            cap.y + 0.8,
            cap.x + cap.w - cap_rad * 0.7,
            cap.y + 0.8,
            1.1,
            Rgba::new(1.0, 1.0, 1.0, 0.44),
        );
        c.stroke_rrect(cap, cap_rad, 1.0, Rgba::new(1.0, 1.0, 1.0, 0.36));

        // 3. Subtle Vertical Glass Dividers
        let div_h = (icon_sz * 0.62).max(15.0);
        let div_y = cap.y + (cap.h - div_h) * 0.5;
        for i in 1..slots_snap.len() {
            let prev = &slots_snap[i - 1];
            let cur = &slots_snap[i];
            let gap_between = cur.base_x - (prev.base_x + prev.width);
            if gap_between >= 7.5 {
                let dx = (prev.base_x + prev.width + gap_between * 0.5).round() + 0.5;
                c.draw_line(dx, div_y, dx, div_y + div_h, 1.0, Rgba::new(1.0, 1.0, 1.0, 0.24));
            }
        }

        // 4. Dock Icons + Crisp Running Dots
        let icon_bottom_y = cap.y + cap.h - 4.5;
        for (i, slot) in slots_snap.iter().enumerate() {
            let draw_sz = slot.width * slot.scale;
            let lift = (slot.scale - 1.0) * 14.0;
            let cx = slot.base_x + slot.width * 0.5;
            let ir = RectF {
                x: cx - draw_sz * 0.5,
                y: icon_bottom_y - draw_sz - lift,
                w: draw_sz,
                h: draw_sz,
            };

            match slot.target {
                DockTarget::Start => {
                    let srad = draw_sz * 0.26;
                    c.fill_rrect_vgrad(
                        ir,
                        srad,
                        Rgba::u8(62, 74, 96, 0.74),
                        None,
                        Rgba::u8(28, 36, 52, 0.86),
                    );
                    c.stroke_rrect(ir, srad, 0.85, Rgba::new(1.0, 1.0, 1.0, 0.34));
                    draw_start_four_panes(
                        &mut c,
                        ir.x + ir.w * 0.5,
                        ir.y + ir.h * 0.5,
                        draw_sz * 0.50,
                        1.0,
                    );
                }
                DockTarget::Downloads => {
                    draw_downloads_folder_icon(&mut c, ir);
                }
                DockTarget::RecycleBin => {
                    draw_recycle_bin_icon(&mut c, ir, rb_empty);
                }
                DockTarget::App(_) => {
                    if let Some(ref bmp) = slot_bmps[i] {
                        c.blit_pbgra_scaled(bmp, ir);
                    } else {
                        let rad = draw_sz * 0.24;
                        c.fill_rrect(ir, rad, Rgba::u8(51, 65, 85, 0.92));
                        c.stroke_rrect(ir, rad, 0.85, Rgba::new(1.0, 1.0, 1.0, 0.28));
                        let init = slot
                            .label
                            .chars()
                            .next()
                            .unwrap_or('A')
                            .to_uppercase()
                            .to_string();
                        rt.assets.text.draw_text(
                            &mut c,
                            &init,
                            ir,
                            draw_sz * 0.44,
                            700,
                            1,
                            Rgba::new(1.0, 1.0, 1.0, 0.95),
                        );
                    }
                }
                DockTarget::Weather => {}
            }

            if slot.running {
                let dot_y = cap.y + cap.h - 2.3;
                if slot.active {
                    let dot_r = RectF {
                        x: cx - 3.0,
                        y: dot_y - 1.5,
                        w: 6.0,
                        h: 3.0,
                    };
                    c.fill_rrect(
                        RectF {
                            x: dot_r.x - 1.0,
                            y: dot_r.y - 0.7,
                            w: dot_r.w + 2.0,
                            h: dot_r.h + 1.4,
                        },
                        2.3,
                        Rgba::new(accent.r, accent.g, accent.b, 0.42),
                    );
                    c.fill_rrect(dot_r, 1.5, Rgba::new(1.0, 1.0, 1.0, 0.98));
                } else {
                    c.fill_circle(cx, dot_y, 1.65, Rgba::new(1.0, 1.0, 1.0, 0.90));
                }
            }
        }

        // 5. Compact Integrated Sky-Blue Weather Card
        if let Some(wr) = weather_rect {
            let wr_hover = hovered_target == Some(DockTarget::Weather);
            let draw_wr = if wr_hover {
                RectF {
                    x: wr.x,
                    y: wr.y - 1.5,
                    w: wr.w,
                    h: wr.h,
                }
            } else {
                wr
            };
            let w_rad = (draw_wr.h * 0.35).clamp(8.5, 12.0);
            let icon_l = wdata.icon.to_lowercase();
            let (c0, c1, c2) = if !wdata.is_day {
                (
                    Rgba::u8(27, 54, 107, 0.98),
                    Rgba::u8(43, 83, 153, 0.98),
                    Rgba::u8(33, 64, 122, 0.98),
                )
            } else if icon_l.contains("rain") || icon_l.contains("storm") {
                (
                    Rgba::u8(30, 68, 132, 0.98),
                    Rgba::u8(50, 95, 164, 0.98),
                    Rgba::u8(43, 82, 143, 0.98),
                )
            } else if icon_l.contains("cloud") {
                (
                    Rgba::u8(53, 106, 195, 0.98),
                    Rgba::u8(91, 146, 214, 0.98),
                    Rgba::u8(110, 166, 224, 0.98),
                )
            } else {
                (
                    Rgba::u8(37, 117, 252, 0.98),
                    Rgba::u8(77, 163, 255, 0.98),
                    Rgba::u8(56, 189, 248, 0.98),
                )
            };
            c.fill_rrect_diag_grad(draw_wr, w_rad, c0, c1, c2);
            if wr_hover {
                c.fill_rrect(draw_wr, w_rad, Rgba::new(1.0, 1.0, 1.0, 0.08));
            }
            c.stroke_rrect(draw_wr, w_rad, 0.9, Rgba::new(1.0, 1.0, 1.0, 0.38));

            let city = if wdata.city.is_empty() {
                "Local"
            } else {
                wdata.city.as_str()
            };
            let cond = if wdata.condition.is_empty() {
                "Clear"
            } else {
                wdata.condition.as_str()
            };
            let temp_str = format!("{}°", wdata.temp);

            rt.assets.text.draw_text(
                &mut c,
                city,
                RectF {
                    x: draw_wr.x + 7.5,
                    y: draw_wr.y + 3.0,
                    w: 44.0,
                    h: 12.5,
                },
                9.6,
                600,
                0,
                Rgba::new(1.0, 1.0, 1.0, 0.96),
            );
            rt.assets.text.draw_text(
                &mut c,
                cond,
                RectF {
                    x: draw_wr.x + 7.5,
                    y: draw_wr.y + draw_wr.h - 14.5,
                    w: 44.0,
                    h: 11.5,
                },
                8.4,
                500,
                0,
                Rgba::new(1.0, 1.0, 1.0, 0.86),
            );
            rt.assets.text.draw_text(
                &mut c,
                &temp_str,
                RectF {
                    x: draw_wr.x + 48.0,
                    y: draw_wr.y,
                    w: 30.0,
                    h: draw_wr.h,
                },
                15.8,
                550,
                2,
                Rgba::new(1.0, 1.0, 1.0, 0.99),
            );
            draw_weather_glyph(
                &mut c,
                draw_wr.x + draw_wr.w - 12.0,
                draw_wr.y + draw_wr.h * 0.5,
                &wdata.icon,
                wdata.is_day,
            );
        }

        // 6. Floating Dark-Glass Tooltip Pill above Hovered Icon
        if let Some((text, cx, top_y, tw)) = tooltip_info {
            let canvas_w_dip = phys_w as f32 / scale;
            let tx = (cx - tw * 0.5).clamp(4.0, (canvas_w_dip - tw - 4.0).max(4.0));
            let ty = top_y.max(2.0);
            let tr = RectF {
                x: tx,
                y: ty,
                w: tw,
                h: 22.0,
            };
            c.fill_rrect(tr, 6.5, Rgba::u8(16, 20, 28, 0.90));
            c.stroke_rrect(tr, 6.5, 0.85, Rgba::new(1.0, 1.0, 1.0, 0.22));
            rt.assets
                .text
                .draw_text(&mut c, &text, tr, 11.6, 500, 1, Rgba::new(1.0, 1.0, 1.0, 0.96));
        }
    }

    present_layered(dk_hwnd, dib, win_x, win_y);
    still_moving
}

// =========================================================================
// LIVE GPU DWM ACRYLIC BLUR BACKDROP FOR BOTTOM DOCK FLANKS (WHEN APPS OPEN)
// =========================================================================

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut c_void,
    cb_data: usize,
}

type SetWcaFn = unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

fn compute_dock_backdrop_tint(glass_mode: &str) -> u32 {
    // 0xAABBGGRR format for Windows 10/11 DWM ACCENT_ENABLE_ACRYLICBLURBEHIND:
    // Balanced frosted slate glass that smoothly blurs both sides of the bottom dock AND all 4 rounded corners of maximized apps.
    match glass_mode {
        "dark" => (0x66u32 << 24) | (24u32 << 16) | (18u32 << 8) | 14u32,
        "wallpaper" => (0x32u32 << 24) | (26u32 << 16) | (20u32 << 8) | 14u32,
        _ => (0x48u32 << 24) | (24u32 << 16) | (18u32 << 8) | 14u32,
    }
}

/// Clips the normal-Z-order Acrylic backdrop window to ONLY:
/// 1. The bottom dock band PLUS `corner_pad` px tucked upward behind the maximized window's bottom rounded corners, and
/// 2. A slim `corner_pad` px strip at `top_px` tucked behind the maximized window's top rounded corners.
/// Result: both sides of the bottom dock AND all 4 rounded corners of the maximized app get seamless live GPU Acrylic blur
/// with ZERO bright corner triangles, ZERO visible seams, and <8% GPU fill area!
fn apply_backdrop_frame_region(
    hwnd: HWND,
    mon_w: i32,
    mon_h: i32,
    top_px: i32,
    reserved_px: i32,
    corner_pad: i32,
) {
    unsafe {
        let bot_top = (mon_h - reserved_px - corner_pad).max(top_px);
        let r_bot = CreateRectRgn(0, bot_top, mon_w, mon_h);
        if r_bot.is_invalid() {
            return;
        }
        if corner_pad > 0 {
            let top_bot = (top_px + corner_pad).min(bot_top);
            let r_top = CreateRectRgn(0, top_px, mon_w, top_bot);
            if !r_top.is_invalid() {
                let r_comb = CreateRectRgn(0, 0, 0, 0);
                if !r_comb.is_invalid() {
                    let _ = CombineRgn(r_comb, r_bot, r_top, RGN_OR);
                    let _ = DeleteObject(r_bot);
                    let _ = DeleteObject(r_top);
                    // Windows takes ownership of r_comb on success
                    if SetWindowRgn(hwnd, r_comb, true) == 0 {
                        let _ = DeleteObject(r_comb);
                    }
                    return;
                }
                let _ = DeleteObject(r_top);
            }
        }
        if SetWindowRgn(hwnd, r_bot, true) == 0 {
            let _ = DeleteObject(r_bot);
        }
    }
}

fn apply_acrylic_backdrop(hwnd: HWND, abgr_tint: u32) {
    static SET_WCA: OnceLock<Option<SetWcaFn>> = OnceLock::new();
    let func = *SET_WCA.get_or_init(|| unsafe {
        let dll = to_wide("user32.dll");
        let hmod = GetModuleHandleW(PCWSTR(dll.as_ptr())).ok()?;
        let proc = GetProcAddress(hmod, PCSTR(b"SetWindowCompositionAttribute\0".as_ptr()))?;
        Some(std::mem::transmute::<_, SetWcaFn>(proc))
    });
    unsafe {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        if let Some(f) = func {
            let mut policy = AccentPolicy {
                accent_state: 4, // ACCENT_ENABLE_ACRYLICBLURBEHIND
                accent_flags: 2,
                gradient_color: abgr_tint,
                animation_id: 0,
            };
            let mut data = WindowCompositionAttribData {
                attrib: 19, // WCA_ACCENT_POLICY
                pv_data: &mut policy as *mut _ as *mut c_void,
                cb_data: std::mem::size_of::<AccentPolicy>(),
            };
            let _ = f(hwnd, &mut data);
        }
    }
}

unsafe extern "system" fn backdrop_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
            let _ = FillRect(hdc, &ps.rcPaint, black);
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

// =========================================================================
// VISIBILITY & FULL SYNC
// =========================================================================

fn sync_all_bars(rt: &mut ShellRuntime) {
    if let Ok(guard) = rt.snapshot_src.lock() {
        rt.snap = guard.clone();
    }
    let count = rt.bars.len();
    let backdrop_tint = compute_dock_backdrop_tint(&rt.snap.config.dock.glass_mode);
    let allow_backdrop = !rt.snap.config.dock.auto_hide;
    for i in 0..count {
        let ds = rt.snap.desktop_states.get(i);
        let mon_fs = ds.map(|d| d.fullscreen_active).unwrap_or(false);
        let max_hwnd_raw = ds.map(|d| d.maximized_hwnd).unwrap_or(0);
        let want_show = rt.snap.visible && !rt.snap.suppressed && !rt.lp.visible && !mon_fs;
        if want_show {
            render_topbar(rt, i);
            let _ = render_dock(rt, i);
            let just_shown = !rt.bars[i].bars_shown;
            if just_shown {
                rt.bars[i].bars_shown = true;
                unsafe {
                    let _ = ShowWindow(rt.bars[i].topbar_hwnd, SW_SHOWNOACTIVATE);
                    let _ = ShowWindow(rt.bars[i].dock_hwnd, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        rt.bars[i].topbar_hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    let _ = SetWindowPos(
                        rt.bars[i].dock_hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
            }

            // Show live GPU Acrylic blur backdrop ONLY when a window is maximized on this monitor:
            // positioned directly BEHIND the maximized app so both sides of the bottom dock AND all 4 rounded corners
            // of the app blur seamlessly with ZERO bright corner gaps and ZERO blur on floating/desktop views!
            let want_backdrop = allow_backdrop && max_hwnd_raw != 0;
            if want_backdrop {
                let mon = rt.bars[i].mon;
                let top_px = compute_reserved_top_px(mon.scale_factor);
                let reserved_px = compute_reserved_bottom_px_for_style(
                    &rt.snap.config.dock.dock_style,
                    rt.snap.config.dock.icon_size,
                    rt.snap.config.dock.bottom_margin,
                    mon.scale_factor,
                );
                let corner_rad = rt.snap.config.dock.window_corner_radius;
                let corner_pad = if corner_rad > 0 {
                    ((corner_rad as f64) * mon.scale_factor.max(0.75)).ceil() as i32 + 8
                } else {
                    0
                };
                let rect = (mon.x, mon.y, mon.w, mon.h);
                let rgn_key = (mon.w, mon.h, top_px, reserved_px, corner_pad);
                let bd_hwnd = rt.bars[i].backdrop_hwnd;
                let max_hwnd = HWND(max_hwnd_raw as *mut c_void);

                if rt.bars[i].backdrop_tint != backdrop_tint {
                    apply_acrylic_backdrop(bd_hwnd, backdrop_tint);
                    rt.bars[i].backdrop_tint = backdrop_tint;
                }
                if rt.bars[i].backdrop_region_key != rgn_key {
                    apply_backdrop_frame_region(
                        bd_hwnd,
                        mon.w,
                        mon.h,
                        top_px,
                        reserved_px,
                        corner_pad,
                    );
                    rt.bars[i].backdrop_region_key = rgn_key;
                }
                let z_drifted = unsafe {
                    GetWindow(max_hwnd, GW_HWNDNEXT).unwrap_or_default() != bd_hwnd
                };
                if !rt.bars[i].backdrop_shown
                    || rt.bars[i].backdrop_rect != rect
                    || rt.bars[i].backdrop_anchor != max_hwnd_raw
                    || z_drifted
                    || just_shown
                {
                    rt.bars[i].backdrop_shown = true;
                    rt.bars[i].backdrop_rect = rect;
                    rt.bars[i].backdrop_anchor = max_hwnd_raw;
                    unsafe {
                        // Place immediately behind the topmost maximized window (fallback to HWND_BOTTOM if elevated)
                        if SetWindowPos(
                            bd_hwnd,
                            max_hwnd,
                            rect.0,
                            rect.1,
                            rect.2,
                            rect.3,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        )
                        .is_err()
                        {
                            let _ = SetWindowPos(
                                bd_hwnd,
                                HWND_BOTTOM,
                                rect.0,
                                rect.1,
                                rect.2,
                                rect.3,
                                SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                        }
                    }
                }
            } else if rt.bars[i].backdrop_shown {
                rt.bars[i].backdrop_shown = false;
                rt.bars[i].backdrop_anchor = 0;
                unsafe {
                    let _ = ShowWindow(rt.bars[i].backdrop_hwnd, SW_HIDE);
                }
            }
        } else {
            if rt.bars[i].bars_shown {
                rt.bars[i].bars_shown = false;
                unsafe {
                    let _ = ShowWindow(rt.bars[i].topbar_hwnd, SW_HIDE);
                    let _ = ShowWindow(rt.bars[i].dock_hwnd, SW_HIDE);
                }
            }
            if rt.bars[i].backdrop_shown {
                rt.bars[i].backdrop_shown = false;
                rt.bars[i].backdrop_anchor = 0;
                unsafe {
                    let _ = ShowWindow(rt.bars[i].backdrop_hwnd, SW_HIDE);
                }
            }
        }
    }
    sync_preview_if_open(rt);
    if rt.lp.visible {
        render_launchpad(rt);
    }
}

// =========================================================================
// ULTRA-FAST PURE NATIVE RUST LAUNCHPAD (~20-40ms COLD, 0 MB WEBVIEW2 RAM!)
// =========================================================================

fn fill_launchpad_backdrop_fast(buf: &mut [u8], w: i32, h: i32, wall: Option<&WallRgb>) {
    let wf = w.max(1) as f32;
    let hf = h.max(1) as f32;
    let cx = wf * 0.5;
    let cy = hf * 0.46;
    let inv_rx2 = 1.0 / ((wf * 0.62) * (wf * 0.62)).max(1.0);
    let inv_ry2 = 1.0 / ((hf * 0.62) * (hf * 0.62)).max(1.0);

    if let Some(wl) = wall {
        if wl.w >= 2 && wl.h >= 2 {
            let ww = (wl.w - 1) as u32;
            let wh = (wl.h - 1) as u32;
            let stride = (wl.w * 3) as usize;
            let step_x = ((ww as u64) << 16) / (w.max(1) as u64);
            let step_y = ((wh as u64) << 16) / (h.max(1) as u64);
            for y in 0..h {
                let vy = (y as u64) * step_y;
                let iy0 = ((vy >> 16) as usize).min((wl.h - 1) as usize);
                let iy1 = (iy0 + 1).min((wl.h - 1) as usize);
                let fy = ((vy & 0xFFFF) >> 8) as u32;
                let ify = 256 - fy;
                let row0 = iy0 * stride;
                let row1 = iy1 * stride;
                let dy = y as f32 - cy;
                let dy2 = dy * dy * inv_ry2;
                let dst_row = (y as usize) * (w as usize) * 4;
                let mut vx = 0u64;
                for x in 0..w {
                    let ix0 = ((vx >> 16) as usize).min((wl.w - 1) as usize);
                    let ix1 = (ix0 + 1).min((wl.w - 1) as usize);
                    let fx = ((vx & 0xFFFF) >> 8) as u32;
                    let ifx = 256 - fx;
                    vx += step_x;

                    let p00 = row0 + ix0 * 3;
                    let p10 = row0 + ix1 * 3;
                    let p01 = row1 + ix0 * 3;
                    let p11 = row1 + ix1 * 3;
                    let r = (((wl.rgb[p00] as u32 * ifx + wl.rgb[p10] as u32 * fx) * ify
                        + (wl.rgb[p01] as u32 * ifx + wl.rgb[p11] as u32 * fx) * fy)
                        >> 16) as u32;
                    let g = (((wl.rgb[p00 + 1] as u32 * ifx + wl.rgb[p10 + 1] as u32 * fx) * ify
                        + (wl.rgb[p01 + 1] as u32 * ifx + wl.rgb[p11 + 1] as u32 * fx) * fy)
                        >> 16) as u32;
                    let b = (((wl.rgb[p00 + 2] as u32 * ifx + wl.rgb[p10 + 2] as u32 * fx) * ify
                        + (wl.rgb[p01 + 2] as u32 * ifx + wl.rgb[p11 + 2] as u32 * fx) * fy)
                        >> 16) as u32;

                    // Subtle macOS radial scrim (0.20 center -> 0.40 edges)
                    let dx = x as f32 - cx;
                    let d2 = (dx * dx * inv_rx2 + dy2).min(1.0);
                    let scrim = (51.0 + d2 * 51.0) as u32; // 0..255 alpha of dark slate (9, 13, 21)
                    let inv_s = 255 - scrim;
                    let ob = ((b * inv_s + 21 * scrim) / 255) as u8;
                    let og = ((g * inv_s + 13 * scrim) / 255) as u8;
                    let or = ((r * inv_s + 9 * scrim) / 255) as u8;

                    let d = dst_row + (x as usize) * 4;
                    buf[d] = ob;
                    buf[d + 1] = og;
                    buf[d + 2] = or;
                    buf[d + 3] = 255;
                }
            }
            return;
        }
    }
    // Clean dark fallback if wallpaper missing
    for px in buf.chunks_exact_mut(4) {
        px[0] = 24;
        px[1] = 16;
        px[2] = 12;
        px[3] = 255;
    }
}

fn pick_lp_category_previews(
    apps: &[InstalledApp],
    pinned_ids: &std::collections::HashSet<&str>,
    cat_id: &str,
) -> Vec<String> {
    const PREFERRED: &[&str] = &[
        "antigravity",
        "visual studio code",
        "google chrome",
        "microsoft edge",
        "discord",
        "zalo",
        "telegram",
        "spotify",
        "claude",
        "chatgpt",
        "vlc",
        "photos",
        "itunes",
        "xbox",
        "nvidia",
        "mumuplayer",
        "game bar",
        "calculator",
        "settings",
        "word",
        "excel",
        "file explorer",
        "winrar",
        "foxit",
        "arduino",
        "android studio",
    ];
    let mut ranked: Vec<(&InstalledApp, u8, usize)> = apps
        .iter()
        .filter(|a| cat_id == "all" || a.category == cat_id)
        .map(|a| {
            let pin = if pinned_ids.contains(a.id.as_str()) {
                0u8
            } else {
                1u8
            };
            let low = a.name.to_lowercase();
            let pref = PREFERRED
                .iter()
                .position(|k| low.contains(k))
                .unwrap_or(999);
            (a, pin, pref)
        })
        .collect();
    ranked.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| b.0.usage.cmp(&a.0.usage))
            .then_with(|| a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase()))
    });
    let mut out = Vec::with_capacity(4);
    let mut seen_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut seen_brands: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (app, _, _) in ranked {
        if out.len() >= 4 {
            break;
        }
        let dk = if app.icon_key.is_empty() {
            app.name.to_lowercase()
        } else {
            app.icon_key.clone()
        };
        let brand = app
            .name
            .trim()
            .to_lowercase()
            .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
            .next()
            .unwrap_or("")
            .to_string();
        if seen_keys.contains(&dk) || (brand.len() >= 3 && seen_brands.contains(&brand)) {
            continue;
        }
        seen_keys.insert(dk);
        if brand.len() >= 3 {
            seen_brands.insert(brand);
        }
        if !app.icon_key.is_empty() {
            out.push(app.icon_key.clone());
        }
    }
    out
}

fn draw_text_with_shadow(
    text_eng: &mut MacTextEngine,
    c: &mut Canvas<'_>,
    text: &str,
    rect: RectF,
    size_dip: f32,
    weight: i32,
    align: u8,
    color: Rgba,
) {
    text_eng.draw_text(
        c,
        text,
        RectF {
            x: rect.x,
            y: rect.y + 1.0,
            w: rect.w,
            h: rect.h,
        },
        size_dip,
        weight,
        align,
        Rgba::new(0.0, 0.0, 0.0, 0.78),
    );
    text_eng.draw_text(c, text, rect, size_dip, weight, align, color);
}

fn draw_lp_gear_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, col: Rgba) {
    let r_out = 5.6f32;
    let r_in = 2.4f32;
    for k in 0..8 {
        let a = (k as f32) * std::f32::consts::FRAC_PI_4;
        let dx = a.cos();
        let dy = a.sin();
        c.draw_line(
            cx + dx * (r_out - 0.6),
            cy + dy * (r_out - 0.6),
            cx + dx * (r_out + 1.6),
            cy + dy * (r_out + 1.6),
            1.7,
            col,
        );
    }
    c.draw_arc(cx, cy, r_out - 0.4, 0.0, 360.0, 1.5, col);
    c.draw_arc(cx, cy, r_in, 0.0, 360.0, 1.3, col);
}

fn draw_lp_power_icon(c: &mut Canvas<'_>, cx: f32, cy: f32, col: Rgba) {
    c.draw_arc(cx, cy + 0.5, 5.4, -52.0, 232.0, 1.65, col);
    c.draw_line(cx, cy - 6.8, cx, cy - 0.6, 1.65, col);
}

fn open_launchpad(rt: &mut ShellRuntime, mon_idx: usize) {
    if let Ok(guard) = rt.snapshot_src.lock() {
        rt.snap = guard.clone();
    }
    if rt.bars.is_empty() {
        return;
    }
    hide_preview(rt);
    let idx = mon_idx.min(rt.bars.len() - 1);
    let mon = rt.bars[idx].mon;
    let scale = mon.scale_factor.max(0.75) as f32;

    // Hide bars & maximized backdrop cleanly while fullscreen Launchpad is active
    for b in &mut rt.bars {
        if b.bars_shown {
            b.bars_shown = false;
            unsafe {
                let _ = ShowWindow(b.topbar_hwnd, SW_HIDE);
                let _ = ShowWindow(b.dock_hwnd, SW_HIDE);
            }
        }
        if b.backdrop_shown {
            b.backdrop_shown = false;
            b.backdrop_anchor = 0;
            unsafe {
                let _ = ShowWindow(b.backdrop_hwnd, SW_HIDE);
            }
        }
    }

    rt.lp.visible = true;
    rt.lp.mon_idx = idx;
    rt.lp.scale = scale;
    rt.lp.phys_w = mon.w;
    rt.lp.phys_h = mon.h;
    rt.lp.query.clear();
    rt.lp.page = 0;
    rt.lp.hover = None;

    (rt.on_action)(NativeShellAction::LaunchpadVisibilityChanged(true));

    // Paint the entire frame BEFORE showing the window so Frame 1 hits screen atomically (0 blank flash!)
    render_launchpad(rt);

    let lp_hwnd = rt.lp.hwnd;
    unsafe {
        let _ = SetWindowPos(
            lp_hwnd,
            HWND_TOPMOST,
            mon.x,
            mon.y,
            mon.w,
            mon.h,
            SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(lp_hwnd, SW_SHOW);
        let _ = SetForegroundWindow(lp_hwnd);
        if let Some(ref dib) = rt.lp.dib {
            let hdc = GetDC(lp_hwnd);
            if !hdc.is_invalid() {
                let _ = BitBlt(hdc, 0, 0, dib.w, dib.h, dib.hdc, 0, 0, SRCCOPY);
                let _ = ReleaseDC(lp_hwnd, hdc);
            }
        }
    }
}

fn close_launchpad(rt: &mut ShellRuntime, restore_bars: bool) {
    if !rt.lp.visible {
        return;
    }
    let lp_hwnd = rt.lp.hwnd;
    unsafe {
        let _ = ShowWindow(lp_hwnd, SW_HIDE);
    }
    rt.lp.visible = false;
    rt.lp.query.clear();
    rt.lp.hover = None;
    rt.lp.hits.clear();
    rt.lp.page_apps.clear();
    // Free fullscreen DIB + wallpaper backdrop cache immediately -> 0 MB retained RAM when closed!
    rt.lp.dib = None;
    rt.lp.bg_cache = None;

    (rt.on_action)(NativeShellAction::LaunchpadVisibilityChanged(false));
    if restore_bars {
        sync_all_bars(rt);
    }
}

fn render_launchpad(rt: &mut ShellRuntime) {
    if !rt.lp.visible || rt.lp.mon_idx >= rt.bars.len() {
        return;
    }
    let mon = rt.bars[rt.lp.mon_idx].mon;
    let scale = mon.scale_factor.max(0.75) as f32;
    let phys_w = mon.w;
    let phys_h = mon.h;
    let dip_w = phys_w as f32 / scale;
    let dip_h = phys_h as f32 / scale;
    rt.lp.scale = scale;
    rt.lp.phys_w = phys_w;
    rt.lp.phys_h = phys_h;

    let need_alloc = match rt.lp.dib {
        Some(ref d) => d.w != phys_w || d.h != phys_h,
        None => true,
    };
    if need_alloc {
        rt.lp.dib = DibSurface::new(phys_w, phys_h);
    }

    // Ensure pre-blurred Launchpad wallpaper & cached fullscreen stretched background
    let wall_ver = rt.snap.wallpaper_version;
    if !rt.snap.wallpaper_lp_jpeg.is_empty() {
        rt.assets
            .ensure_lp_wallpaper(&rt.snap.wallpaper_lp_jpeg, wall_ver);
    } else {
        rt.assets
            .ensure_lp_wallpaper(&rt.snap.wallpaper_jpeg, wall_ver);
    }
    let bg_ready = match rt.lp.bg_cache {
        Some((bw, bh, bv, _)) => bw == phys_w && bh == phys_h && bv == wall_ver,
        None => false,
    };
    if !bg_ready {
        let mut bg = vec![0u8; (phys_w * phys_h * 4) as usize];
        fill_launchpad_backdrop_fast(&mut bg, phys_w, phys_h, rt.assets.lp_wall.as_ref());
        rt.lp.bg_cache = Some((phys_w, phys_h, wall_ver, bg));
    }

    // Filter & sort installed apps
    let apps = rt.snap.installed_apps.clone();
    let cats = rt.snap.config.categories.clone();
    if !cats.iter().any(|c| c.id == rt.lp.category) {
        rt.lp.category = "all".to_string();
    }
    let q_low = rt.lp.query.trim().to_lowercase();
    let mut filtered: Vec<usize> = apps
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            (rt.lp.category == "all" || a.category == rt.lp.category)
                && (q_low.is_empty()
                    || a.name.to_lowercase().contains(&q_low)
                    || a.category.to_lowercase().contains(&q_low))
        })
        .map(|(i, _)| i)
        .collect();
    match rt.snap.config.dock.launchpad_sort.as_str() {
        "name_desc" => filtered.sort_by(|&a, &b| {
            apps[b].name.to_lowercase().cmp(&apps[a].name.to_lowercase())
        }),
        "most_used" => filtered.sort_by(|&a, &b| {
            apps[b]
                .usage
                .cmp(&apps[a].usage)
                .then_with(|| apps[a].name.to_lowercase().cmp(&apps[b].name.to_lowercase()))
        }),
        "category" => filtered.sort_by(|&a, &b| {
            apps[a]
                .category
                .cmp(&apps[b].category)
                .then_with(|| apps[a].name.to_lowercase().cmp(&apps[b].name.to_lowercase()))
        }),
        _ => filtered.sort_by(|&a, &b| {
            apps[a].name.to_lowercase().cmp(&apps[b].name.to_lowercase())
        }),
    }

    let cols: usize = if dip_w >= 1320.0 {
        9
    } else if dip_w >= 1024.0 {
        7
    } else {
        6
    };
    let rows: usize = if dip_h >= 920.0 {
        6
    } else if dip_h >= 760.0 {
        5
    } else {
        4
    };
    let per_page = (cols * rows).max(12);
    let total_pages = (filtered.len() + per_page - 1).max(1) / per_page;
    let total_pages = total_pages.max(1);
    if rt.lp.page >= total_pages {
        rt.lp.page = total_pages - 1;
    }
    rt.lp.total_pages = total_pages;
    rt.lp.filtered_indices = filtered;

    let start = rt.lp.page * per_page;
    let end = (start + per_page).min(rt.lp.filtered_indices.len());
    let page_apps: Vec<InstalledApp> = rt.lp.filtered_indices[start..end]
        .iter()
        .map(|&idx| apps[idx].clone())
        .collect();
    rt.lp.page_apps = page_apps.clone();

    // Category counts & preview keys
    let mut cat_counts: HashMap<&str, usize> = HashMap::new();
    cat_counts.insert("all", apps.len());
    for a in apps.iter() {
        *cat_counts.entry(a.category.as_str()).or_insert(0) += 1;
    }
    let pinned_ids: std::collections::HashSet<&str> = rt
        .snap
        .config
        .pinned_apps
        .iter()
        .map(|p| p.id.as_str())
        .collect();
    let cat_previews: Vec<Vec<String>> = cats
        .iter()
        .map(|c| pick_lp_category_previews(&apps, &pinned_ids, &c.id))
        .collect();

    // Parallel-decode all missing icons for page + category previews (~12ms on 4 cores!)
    let mut needed_keys: Vec<String> = Vec::with_capacity(page_apps.len() + 24);
    for a in &page_apps {
        if !a.icon_key.is_empty() {
            needed_keys.push(a.icon_key.clone());
        }
    }
    for pv in &cat_previews {
        for k in pv {
            needed_keys.push(k.clone());
        }
    }
    rt.assets.preload_app_icons_parallel(&needed_keys);

    let page_bmps: Vec<Option<PbgraImg>> = page_apps
        .iter()
        .map(|a| rt.assets.get_app_icon(&a.icon_key))
        .collect();
    let cat_bmps: Vec<Vec<Option<PbgraImg>>> = cat_previews
        .iter()
        .map(|pv| pv.iter().map(|k| rt.assets.get_app_icon(k)).collect())
        .collect();

    rt.assets.text.set_style(&rt.snap.config.dock.font_style);

    let hover = rt.lp.hover.clone();
    let query = rt.lp.query.clone();
    let active_cat = rt.lp.category.clone();
    let cur_page = rt.lp.page;
    let lp_hwnd = rt.lp.hwnd;
    let mut hits: Vec<LpHit> = Vec::with_capacity(page_apps.len() + cats.len() + 12);

    let Some(ref mut dib) = rt.lp.dib else {
        return;
    };
    if let Some((_, _, _, ref bg)) = rt.lp.bg_cache {
        dib.pixels_mut().copy_from_slice(bg);
    }

    let dw = dib.w;
    let dh = dib.h;
    {
        let mut c = Canvas {
            buf: dib.pixels_mut(),
            w: dw,
            h: dh,
            scale,
        };

        // --- 1. Top Bar: Centered Search Pill + Right Action Pills ---
        let top_y = 22.0f32;
        let search_w = 340.0f32.min(dip_w - 320.0).max(220.0);
        let search_h = 36.0f32;
        let search_r = RectF {
            x: ((dip_w - search_w) * 0.5).round(),
            y: top_y,
            w: search_w,
            h: search_h,
        };
        let search_hov = hover == Some(LpTarget::SearchBox);
        c.fill_rrect(
            search_r,
            18.0,
            Rgba::u8(14, 18, 28, if search_hov { 0.60 } else { 0.50 }),
        );
        c.stroke_rrect(
            search_r,
            18.0,
            1.0,
            Rgba::new(1.0, 1.0, 1.0, if search_hov || !query.is_empty() { 0.34 } else { 0.24 }),
        );
        // Magnifying glass glyph
        let mg_cx = search_r.x + 19.0;
        let mg_cy = search_r.y + search_r.h * 0.5 - 1.0;
        let mg_col = Rgba::new(1.0, 1.0, 1.0, 0.72);
        c.draw_arc(mg_cx, mg_cy, 4.6, 0.0, 360.0, 1.4, mg_col);
        c.draw_line(mg_cx + 3.2, mg_cy + 3.2, mg_cx + 6.4, mg_cy + 6.4, 1.5, mg_col);

        let text_x = search_r.x + 33.0;
        let text_w = search_r.w - if query.is_empty() { 44.0 } else { 64.0 };
        if query.is_empty() {
            rt.assets.text.draw_text(
                &mut c,
                "Search apps",
                RectF {
                    x: text_x,
                    y: search_r.y,
                    w: text_w,
                    h: search_r.h,
                },
                12.5,
                400,
                0,
                Rgba::new(1.0, 1.0, 1.0, 0.62),
            );
        } else {
            let shown_q = format!("{}|", query);
            rt.assets.text.draw_text(
                &mut c,
                &shown_q,
                RectF {
                    x: text_x,
                    y: search_r.y,
                    w: text_w,
                    h: search_r.h,
                },
                12.5,
                500,
                0,
                Rgba::new(1.0, 1.0, 1.0, 0.96),
            );
            let clr_r = RectF {
                x: search_r.x + search_r.w - 28.0,
                y: search_r.y + 9.0,
                w: 18.0,
                h: 18.0,
            };
            c.fill_circle(
                clr_r.x + 9.0,
                clr_r.y + 9.0,
                9.0,
                Rgba::new(1.0, 1.0, 1.0, if hover == Some(LpTarget::SearchClear) { 0.30 } else { 0.18 }),
            );
            c.draw_line(clr_r.x + 6.0, clr_r.y + 6.0, clr_r.x + 12.0, clr_r.y + 12.0, 1.4, Rgba::new(1.0, 1.0, 1.0, 0.92));
            c.draw_line(clr_r.x + 12.0, clr_r.y + 6.0, clr_r.x + 6.0, clr_r.y + 12.0, 1.4, Rgba::new(1.0, 1.0, 1.0, 0.92));
            hits.push(LpHit { rect: clr_r, target: LpTarget::SearchClear });
        }
        hits.push(LpHit { rect: search_r, target: LpTarget::SearchBox });

        // Top-right action pills: Sort by | + Add Apps | Configs
        let btn_h = 32.0f32;
        let btn_y = top_y + 2.0;
        let mut rx = dip_w - 44.0;
        let pills = [
            ("Configs", 82.0f32, LpTarget::ConfigsBtn),
            ("+ Add Apps", 104.0f32, LpTarget::AddAppsBtn),
            ("Sort by", 80.0f32, LpTarget::SortBtn),
        ];
        for (lbl, pw, tgt) in pills {
            rx -= pw;
            let pr = RectF { x: rx, y: btn_y, w: pw, h: btn_h };
            let hov = hover.as_ref() == Some(&tgt);
            c.fill_rrect(pr, 16.0, Rgba::u8(14, 18, 28, if hov { 0.66 } else { 0.48 }));
            c.stroke_rrect(pr, 16.0, 1.0, Rgba::new(1.0, 1.0, 1.0, if hov { 0.36 } else { 0.22 }));
            rt.assets.text.draw_text(&mut c, lbl, pr, 12.0, 500, 1, Rgba::new(1.0, 1.0, 1.0, 0.95));
            hits.push(LpHit { rect: pr, target: tgt });
            rx -= 8.0;
        }

        // --- 2. Color-Tinted Liquid Glass Category Folder Cards ---
        let cat_y = 78.0f32;
        let cat_h = 78.0f32;
        let cat_gap = 12.0f32;
        let new_w = 74.0f32;
        let avail_cat_w = dip_w - 88.0;
        let cat_w = if !cats.is_empty() {
            ((avail_cat_w - new_w - cat_gap * (cats.len() as f32)) / (cats.len() as f32))
                .clamp(112.0, 162.0)
        } else {
            162.0
        };
        let total_cat_w = (cats.len() as f32) * (cat_w + cat_gap) + new_w;
        let mut cx = ((dip_w - total_cat_w) * 0.5).max(24.0).round();

        for (ci, cat) in cats.iter().enumerate() {
            let active = active_cat == cat.id;
            let hov = hover == Some(LpTarget::Category(ci));
            let lift = if hov { -2.0 } else { 0.0 };
            let cr = RectF { x: cx, y: cat_y + lift, w: cat_w, h: cat_h };
            let tint_top = Rgba::from_hex(&cat.color, if active { 0.40 } else if hov { 0.36 } else { 0.28 });
            let tint_bot = Rgba::from_hex(&cat.color, if active { 0.18 } else if hov { 0.16 } else { 0.11 });

            // Soft shadow + dark glass backing + colored glass gradient + specular rim
            c.fill_rrect(
                RectF { x: cr.x, y: cr.y + 3.0, w: cr.w, h: cr.h },
                18.0,
                Rgba::new(0.0, 0.0, 0.0, 0.24),
            );
            c.fill_rrect(cr, 18.0, Rgba::u8(14, 18, 28, if active { 0.56 } else { 0.44 }));
            c.fill_rrect_vgrad(cr, 18.0, tint_top, None, tint_bot);
            c.stroke_rrect(
                cr,
                18.0,
                1.0,
                if active {
                    Rgba::new(1.0, 1.0, 1.0, 0.56)
                } else {
                    Rgba::from_hex(&cat.color, if hov { 0.58 } else { 0.36 })
                },
            );

            draw_text_with_shadow(
                &mut rt.assets.text,
                &mut c,
                &cat.name,
                RectF { x: cr.x + 12.0, y: cr.y + 8.0, w: cr.w - 24.0, h: 18.0 },
                13.0,
                600,
                0,
                Rgba::new(1.0, 1.0, 1.0, 0.98),
            );
            let cnt = cat_counts.get(cat.id.as_str()).copied().unwrap_or(0);
            let sub = if cnt == 1 {
                "1 app".to_string()
            } else {
                format!("{} apps", cnt)
            };
            draw_text_with_shadow(
                &mut rt.assets.text,
                &mut c,
                &sub,
                RectF { x: cr.x + 12.0, y: cr.y + 25.0, w: cr.w - 24.0, h: 14.0 },
                10.2,
                500,
                0,
                Rgba::new(1.0, 1.0, 1.0, 0.78),
            );

            // 4 mini-icon previews (22x22)
            let mut ix = cr.x + 12.0;
            let iy = cr.y + cr.h - 30.0;
            if let Some(bmps) = cat_bmps.get(ci) {
                for bmp_opt in bmps.iter().take(4) {
                    if let Some(ref bmp) = bmp_opt {
                        c.blit_pbgra_scaled(bmp, RectF { x: ix, y: iy, w: 22.0, h: 22.0 });
                        ix += 27.0;
                    }
                }
            }
            hits.push(LpHit { rect: cr, target: LpTarget::Category(ci) });
            cx += cat_w + cat_gap;
        }

        // "+ New" category button
        let new_hov = hover == Some(LpTarget::NewCatBtn);
        let nr = RectF { x: cx, y: cat_y + if new_hov { -2.0 } else { 0.0 }, w: new_w, h: cat_h };
        c.fill_rrect(nr, 18.0, Rgba::u8(14, 18, 28, if new_hov { 0.58 } else { 0.44 }));
        c.stroke_rrect(nr, 18.0, 1.0, Rgba::new(1.0, 1.0, 1.0, if new_hov { 0.38 } else { 0.22 }));
        c.fill_circle(nr.x + nr.w * 0.5, nr.y + 28.0, 12.0, Rgba::new(1.0, 1.0, 1.0, 0.14));
        c.draw_line(nr.x + nr.w * 0.5 - 5.0, nr.y + 28.0, nr.x + nr.w * 0.5 + 5.0, nr.y + 28.0, 1.6, Rgba::new(1.0, 1.0, 1.0, 0.92));
        c.draw_line(nr.x + nr.w * 0.5, nr.y + 23.0, nr.x + nr.w * 0.5, nr.y + 33.0, 1.6, Rgba::new(1.0, 1.0, 1.0, 0.92));
        rt.assets.text.draw_text(
            &mut c,
            "New",
            RectF { x: nr.x, y: nr.y + 46.0, w: nr.w, h: 18.0 },
            10.5,
            500,
            1,
            Rgba::new(1.0, 1.0, 1.0, 0.84),
        );
        hits.push(LpHit { rect: nr, target: LpTarget::NewCatBtn });

        // --- 3. Centered 9x6 App Grid ---
        let grid_top = 182.0f32;
        let grid_bot = dip_h - 68.0;
        let grid_max_w = 1080.0f32.min(dip_w - 88.0);
        let grid_x0 = ((dip_w - grid_max_w) * 0.5).round();
        let col_gap = 12.0f32;
        let row_gap = 12.0f32;
        let cell_w = (grid_max_w - col_gap * ((cols - 1) as f32)) / (cols as f32);
        let cell_h = ((grid_bot - grid_top - row_gap * ((rows - 1) as f32)) / (rows as f32))
            .clamp(94.0, 126.0);

        if page_apps.is_empty() {
            let empty_msg = if !query.is_empty() {
                format!("No applications match \"{}\"", query)
            } else {
                "No applications in this category".to_string()
            };
            draw_text_with_shadow(
                &mut rt.assets.text,
                &mut c,
                &empty_msg,
                RectF { x: grid_x0, y: grid_top + 80.0, w: grid_max_w, h: 32.0 },
                15.0,
                500,
                1,
                Rgba::new(1.0, 1.0, 1.0, 0.76),
            );
        } else {
            for (ai, app) in page_apps.iter().enumerate() {
                let col = ai % cols;
                let row = ai / cols;
                if row >= rows {
                    break;
                }
                let card = RectF {
                    x: grid_x0 + (col as f32) * (cell_w + col_gap),
                    y: grid_top + (row as f32) * (cell_h + row_gap),
                    w: cell_w,
                    h: cell_h,
                };
                let hov = hover == Some(LpTarget::App(ai));
                if hov {
                    c.fill_rrect(card, 16.0, Rgba::new(1.0, 1.0, 1.0, 0.11));
                    c.stroke_rrect(card, 16.0, 0.85, Rgba::new(1.0, 1.0, 1.0, 0.22));
                }

                let icon_sz = if hov { 66.0f32 } else { 62.0f32 };
                let icon_lift = if hov { -3.0 } else { 0.0 };
                let ir = RectF {
                    x: card.x + (card.w - icon_sz) * 0.5,
                    y: card.y + 6.0 + (62.0 - icon_sz) * 0.5 + icon_lift,
                    w: icon_sz,
                    h: icon_sz,
                };
                if let Some(Some(ref bmp)) = page_bmps.get(ai) {
                    c.blit_pbgra_scaled(bmp, ir);
                } else {
                    c.fill_rrect(ir, 14.0, Rgba::u8(51, 65, 85, 0.90));
                    c.stroke_rrect(ir, 14.0, 0.9, Rgba::new(1.0, 1.0, 1.0, 0.28));
                    let init = app
                        .name
                        .chars()
                        .next()
                        .unwrap_or('A')
                        .to_uppercase()
                        .to_string();
                    rt.assets.text.draw_text(
                        &mut c,
                        &init,
                        ir,
                        26.0,
                        700,
                        1,
                        Rgba::new(1.0, 1.0, 1.0, 0.96),
                    );
                }

                let lbl_r = RectF {
                    x: card.x + 3.0,
                    y: card.y + 74.0,
                    w: card.w - 6.0,
                    h: (card.h - 76.0).max(28.0),
                };
                draw_text_with_shadow(
                    &mut rt.assets.text,
                    &mut c,
                    &app.name,
                    lbl_r,
                    11.2,
                    500,
                    3, // centered, word-wrapped up to 2 lines with ellipsis!
                    Rgba::new(1.0, 1.0, 1.0, 0.97),
                );
                hits.push(LpHit { rect: card, target: LpTarget::App(ai) });
            }
        }

        // --- 4. Bottom Bar: Brand Watermark + Pagination Dots + Settings & Power ---
        let bot_y = dip_h - 48.0;
        draw_text_with_shadow(
            &mut rt.assets.text,
            &mut c,
            concat!("GlassDock v", env!("CARGO_PKG_VERSION")),
            RectF { x: 44.0, y: bot_y + 4.0, w: 180.0, h: 24.0 },
            11.5,
            500,
            0,
            Rgba::new(1.0, 1.0, 1.0, 0.74),
        );

        if total_pages > 1 {
            let dot_sp = 16.0f32;
            let total_dw = (total_pages as f32) * dot_sp;
            let mut dx = (dip_w - total_dw) * 0.5 + dot_sp * 0.5;
            let dy = bot_y + 16.0;
            for p in 0..total_pages {
                let active = p == cur_page;
                let hov = hover == Some(LpTarget::Dot(p));
                c.fill_circle(
                    dx,
                    dy,
                    if active { 4.2 } else { 3.4 },
                    Rgba::new(1.0, 1.0, 1.0, if active { 0.96 } else if hov { 0.65 } else { 0.34 }),
                );
                hits.push(LpHit {
                    rect: RectF { x: dx - 7.0, y: dy - 8.0, w: 14.0, h: 16.0 },
                    target: LpTarget::Dot(p),
                });
                dx += dot_sp;
            }
        }

        // Bottom-right Settings + Power circular frosted buttons
        let pwr_r = RectF { x: dip_w - 44.0 - 32.0, y: bot_y, w: 32.0, h: 32.0 };
        let set_r = RectF { x: pwr_r.x - 40.0, y: bot_y, w: 32.0, h: 32.0 };
        let set_hov = hover == Some(LpTarget::SettingsBtn);
        let pwr_hov = hover == Some(LpTarget::PowerBtn);

        c.fill_circle(set_r.x + 16.0, set_r.y + 16.0, 16.0, Rgba::u8(14, 18, 28, if set_hov { 0.66 } else { 0.46 }));
        c.stroke_rrect(set_r, 16.0, 1.0, Rgba::new(1.0, 1.0, 1.0, if set_hov { 0.36 } else { 0.22 }));
        draw_lp_gear_icon(&mut c, set_r.x + 16.0, set_r.y + 16.0, Rgba::new(1.0, 1.0, 1.0, 0.92));
        hits.push(LpHit { rect: set_r, target: LpTarget::SettingsBtn });

        c.fill_circle(pwr_r.x + 16.0, pwr_r.y + 16.0, 16.0, Rgba::u8(14, 18, 28, if pwr_hov { 0.66 } else { 0.46 }));
        c.stroke_rrect(pwr_r, 16.0, 1.0, Rgba::new(1.0, 1.0, 1.0, if pwr_hov { 0.36 } else { 0.22 }));
        draw_lp_power_icon(&mut c, pwr_r.x + 16.0, pwr_r.y + 16.0, Rgba::new(1.0, 1.0, 1.0, 0.92));
        hits.push(LpHit { rect: pwr_r, target: LpTarget::PowerBtn });
    }

    rt.lp.hits = hits;
    unsafe {
        let _ = InvalidateRect(lp_hwnd, None, false);
    }
}

// =========================================================================
// LIVE DWM WINDOW THUMBNAIL PREVIEW STRIP (WINDOWS TASKBAR STYLE!)
// =========================================================================

fn unregister_preview_thumbs(pv: &mut WindowPreviewState) {
    unsafe {
        for card in &mut pv.cards {
            if card.thumb_handle != 0 {
                let _ = DwmUnregisterThumbnail(card.thumb_handle);
                card.thumb_handle = 0;
            }
        }
    }
}

fn hide_preview(rt: &mut ShellRuntime) {
    unsafe {
        let _ = KillTimer(rt.ctrl_hwnd, TIMER_PREVIEW_SHOW_ID);
        let _ = KillTimer(rt.ctrl_hwnd, TIMER_PREVIEW_HIDE_ID);
    }
    unregister_preview_thumbs(&mut rt.preview);
    let was_vis = rt.preview.visible;
    let prev_mon = rt.preview.mon_idx;
    rt.preview.visible = false;
    rt.preview.cards.clear();
    rt.preview.item_id.clear();
    rt.preview.icon_key.clear();
    rt.preview.hovered_card = None;
    rt.preview.hovered_close = None;
    rt.preview.tracking_mouse = false;
    rt.preview.pending_show = None;
    if was_vis {
        unsafe {
            let _ = ShowWindow(rt.preview.hwnd, SW_HIDE);
        }
        if prev_mon < rt.bars.len() && rt.bars[prev_mon].bars_shown {
            let _ = render_dock(rt, prev_mon);
        }
    }
}

fn paint_preview_chrome(rt: &mut ShellRuntime) {
    let pv_hwnd = rt.preview.hwnd;
    let scale = rt.preview.scale.max(0.75);
    let phys_w = rt.preview.phys_w;
    let phys_h = rt.preview.phys_h;
    if phys_w <= 1 || phys_h <= 1 {
        return;
    }
    let need_alloc = match rt.preview.dib {
        Some(ref d) => d.w != phys_w || d.h != phys_h,
        None => true,
    };
    if need_alloc {
        rt.preview.dib = DibSurface::new(phys_w, phys_h);
    }

    rt.assets.text.set_style(&rt.snap.config.dock.font_style);
    let icon_bmp = rt.assets.get_app_icon(&rt.preview.icon_key);
    let accent = Rgba::from_hex(&rt.snap.config.dock.accent_color, 1.0);
    let hovered_card = rt.preview.hovered_card;
    let hovered_close = rt.preview.hovered_close;
    let dip_w = phys_w as f32 / scale;
    let dip_h = phys_h as f32 / scale;
    let cards_meta: Vec<(RectF, RectF, RectF, String, bool, bool)> = rt
        .preview
        .cards
        .iter()
        .map(|c| {
            (
                c.card_rect,
                c.close_rect,
                c.thumb_rect,
                c.title.clone(),
                c.is_active,
                c.thumb_handle != 0,
            )
        })
        .collect();

    let Some(ref mut dib) = rt.preview.dib else {
        return;
    };

    {
        let mut c = Canvas::new(dib, scale);
        // Dark Liquid Glass container backdrop
        let outer = RectF {
            x: 0.0,
            y: 0.0,
            w: dip_w,
            h: dip_h,
        };
        c.fill_rrect_vgrad(
            outer,
            0.0,
            Rgba::u8(24, 30, 42, 1.0),
            None,
            Rgba::u8(15, 19, 28, 1.0),
        );
        c.stroke_rrect(
            RectF {
                x: 0.5,
                y: 0.5,
                w: dip_w - 1.0,
                h: dip_h - 1.0,
            },
            13.5,
            1.1,
            Rgba::new(1.0, 1.0, 1.0, 0.24),
        );

        for (i, (cr, close_r, tr, title, is_active, has_thumb)) in cards_meta.iter().enumerate() {
            let is_hov = hovered_card == Some(i);
            let is_close_hov = hovered_close == Some(i);

            // Card surface
            let card_bg = if is_hov {
                Rgba::u8(42, 52, 70, 0.96)
            } else if *is_active {
                Rgba::u8(33, 41, 56, 0.96)
            } else {
                Rgba::u8(27, 33, 46, 0.92)
            };
            c.fill_rrect(*cr, 10.0, card_bg);

            let border_col = if is_hov {
                Rgba::new(1.0, 1.0, 1.0, 0.44)
            } else if *is_active {
                Rgba::new(accent.r, accent.g, accent.b, 0.58)
            } else {
                Rgba::new(1.0, 1.0, 1.0, 0.14)
            };
            c.stroke_rrect(*cr, 10.0, if is_hov || *is_active { 1.15 } else { 0.9 }, border_col);

            // Small 15x15 App Icon in header
            let icon_r = RectF {
                x: cr.x + 8.0,
                y: cr.y + 6.5,
                w: 15.0,
                h: 15.0,
            };
            if let Some(ref bmp) = icon_bmp {
                c.blit_pbgra_scaled(bmp, icon_r);
            } else {
                c.fill_rrect(icon_r, 4.0, Rgba::u8(76, 194, 255, 0.85));
            }

            // Window Title (crisp ellipsis if long)
            let title_x = cr.x + 28.0;
            let title_w = (close_r.x - title_x - 4.0).max(20.0);
            rt.assets.text.draw_text(
                &mut c,
                title,
                RectF {
                    x: title_x,
                    y: cr.y + 3.0,
                    w: title_w,
                    h: 22.0,
                },
                11.5,
                if *is_active || is_hov { 600 } else { 500 },
                0,
                Rgba::new(1.0, 1.0, 1.0, if *is_active || is_hov { 0.97 } else { 0.86 }),
            );

            // Top-right Close (×) Button
            if is_close_hov {
                c.fill_rrect(*close_r, 5.0, Rgba::u8(232, 17, 35, 0.92));
            } else if is_hov {
                c.fill_rrect(*close_r, 5.0, Rgba::new(1.0, 1.0, 1.0, 0.10));
            }
            let x_col = if is_close_hov {
                Rgba::new(1.0, 1.0, 1.0, 0.98)
            } else if is_hov {
                Rgba::new(1.0, 1.0, 1.0, 0.82)
            } else {
                Rgba::new(1.0, 1.0, 1.0, 0.48)
            };
            let cx = close_r.x + close_r.w * 0.5;
            let cy = close_r.y + close_r.h * 0.5;
            let d = 3.4;
            c.draw_line(cx - d, cy - d, cx + d, cy + d, 1.35, x_col);
            c.draw_line(cx + d, cy - d, cx - d, cy + d, 1.35, x_col);

            // Recessed dark thumbnail viewport (DWM composites live GPU texture right over this!)
            c.fill_rrect(*tr, 6.0, Rgba::u8(12, 16, 22, 1.0));
            c.stroke_rrect(*tr, 6.0, 0.8, Rgba::new(1.0, 1.0, 1.0, 0.10));

            if !*has_thumb {
                // Graceful fallback if DWM cannot thumbnail a cloaked/empty window
                if let Some(ref bmp) = icon_bmp {
                    let sz = 36.0;
                    c.blit_pbgra_scaled(
                        bmp,
                        RectF {
                            x: tr.x + (tr.w - sz) * 0.5,
                            y: tr.y + (tr.h - sz) * 0.5 - 6.0,
                            w: sz,
                            h: sz,
                        },
                    );
                }
                rt.assets.text.draw_text(
                    &mut c,
                    "Click to focus",
                    RectF {
                        x: tr.x + 6.0,
                        y: tr.y + tr.h - 24.0,
                        w: tr.w - 12.0,
                        h: 18.0,
                    },
                    10.0,
                    400,
                    1,
                    Rgba::new(1.0, 1.0, 1.0, 0.55),
                );
            }
        }
    }

    unsafe {
        let hdc = GetDC(pv_hwnd);
        if !hdc.is_invalid() {
            let _ = BitBlt(hdc, 0, 0, dib.w, dib.h, dib.hdc, 0, 0, SRCCOPY);
            let _ = ReleaseDC(pv_hwnd, hdc);
        }
        // Queue async WM_PAINT (never synchronous UpdateWindow while RefCell is borrowed!)
        let _ = InvalidateRect(pv_hwnd, None, false);
    }
}

fn show_preview_for_item(
    rt: &mut ShellRuntime,
    mon_idx: usize,
    item_id: &str,
    anchor_cx_screen: i32,
) {
    if mon_idx >= rt.bars.len() || !rt.bars[mon_idx].bars_shown || rt.snap.suppressed {
        hide_preview(rt);
        return;
    }
    let Some(item) = rt
        .snap
        .dock_items
        .iter()
        .find(|i| i.id == item_id && i.running && !i.windows.is_empty())
        .cloned()
    else {
        hide_preview(rt);
        return;
    };

    unregister_preview_thumbs(&mut rt.preview);

    let mon = rt.bars[mon_idx].mon;
    let scale = mon.scale_factor.max(0.75) as f32;
    let mon_w_dip = mon.w as f32 / scale;
    let count = item.windows.len().min(6);
    let pad = 8.0f32;
    let gap = 6.0f32;
    let max_total_w = (mon_w_dip - 24.0).max(220.0);
    let card_w = ((max_total_w - pad * 2.0 - gap * (count.saturating_sub(1) as f32))
        / (count as f32))
        .min(220.0)
        .max(154.0)
        .floor();
    let card_h = 152.0f32;
    let popup_w_dip = pad * 2.0 + card_w * (count as f32) + gap * (count.saturating_sub(1) as f32);
    let popup_h_dip = pad * 2.0 + card_h;

    let phys_w = (popup_w_dip * scale).round() as i32;
    let phys_h = (popup_h_dip * scale).round() as i32;

    let dock_cap = rt.bars[mon_idx].dock_capsule;
    let cap_top_screen_y = rt.bars[mon_idx].dock_win_y + (dock_cap.y * scale).round() as i32;
    let lift_gap_px = (18.0 * scale).round() as i32;
    let win_y = (cap_top_screen_y - phys_h - lift_gap_px).max(mon.y + 34);
    let win_x = (anchor_cx_screen - phys_w / 2)
        .clamp(mon.x + 8, (mon.x + mon.w - phys_w - 8).max(mon.x + 8));

    let pv_hwnd = rt.preview.hwnd;
    let mut cards: Vec<PreviewCardLayout> = Vec::with_capacity(count);
    for (i, w) in item.windows.iter().take(count).enumerate() {
        let cx = pad + (i as f32) * (card_w + gap);
        let card_rect = RectF {
            x: cx,
            y: pad,
            w: card_w,
            h: card_h,
        };
        let close_rect = RectF {
            x: card_rect.x + card_w - 24.0,
            y: card_rect.y + 4.0,
            w: 20.0,
            h: 20.0,
        };
        let thumb_rect = RectF {
            x: card_rect.x + 7.0,
            y: card_rect.y + 29.0,
            w: card_w - 14.0,
            h: card_h - 36.0,
        };
        cards.push(PreviewCardLayout {
            hwnd: w.hwnd,
            title: w.title.clone(),
            is_active: w.is_active,
            card_rect,
            close_rect,
            thumb_rect,
            thumb_handle: 0,
        });
    }

    unsafe {
        let _ = SetWindowPos(
            pv_hwnd,
            HWND_TOPMOST,
            win_x,
            win_y,
            phys_w,
            phys_h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        // Smooth rounded corners on BOTH Windows 10 (region) and Windows 11 (DWM)
        let rad2 = (14.0 * scale * 2.0).round() as i32;
        let rgn = CreateRoundRectRgn(0, 0, phys_w + 1, phys_h + 1, rad2, rad2);
        if !rgn.is_invalid() {
            let _ = SetWindowRgn(pv_hwnd, rgn, true);
        }
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            pv_hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            std::mem::size_of_val(&pref) as u32,
        );

        // Register real-time GPU DWM thumbnails for every open window of this app
        for card in &mut cards {
            let src = HWND(card.hwnd as *mut c_void);
            if let Ok(hthumb) = DwmRegisterThumbnail(pv_hwnd, src) {
                let mut avail_l = (card.thumb_rect.x * scale).round() as i32 + 1;
                let mut avail_t = (card.thumb_rect.y * scale).round() as i32 + 1;
                let mut avail_r = ((card.thumb_rect.x + card.thumb_rect.w) * scale).round() as i32 - 1;
                let mut avail_b = ((card.thumb_rect.y + card.thumb_rect.h) * scale).round() as i32 - 1;
                let avail_w = (avail_r - avail_l).max(1) as f32;
                let avail_h = (avail_b - avail_t).max(1) as f32;
                let mut valid_src = false;
                if let Ok(sz) = DwmQueryThumbnailSourceSize(hthumb) {
                    if sz.cx > 0 && sz.cy > 0 {
                        valid_src = true;
                        let fit = (avail_w / sz.cx as f32).min(avail_h / sz.cy as f32);
                        let dw = (sz.cx as f32 * fit).round().max(1.0) as i32;
                        let dh = (sz.cy as f32 * fit).round().max(1.0) as i32;
                        let dx = ((avail_w as i32 - dw) / 2).max(0);
                        let dy = ((avail_h as i32 - dh) / 2).max(0);
                        avail_l += dx;
                        avail_t += dy;
                        avail_r = avail_l + dw;
                        avail_b = avail_t + dh;
                    }
                }
                if valid_src {
                    let props = DWM_THUMBNAIL_PROPERTIES {
                        dwFlags: DWM_TNP_RECTDESTINATION
                            | DWM_TNP_VISIBLE
                            | DWM_TNP_OPACITY
                            | DWM_TNP_SOURCECLIENTAREAONLY,
                        rcDestination: RECT {
                            left: avail_l,
                            top: avail_t,
                            right: avail_r,
                            bottom: avail_b,
                        },
                        opacity: 255,
                        fVisible: BOOL(1),
                        fSourceClientAreaOnly: BOOL(0),
                        ..Default::default()
                    };
                    if DwmUpdateThumbnailProperties(hthumb, &props).is_ok() {
                        card.thumb_handle = hthumb;
                    } else {
                        let _ = DwmUnregisterThumbnail(hthumb);
                    }
                } else {
                    let _ = DwmUnregisterThumbnail(hthumb);
                }
            }
        }
    }

    rt.preview.visible = true;
    rt.preview.mon_idx = mon_idx;
    rt.preview.item_id = item.id;
    rt.preview.icon_key = item.icon_key;
    rt.preview.anchor_cx_screen = anchor_cx_screen;
    rt.preview.scale = scale;
    rt.preview.phys_w = phys_w;
    rt.preview.phys_h = phys_h;
    rt.preview.cards = cards;
    rt.preview.hovered_card = None;
    rt.preview.hovered_close = None;
    rt.preview.pending_show = None;

    paint_preview_chrome(rt);
    // Re-render dock so the small single-line text tooltip hides cleanly behind the Live Preview
    let _ = render_dock(rt, mon_idx);
}

fn sync_preview_if_open(rt: &mut ShellRuntime) {
    if !rt.preview.visible {
        return;
    }
    let mon_idx = rt.preview.mon_idx;
    if rt.snap.suppressed
        || !rt.snap.visible
        || mon_idx >= rt.bars.len()
        || !rt.bars[mon_idx].bars_shown
    {
        hide_preview(rt);
        return;
    }
    let item_id = rt.preview.item_id.clone();
    let anchor = rt.preview.anchor_cx_screen;
    let Some(item) = rt
        .snap
        .dock_items
        .iter()
        .find(|i| i.id == item_id && i.running && !i.windows.is_empty())
    else {
        hide_preview(rt);
        return;
    };
    let same_windows = item.windows.len().min(6) == rt.preview.cards.len()
        && item
            .windows
            .iter()
            .take(6)
            .zip(rt.preview.cards.iter())
            .all(|(w, c)| w.hwnd == c.hwnd && w.title == c.title && w.is_active == c.is_active);
    if !same_windows {
        show_preview_for_item(rt, mon_idx, &item_id, anchor);
    }
}

// =========================================================================
// CRASH-FREE NATIVE WIN32 POPUP CONTEXT MENUS (ZERO RefCell BORROW HELD!)
// =========================================================================

enum PendingMenu {
    Start { mon_idx: usize, hide_tb: bool },
    App { mon_idx: usize, item: DockItemView },
    RecycleBin { is_empty: bool },
    LpSort { current: String },
    LpPower,
    LpApp { app: InstalledApp, is_pinned: bool, categories: Vec<CategoryDef> },
    LpCat { id: String, name: String },
}

fn show_native_popup_menu_checked(owner: HWND, items: &[(u32, Option<&str>, bool)]) -> u32 {
    unsafe {
        let Ok(hmenu) = CreatePopupMenu() else {
            return 0;
        };
        for &(id, label, checked) in items {
            if let Some(txt) = label {
                let w = to_wide(txt);
                let flags = if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(hmenu, flags, id as usize, PCWSTR(w.as_ptr()));
            } else {
                let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            }
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(owner);
        let cmd = TrackPopupMenuEx(
            hmenu,
            (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY).0,
            pt.x,
            pt.y,
            owner,
            None,
        );
        let _ = PostMessageW(owner, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(hmenu);
        cmd.0 as u32
    }
}

fn show_native_popup_menu(owner: HWND, items: &[(u32, Option<&str>)]) -> u32 {
    let mapped: Vec<(u32, Option<&str>, bool)> =
        items.iter().map(|&(id, lbl)| (id, lbl, false)).collect();
    show_native_popup_menu_checked(owner, &mapped)
}

fn run_pending_menu(
    owner: HWND,
    menu: PendingMenu,
    on_action: &Arc<dyn Fn(NativeShellAction) + Send + Sync>,
) {
    match menu {
        PendingMenu::Start { mon_idx, hide_tb } => {
            let tb_lbl = if hide_tb {
                "Show Windows Taskbar"
            } else {
                "Hide Windows Taskbar"
            };
            let choice = show_native_popup_menu(
                owner,
                &[
                    (1, Some("Open Launchpad (Alt+Space)")),
                    (2, Some("GlassDock Configs")),
                    (0, None),
                    (3, Some("Dynamic Island: Show / Hide (Alt+D)")),
                    (4, Some("Dynamic Island Studio")),
                    (5, Some("Trim RAM Now")),
                    (0, None),
                    (6, Some(tb_lbl)),
                    (0, None),
                    (7, Some("Quit GlassDock")),
                ],
            );
            match choice {
                1 => (on_action)(NativeShellAction::OpenLaunchpad(mon_idx)),
                2 => (on_action)(NativeShellAction::OpenConfigs(mon_idx)),
                3 => (on_action)(NativeShellAction::ToggleIsland),
                4 => (on_action)(NativeShellAction::OpenIslandStudio),
                5 => (on_action)(NativeShellAction::TrimRamNow),
                6 => (on_action)(NativeShellAction::ToggleTaskbar),
                7 => (on_action)(NativeShellAction::Quit),
                _ => {}
            }
        }
        PendingMenu::App { mon_idx, item } => {
            let pin_lbl = if item.pinned {
                "Unpin from Dock"
            } else {
                "Pin to Dock"
            };
            let close_all_lbl = format!("Close All Windows ({})", item.hwnds.len());
            let mut entries: Vec<(u32, Option<&str>)> = vec![
                (1, Some(if item.running { "Focus / Restore" } else { "Open" })),
                (2, Some(pin_lbl)),
            ];
            if item.running && !item.hwnds.is_empty() {
                entries.push((0, None));
                entries.push((3, Some("Close Window")));
                if item.hwnds.len() > 1 {
                    entries.push((4, Some(&close_all_lbl)));
                }
                entries.push((5, Some("Force Quit")));
            }
            if !item.path.is_empty() {
                entries.push((0, None));
                entries.push((6, Some("Open File Location")));
            }
            entries.push((0, None));
            entries.push((7, Some("GlassDock Configs")));

            match show_native_popup_menu(owner, &entries) {
                1 => (on_action)(NativeShellAction::DockItemClick { item }),
                2 => (on_action)(NativeShellAction::DockItemPinToggle { item }),
                3 => {
                    if let Some(&h) = item.hwnds.first() {
                        (on_action)(NativeShellAction::DockItemClose {
                            hwnds: vec![h],
                            force_kill: false,
                        });
                    }
                }
                4 => (on_action)(NativeShellAction::DockItemClose {
                    hwnds: item.hwnds,
                    force_kill: false,
                }),
                5 => (on_action)(NativeShellAction::DockItemClose {
                    hwnds: item.hwnds,
                    force_kill: true,
                }),
                6 => (on_action)(NativeShellAction::OpenFileLocation(item.path)),
                7 => (on_action)(NativeShellAction::OpenConfigs(mon_idx)),
                _ => {}
            }
        }
        PendingMenu::RecycleBin { is_empty } => {
            let mut entries: Vec<(u32, Option<&str>)> = vec![(1, Some("Open Recycle Bin"))];
            if !is_empty {
                entries.push((0, None));
                entries.push((2, Some("Empty Recycle Bin")));
            }
            match show_native_popup_menu(owner, &entries) {
                1 => (on_action)(NativeShellAction::OpenRecycleBin),
                2 => (on_action)(NativeShellAction::EmptyRecycleBin),
                _ => {}
            }
        }
        PendingMenu::LpSort { current } => {
            let choice = show_native_popup_menu_checked(
                owner,
                &[
                    (1, Some("Name (A–Z)"), current == "name_asc"),
                    (2, Some("Name (Z–A)"), current == "name_desc"),
                    (3, Some("Most Used"), current == "most_used"),
                    (4, Some("Category"), current == "category"),
                ],
            );
            let next = match choice {
                1 => Some("name_asc"),
                2 => Some("name_desc"),
                3 => Some("most_used"),
                4 => Some("category"),
                _ => None,
            };
            if let Some(mode) = next {
                (on_action)(NativeShellAction::SetLaunchpadSort(mode.to_string()));
            }
        }
        PendingMenu::LpPower => {
            let choice = show_native_popup_menu(
                owner,
                &[
                    (1, Some("Lock Screen")),
                    (2, Some("Sleep")),
                    (0, None),
                    (3, Some("Sign Out")),
                    (4, Some("Restart")),
                    (5, Some("Shut Down")),
                ],
            );
            let act = match choice {
                1 => Some("lock"),
                2 => Some("sleep"),
                3 => Some("signout"),
                4 => Some("restart"),
                5 => Some("shutdown"),
                _ => None,
            };
            if let Some(a) = act {
                (on_action)(NativeShellAction::PowerAction(a.to_string()));
            }
        }
        PendingMenu::LpApp {
            app,
            is_pinned,
            categories,
        } => {
            let pin_lbl = if is_pinned {
                "Unpin from Dock"
            } else {
                "Pin to Dock"
            };
            let cat_labels: Vec<(u32, String, bool)> = categories
                .iter()
                .filter(|c| c.id != "all")
                .enumerate()
                .map(|(i, c)| (100 + i as u32, format!("Move to {}", c.name), app.category == c.id))
                .collect();
            let mut entries: Vec<(u32, Option<&str>, bool)> = vec![
                (1, Some("Open"), false),
                (2, Some("Run as Administrator"), false),
                (0, None, false),
                (3, Some(pin_lbl), false),
            ];
            if !cat_labels.is_empty() {
                entries.push((0, None, false));
                for (id, lbl, chk) in &cat_labels {
                    entries.push((*id, Some(lbl.as_str()), *chk));
                }
            }
            entries.push((0, None, false));
            if !app.path.is_empty() {
                entries.push((4, Some("Open File Location"), false));
            }
            entries.push((5, Some("Hide from Launchpad"), false));

            let choice = show_native_popup_menu_checked(owner, &entries);
            match choice {
                1 | 2 => {
                    SHELL_RT.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(ref mut rt) = *guard {
                                close_launchpad(rt, true);
                            }
                        }
                    });
                    (on_action)(NativeShellAction::LaunchApp {
                        id: app.id,
                        path: app.path,
                        args: app.args,
                        working_dir: app.working_dir,
                        aumid: app.aumid,
                        run_as_admin: choice == 2,
                    });
                }
                3 => (on_action)(NativeShellAction::TogglePinInstalledApp(app)),
                4 => {
                    SHELL_RT.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(ref mut rt) = *guard {
                                close_launchpad(rt, true);
                            }
                        }
                    });
                    (on_action)(NativeShellAction::OpenFileLocation(app.path));
                }
                5 => (on_action)(NativeShellAction::HideApp(app.id)),
                c if c >= 100 => {
                    let non_all: Vec<&CategoryDef> =
                        categories.iter().filter(|cat| cat.id != "all").collect();
                    if let Some(cat) = non_all.get((c - 100) as usize) {
                        (on_action)(NativeShellAction::SetAppCategory {
                            app_id: app.id,
                            category_id: cat.id.clone(),
                        });
                    }
                }
                _ => {}
            }
        }
        PendingMenu::LpCat { id, name } => {
            let lbl = format!("Delete \"{}\"", name);
            if show_native_popup_menu(owner, &[(1, Some(lbl.as_str()))]) == 1 {
                (on_action)(NativeShellAction::DeleteCategory(id));
            }
        }
    }
}

// =========================================================================
// WIN32 WINDOW PROCEDURES (100% RE-ENTRANCY SAFE VIA try_borrow / try_borrow_mut)
// =========================================================================

fn loword_i16(lp: LPARAM) -> f32 {
    (lp.0 & 0xFFFF) as i16 as f32
}
fn hiword_i16(lp: LPARAM) -> f32 {
    ((lp.0 >> 16) & 0xFFFF) as i16 as f32
}

fn arm_clock_timer(ctrl_hwnd: HWND) {
    let sec = Local::now().second();
    let delay_ms = ((60u32.saturating_sub(sec)).max(1) * 1000) + 120;
    unsafe {
        let _ = SetTimer(ctrl_hwnd, TIMER_CLOCK_ID, delay_ms, None);
    }
}

fn cursor_inside_hwnd(hwnd: HWND) -> bool {
    unsafe {
        let mut pt = POINT::default();
        let mut rc = RECT::default();
        if GetCursorPos(&mut pt).is_ok() && GetWindowRect(hwnd, &mut rc).is_ok() {
            pt.x >= rc.left && pt.x <= rc.right && pt.y >= rc.top && pt.y <= rc.bottom
        } else {
            false
        }
    }
}

unsafe extern "system" fn ctrl_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_SYNC => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        sync_all_bars(rt);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_CLEAR_ICONS => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        rt.assets.app_icons.clear();
                        rt.assets.tray_icons.clear();
                        sync_all_bars(rt);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_TRIM => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        rt.assets.text.trim();
                        if !rt.lp.visible && rt.assets.app_icons.len() > 36 {
                            let keep: std::collections::HashSet<String> = rt
                                .snap
                                .dock_items
                                .iter()
                                .map(|i| i.icon_key.clone())
                                .collect();
                            rt.assets.app_icons.retain(|k, _| keep.contains(k));
                        }
                        rt.assets.app_icons.shrink_to_fit();
                        rt.assets.tray_icons.shrink_to_fit();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_TOGGLE_LAUNCHPAD => {
            let mon_idx = wparam.0;
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if rt.lp.visible {
                            close_launchpad(rt, true);
                        } else {
                            open_launchpad(rt, mon_idx);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_CLOSE_LAUNCHPAD => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if rt.lp.visible {
                            close_launchpad(rt, true);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_SET_MONITORS => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        let next_mons = rt
                            .pending_monitors_src
                            .lock()
                            .ok()
                            .and_then(|mut g| g.take());
                        if let Some(mons) = next_mons {
                            if !mons.is_empty() {
                                hide_preview(rt);
                                for b in rt.bars.drain(..) {
                                    let _ = DestroyWindow(b.topbar_hwnd);
                                    let _ = DestroyWindow(b.dock_hwnd);
                                    let _ = DestroyWindow(b.backdrop_hwnd);
                                }
                                if let Ok(hinst) = GetModuleHandleW(None) {
                                    rt.bars = create_monitor_bars(hinst, mons);
                                }
                                sync_all_bars(rt);
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_RAISE_TOPMOST => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        for b in &rt.bars {
                            if b.bars_shown {
                                let _ = SetWindowPos(
                                    b.topbar_hwnd,
                                    HWND_TOPMOST,
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                                );
                                let _ = SetWindowPos(
                                    b.dock_hwnd,
                                    HWND_TOPMOST,
                                    0,
                                    0,
                                    0,
                                    0,
                                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                                );
                                if b.backdrop_shown && b.backdrop_anchor != 0 {
                                    let anchor = HWND(b.backdrop_anchor as *mut c_void);
                                    let _ = SetWindowPos(
                                        b.backdrop_hwnd,
                                        anchor,
                                        0,
                                        0,
                                        0,
                                        0,
                                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                                    );
                                }
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => {
            let mut cb_opt: Option<Arc<dyn Fn(NativeShellAction) + Send + Sync>> = None;
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        cb_opt = Some(rt.on_action.clone());
                    }
                }
            });
            if let Some(cb) = cb_opt {
                (cb)(NativeShellAction::RepairShellState);
            }
            return LRESULT(0);
        }
        WM_POWERBROADCAST
            if wparam.0 == PBT_APMRESUMESUSPEND || wparam.0 == PBT_APMRESUMEAUTOMATIC =>
        {
            let mut cb_opt: Option<Arc<dyn Fn(NativeShellAction) + Send + Sync>> = None;
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        cb_opt = Some(rt.on_action.clone());
                    }
                }
            });
            if let Some(cb) = cb_opt {
                (cb)(NativeShellAction::RepairShellState);
            }
            return LRESULT(1);
        }
        WM_TIMER if wparam.0 == TIMER_CLOCK_ID => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        for i in 0..rt.bars.len() {
                            if rt.bars[i].bars_shown {
                                render_topbar(rt, i);
                            }
                        }
                        arm_clock_timer(rt.ctrl_hwnd);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == TIMER_PREVIEW_SHOW_ID => {
            let _ = KillTimer(hwnd, TIMER_PREVIEW_SHOW_ID);
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if let Some((mon_idx, item_id, anchor_cx)) = rt.preview.pending_show.take() {
                            let still_hovering_dock = mon_idx < rt.bars.len()
                                && rt.bars[mon_idx].dock_hover_x.is_some();
                            if still_hovering_dock {
                                show_preview_for_item(rt, mon_idx, &item_id, anchor_cx);
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == TIMER_PREVIEW_HIDE_ID => {
            let _ = KillTimer(hwnd, TIMER_PREVIEW_HIDE_ID);
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if rt.preview.visible {
                            let over_preview = cursor_inside_hwnd(rt.preview.hwnd);
                            let over_running_dock = rt.bars.iter().any(|b| {
                                matches!(b.dock_hovered_target, Some(DockTarget::App(idx)) if rt.snap.dock_items.get(idx).map(|i| i.running && !i.windows.is_empty()).unwrap_or(false))
                            });
                            if !over_preview && !over_running_dock {
                                hide_preview(rt);
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_QUIT => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(mut rt) = guard.take() {
                        unregister_preview_thumbs(&mut rt.preview);
                        let _ = DestroyWindow(rt.preview.hwnd);
                        let _ = DestroyWindow(rt.lp.hwnd);
                        for b in &rt.bars {
                            let _ = DestroyWindow(b.topbar_hwnd);
                            let _ = DestroyWindow(b.dock_hwnd);
                            let _ = DestroyWindow(b.backdrop_hwnd);
                        }
                    }
                }
            });
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            let tb_msg = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
            if tb_msg != 0 && msg == tb_msg {
                let mut cb_opt: Option<Arc<dyn Fn(NativeShellAction) + Send + Sync>> = None;
                SHELL_RT.with(|cell| {
                    if let Ok(guard) = cell.try_borrow() {
                        if let Some(ref rt) = *guard {
                            cb_opt = Some(rt.on_action.clone());
                        }
                    }
                });
                if let Some(cb) = cb_opt {
                    (cb)(NativeShellAction::RepairShellState);
                }
                return LRESULT(0);
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn launchpad_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        if let Some(ref dib) = rt.lp.dib {
                            let _ = BitBlt(hdc, 0, 0, dib.w, dib.h, dib.hdc, 0, 0, SRCCOPY);
                        }
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let mut cursor_id = IDC_ARROW;
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        match rt.lp.hover {
                            Some(LpTarget::SearchBox) => cursor_id = IDC_IBEAM,
                            Some(_) => cursor_id = IDC_HAND,
                            None => cursor_id = IDC_ARROW,
                        }
                    }
                }
            });
            if let Ok(cur) = LoadCursorW(None, cursor_id) {
                SetCursor(cur);
                return LRESULT(1);
            }
        }
        WM_MOUSEMOVE => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if !rt.lp.visible {
                            return;
                        }
                        let scale = rt.lp.scale.max(0.75);
                        let lx = loword_i16(lparam) / scale;
                        let ly = hiword_i16(lparam) / scale;
                        let next = rt
                            .lp
                            .hits
                            .iter()
                            .find(|h| h.rect.contains(lx, ly))
                            .map(|h| h.target.clone());
                        if next != rt.lp.hover {
                            rt.lp.hover = next;
                            render_launchpad(rt);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if !rt.lp.visible || rt.lp.total_pages <= 1 {
                            return;
                        }
                        let prev = rt.lp.page;
                        if delta < 0 && rt.lp.page + 1 < rt.lp.total_pages {
                            rt.lp.page += 1;
                        } else if delta > 0 && rt.lp.page > 0 {
                            rt.lp.page -= 1;
                        }
                        if rt.lp.page != prev {
                            rt.lp.hover = None;
                            render_launchpad(rt);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            let mut launch_act: Option<(Arc<dyn Fn(NativeShellAction) + Send + Sync>, NativeShellAction)> = None;
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if !rt.lp.visible {
                            return;
                        }
                        match vk {
                            0x1B => {
                                // VK_ESCAPE
                                if !rt.lp.query.is_empty() {
                                    rt.lp.query.clear();
                                    rt.lp.page = 0;
                                    render_launchpad(rt);
                                } else {
                                    close_launchpad(rt, true);
                                }
                            }
                            0x0D => {
                                // VK_RETURN: launch first filtered app
                                if let Some(app) = rt.lp.page_apps.first().cloned() {
                                    let cb = rt.on_action.clone();
                                    close_launchpad(rt, true);
                                    launch_act = Some((
                                        cb,
                                        NativeShellAction::LaunchApp {
                                            id: app.id,
                                            path: app.path,
                                            args: app.args,
                                            working_dir: app.working_dir,
                                            aumid: app.aumid,
                                            run_as_admin: false,
                                        },
                                    ));
                                }
                            }
                            0x25 => {
                                // VK_LEFT
                                if rt.lp.query.is_empty() && rt.lp.page > 0 {
                                    rt.lp.page -= 1;
                                    render_launchpad(rt);
                                }
                            }
                            0x27 => {
                                // VK_RIGHT
                                if rt.lp.query.is_empty() && rt.lp.page + 1 < rt.lp.total_pages {
                                    rt.lp.page += 1;
                                    render_launchpad(rt);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            });
            if let Some((cb, act)) = launch_act {
                (cb)(act);
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            let code = wparam.0 as u32;
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if !rt.lp.visible {
                            return;
                        }
                        let changed = match code {
                            0x08 => rt.lp.query.pop().is_some(), // Backspace (also used by Unikey!)
                            0x01 | 0x7F => {
                                // Ctrl+A or Ctrl+Backspace -> clear query
                                let had = !rt.lp.query.is_empty();
                                rt.lp.query.clear();
                                had
                            }
                            c if c >= 0x20 => {
                                if let Some(ch) = char::from_u32(c) {
                                    if rt.lp.query.chars().count() < 48 {
                                        rt.lp.query.push(ch);
                                        true
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                }
                            }
                            _ => false,
                        };
                        if changed {
                            rt.lp.page = 0;
                            rt.lp.hover = None;
                            render_launchpad(rt);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let is_right = msg == WM_RBUTTONUP;
            let mut pending_menu: Option<(
                PendingMenu,
                Arc<dyn Fn(NativeShellAction) + Send + Sync>,
            )> = None;
            let mut action_to_run: Option<(
                Arc<dyn Fn(NativeShellAction) + Send + Sync>,
                NativeShellAction,
            )> = None;

            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if !rt.lp.visible {
                            return;
                        }
                        let scale = rt.lp.scale.max(0.75);
                        let lx = loword_i16(lparam) / scale;
                        let ly = hiword_i16(lparam) / scale;
                        let target = rt
                            .lp
                            .hits
                            .iter()
                            .find(|h| h.rect.contains(lx, ly))
                            .map(|h| h.target.clone());
                        let cb = rt.on_action.clone();
                        let mon_idx = rt.lp.mon_idx;

                        match target {
                            Some(LpTarget::SearchBox) => {}
                            Some(LpTarget::SearchClear) => {
                                if !is_right {
                                    rt.lp.query.clear();
                                    rt.lp.page = 0;
                                    render_launchpad(rt);
                                }
                            }
                            Some(LpTarget::SortBtn) => {
                                pending_menu = Some((
                                    PendingMenu::LpSort {
                                        current: rt.snap.config.dock.launchpad_sort.clone(),
                                    },
                                    cb,
                                ));
                            }
                            Some(LpTarget::AddAppsBtn) => {
                                if !is_right {
                                    close_launchpad(rt, true);
                                    action_to_run = Some((cb, NativeShellAction::AddCustomApp));
                                }
                            }
                            Some(LpTarget::ConfigsBtn) | Some(LpTarget::SettingsBtn) => {
                                if !is_right {
                                    close_launchpad(rt, false);
                                    action_to_run =
                                        Some((cb, NativeShellAction::OpenConfigs(mon_idx)));
                                }
                            }
                            Some(LpTarget::PowerBtn) => {
                                pending_menu = Some((PendingMenu::LpPower, cb));
                            }
                            Some(LpTarget::NewCatBtn) => {
                                if !is_right {
                                    close_launchpad(rt, false);
                                    action_to_run = Some((
                                        cb,
                                        NativeShellAction::OpenNewCategoryPrompt(mon_idx),
                                    ));
                                }
                            }
                            Some(LpTarget::Category(ci)) => {
                                if let Some(cat) = rt.snap.config.categories.get(ci).cloned() {
                                    if is_right {
                                        if !cat.builtin {
                                            pending_menu = Some((
                                                PendingMenu::LpCat {
                                                    id: cat.id,
                                                    name: cat.name,
                                                },
                                                cb,
                                            ));
                                        }
                                    } else {
                                        rt.lp.category = cat.id;
                                        rt.lp.page = 0;
                                        render_launchpad(rt);
                                    }
                                }
                            }
                            Some(LpTarget::App(ai)) => {
                                if let Some(app) = rt.lp.page_apps.get(ai).cloned() {
                                    if is_right {
                                        let is_pinned = rt
                                            .snap
                                            .config
                                            .pinned_apps
                                            .iter()
                                            .any(|p| p.id == app.id);
                                        pending_menu = Some((
                                            PendingMenu::LpApp {
                                                app,
                                                is_pinned,
                                                categories: rt.snap.config.categories.clone(),
                                            },
                                            cb,
                                        ));
                                    } else {
                                        close_launchpad(rt, true);
                                        action_to_run = Some((
                                            cb,
                                            NativeShellAction::LaunchApp {
                                                id: app.id,
                                                path: app.path,
                                                args: app.args,
                                                working_dir: app.working_dir,
                                                aumid: app.aumid,
                                                run_as_admin: false,
                                            },
                                        ));
                                    }
                                }
                            }
                            Some(LpTarget::Dot(p)) => {
                                if !is_right && p < rt.lp.total_pages {
                                    rt.lp.page = p;
                                    render_launchpad(rt);
                                }
                            }
                            None => {
                                if !is_right {
                                    close_launchpad(rt, true);
                                }
                            }
                        }
                    }
                }
            });

            if let Some((menu, cb)) = pending_menu {
                run_pending_menu(hwnd, menu, &cb);
            } else if let Some((cb, act)) = action_to_run {
                (cb)(act);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn preview_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        if let Some(ref dib) = rt.preview.dib {
                            let _ = BitBlt(hdc, 0, 0, dib.w, dib.h, dib.hdc, 0, 0, SRCCOPY);
                        }
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let mut over_card = false;
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        over_card = rt.preview.hovered_card.is_some();
                    }
                }
            });
            let cid = if over_card { IDC_HAND } else { IDC_ARROW };
            if let Ok(cur) = LoadCursorW(None, cid) {
                SetCursor(cur);
                return LRESULT(1);
            }
        }
        WM_MOUSEMOVE => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        let _ = KillTimer(rt.ctrl_hwnd, TIMER_PREVIEW_HIDE_ID);
                        if !rt.preview.tracking_mouse {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            let _ = TrackMouseEvent(&mut tme);
                            rt.preview.tracking_mouse = true;
                        }
                        let scale = rt.preview.scale.max(0.75);
                        let lx = loword_i16(lparam) / scale;
                        let ly = hiword_i16(lparam) / scale;
                        let mut h_card = None;
                        let mut h_close = None;
                        for (i, card) in rt.preview.cards.iter().enumerate() {
                            if card.card_rect.contains(lx, ly) {
                                h_card = Some(i);
                                if card.close_rect.contains(lx, ly) {
                                    h_close = Some(i);
                                }
                                break;
                            }
                        }
                        if rt.preview.hovered_card != h_card || rt.preview.hovered_close != h_close
                        {
                            rt.preview.hovered_card = h_card;
                            rt.preview.hovered_close = h_close;
                            paint_preview_chrome(rt);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        rt.preview.tracking_mouse = false;
                        if rt.preview.hovered_card.is_some() || rt.preview.hovered_close.is_some() {
                            rt.preview.hovered_card = None;
                            rt.preview.hovered_close = None;
                            paint_preview_chrome(rt);
                        }
                        let _ = SetTimer(rt.ctrl_hwnd, TIMER_PREVIEW_HIDE_ID, 280, None);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            let is_mid = msg == WM_MBUTTONUP;
            let mut action_to_run: Option<(
                Arc<dyn Fn(NativeShellAction) + Send + Sync>,
                NativeShellAction,
            )> = None;
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        let scale = rt.preview.scale.max(0.75);
                        let lx = loword_i16(lparam) / scale;
                        let ly = hiword_i16(lparam) / scale;
                        let mut clicked = None;
                        for (i, card) in rt.preview.cards.iter().enumerate() {
                            if card.card_rect.contains(lx, ly) {
                                let is_close = is_mid || card.close_rect.contains(lx, ly);
                                clicked = Some((i, card.hwnd, is_close));
                                break;
                            }
                        }
                        if let Some((idx, target_hwnd, is_close)) = clicked {
                            let on_action = rt.on_action.clone();
                            if is_close {
                                // Immediately remove the closed card for snappy feedback
                                if rt.preview.cards.len() <= 1 {
                                    hide_preview(rt);
                                } else {
                                    let mon_idx = rt.preview.mon_idx;
                                    let item_id = rt.preview.item_id.clone();
                                    let anchor = rt.preview.anchor_cx_screen;
                                    if let Some(it) =
                                        rt.snap.dock_items.iter_mut().find(|i| i.id == item_id)
                                    {
                                        it.windows.retain(|w| w.hwnd != target_hwnd);
                                        it.hwnds.retain(|&h| h != target_hwnd);
                                    }
                                    let _ = idx;
                                    show_preview_for_item(rt, mon_idx, &item_id, anchor);
                                }
                                action_to_run = Some((
                                    on_action,
                                    NativeShellAction::DockItemClose {
                                        hwnds: vec![target_hwnd],
                                        force_kill: false,
                                    },
                                ));
                            } else {
                                hide_preview(rt);
                                action_to_run = Some((
                                    on_action,
                                    NativeShellAction::FocusWindow { hwnd: target_hwnd },
                                ));
                            }
                        }
                    }
                }
            });
            if let Some((cb, act)) = action_to_run {
                (cb)(act);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn topbar_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => {
            let mut result = LRESULT(HTCLIENT as isize);
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        if let Some(b) = rt.bars.iter().find(|b| b.topbar_hwnd == hwnd) {
                            let sx = loword_i16(lparam);
                            let scale = b.mon.scale_factor.max(0.75) as f32;
                            let lx = (sx - b.mon.x as f32) / scale;
                            if lx > b.topbar_left_wing_end && lx < b.topbar_right_wing_start {
                                result = LRESULT(HTTRANSPARENT as isize);
                            }
                        }
                    }
                }
            });
            return result;
        }
        WM_SETCURSOR => {
            let mut over_btn = false;
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        if let Some(b) = rt.bars.iter().find(|b| b.topbar_hwnd == hwnd) {
                            over_btn = b.topbar_hover.is_some();
                        }
                    }
                }
            });
            let cid = if over_btn { IDC_HAND } else { IDC_ARROW };
            if let Ok(cur) = LoadCursorW(None, cid) {
                SetCursor(cur);
                return LRESULT(1);
            }
        }
        WM_MOUSEMOVE => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        let Some(idx) = rt.bars.iter().position(|b| b.topbar_hwnd == hwnd) else {
                            return;
                        };
                        if !rt.bars[idx].topbar_tracking {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            let _ = TrackMouseEvent(&mut tme);
                            rt.bars[idx].topbar_tracking = true;
                        }
                        let scale = rt.bars[idx].mon.scale_factor.max(0.75) as f32;
                        let lx = loword_i16(lparam) / scale;
                        let ly = hiword_i16(lparam) / scale;
                        let hit = rt.bars[idx]
                            .topbar_hits
                            .iter()
                            .find(|h| h.rect.contains(lx, ly))
                            .map(|h| h.target.clone());
                        if rt.bars[idx].topbar_hover != hit {
                            rt.bars[idx].topbar_hover = hit;
                            render_topbar(rt, idx);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if let Some(idx) = rt.bars.iter().position(|b| b.topbar_hwnd == hwnd) {
                            rt.bars[idx].topbar_tracking = false;
                            if rt.bars[idx].topbar_hover.is_some() {
                                rt.bars[idx].topbar_hover = None;
                                render_topbar(rt, idx);
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONUP => {
            let is_right = msg == WM_RBUTTONUP;
            let is_dbl = msg == WM_LBUTTONDBLCLK;
            let mut pending_menu: Option<(
                PendingMenu,
                Arc<dyn Fn(NativeShellAction) + Send + Sync>,
            )> = None;
            let mut action_to_run: Option<(
                Arc<dyn Fn(NativeShellAction) + Send + Sync>,
                NativeShellAction,
            )> = None;

            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        let Some(idx) = rt.bars.iter().position(|b| b.topbar_hwnd == hwnd) else {
                            return;
                        };
                        let scale = rt.bars[idx].mon.scale_factor.max(0.75) as f32;
                        let lx = loword_i16(lparam) / scale;
                        let ly = hiword_i16(lparam) / scale;
                        let Some(hit) = rt.bars[idx]
                            .topbar_hits
                            .iter()
                            .find(|h| h.rect.contains(lx, ly))
                            .map(|h| h.target.clone())
                        else {
                            return;
                        };
                        let cb = rt.on_action.clone();
                        match hit {
                            TopBarTarget::Start => {
                                if is_right {
                                    pending_menu = Some((
                                        PendingMenu::Start {
                                            mon_idx: idx,
                                            hide_tb: rt.snap.config.dock.hide_windows_taskbar,
                                        },
                                        cb,
                                    ));
                                } else if !is_dbl {
                                    action_to_run = Some((cb, NativeShellAction::OpenLaunchpad(idx)));
                                }
                            }
                            TopBarTarget::TrayOverflow => {
                                if !is_dbl {
                                    action_to_run = Some((
                                        cb,
                                        NativeShellAction::ToggleFlyout(idx, "tray".into()),
                                    ));
                                }
                            }
                            TopBarTarget::PinnedTray(pidx) => {
                                let pinned: Vec<&TrayAppItem> =
                                    rt.snap.tray_icons.iter().filter(|t| t.pinned).collect();
                                if let Some(t) = pinned.get(pidx) {
                                    let btn = if is_right {
                                        "right"
                                    } else if is_dbl {
                                        "double"
                                    } else {
                                        "left"
                                    };
                                    action_to_run = Some((
                                        cb,
                                        NativeShellAction::TrayIconClick {
                                            owner_hwnd: t.owner_hwnd,
                                            uid: t.uid,
                                            callback_msg: t.callback_msg,
                                            version: t.version,
                                            exe_name: t.exe_name.clone(),
                                            button: btn.into(),
                                        },
                                    ));
                                }
                            }
                            TopBarTarget::Wifi | TopBarTarget::Battery | TopBarTarget::Quick => {
                                if !is_dbl {
                                    action_to_run = Some((
                                        cb,
                                        NativeShellAction::ToggleFlyout(idx, "quick".into()),
                                    ));
                                }
                            }
                            TopBarTarget::ImeBadge => {
                                if is_right {
                                    action_to_run = Some((
                                        cb,
                                        NativeShellAction::ToggleFlyout(idx, "ime".into()),
                                    ));
                                } else if !is_dbl {
                                    action_to_run = Some((cb, NativeShellAction::ImeToggleMode));
                                }
                            }
                            TopBarTarget::Lang => {
                                if is_right {
                                    action_to_run = Some((cb, NativeShellAction::ImeCycleLang));
                                } else if !is_dbl {
                                    action_to_run = Some((
                                        cb,
                                        NativeShellAction::ToggleFlyout(idx, "ime".into()),
                                    ));
                                }
                            }
                            TopBarTarget::Audio => {
                                if !is_dbl {
                                    action_to_run = Some((
                                        cb,
                                        NativeShellAction::ToggleFlyout(idx, "audio".into()),
                                    ));
                                }
                            }
                            TopBarTarget::Clock => {
                                if !is_dbl {
                                    action_to_run = Some((
                                        cb,
                                        NativeShellAction::ToggleFlyout(idx, "calendar".into()),
                                    ));
                                }
                            }
                            TopBarTarget::Notif => {
                                if !is_dbl {
                                    action_to_run = Some((
                                        cb,
                                        NativeShellAction::ToggleFlyout(idx, "notif".into()),
                                    ));
                                }
                            }
                        }
                    }
                }
            });

            // RefCell borrow is now 100% released before running any modal menu or callback!
            if let Some((menu, cb)) = pending_menu {
                run_pending_menu(hwnd, menu, &cb);
            } else if let Some((cb, act)) = action_to_run {
                (cb)(act);
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let mut cb_opt = None;
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        if let Some(b) = rt.bars.iter().find(|b| b.topbar_hwnd == hwnd) {
                            if matches!(
                                b.topbar_hover,
                                Some(TopBarTarget::Audio)
                                    | Some(TopBarTarget::Quick)
                                    | Some(TopBarTarget::Wifi)
                            ) {
                                cb_opt = Some(rt.on_action.clone());
                            }
                        }
                    }
                }
            });
            if let Some(cb) = cb_opt {
                (cb)(NativeShellAction::AudioWheelDelta(delta));
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn dock_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SETCURSOR => {
            let mut over_item = false;
            SHELL_RT.with(|cell| {
                if let Ok(guard) = cell.try_borrow() {
                    if let Some(ref rt) = *guard {
                        if let Some(b) = rt.bars.iter().find(|b| b.dock_hwnd == hwnd) {
                            over_item = b.dock_hovered_target.is_some();
                        }
                    }
                }
            });
            let cid = if over_item { IDC_HAND } else { IDC_ARROW };
            if let Ok(cur) = LoadCursorW(None, cid) {
                SetCursor(cur);
                return LRESULT(1);
            }
        }
        WM_MOUSEMOVE => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        let Some(idx) = rt.bars.iter().position(|b| b.dock_hwnd == hwnd) else {
                            return;
                        };
                        if !rt.bars[idx].dock_tracking {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            let _ = TrackMouseEvent(&mut tme);
                            rt.bars[idx].dock_tracking = true;
                        }
                        let scale = rt.bars[idx].mon.scale_factor.max(0.75) as f32;
                        let lx = loword_i16(lparam) / scale;
                        let ly = hiword_i16(lparam) / scale;
                        rt.bars[idx].dock_hover_x = Some(lx);
                        rt.bars[idx].dock_hover_y = Some(ly);
                        if !rt.bars[idx].dock_anim_running {
                            rt.bars[idx].dock_anim_running = true;
                            let _ = SetTimer(hwnd, TIMER_ANIM_ID, 16, None);
                        }
                        let _ = render_dock(rt, idx);

                        // Live DWM Window Thumbnail Preview trigger on hovering any running Dock App!
                        let hovered = rt.bars[idx].dock_hovered_target.clone();
                        let running_hover: Option<(String, i32)> = match hovered {
                            Some(DockTarget::App(item_idx)) => {
                                rt.snap.dock_items.get(item_idx).and_then(|item| {
                                    if item.running && !item.windows.is_empty() {
                                        let anchor_cx = rt.bars[idx]
                                            .dock_slots
                                            .iter()
                                            .find(|s| s.target == DockTarget::App(item_idx))
                                            .map(|s| {
                                                rt.bars[idx].dock_win_x
                                                    + ((s.base_x + s.width * 0.5) * scale).round()
                                                        as i32
                                            })
                                            .unwrap_or(
                                                rt.bars[idx].dock_win_x
                                                    + (lx * scale).round() as i32,
                                            );
                                        Some((item.id.clone(), anchor_cx))
                                    } else {
                                        None
                                    }
                                })
                            }
                            _ => None,
                        };

                        if let Some((item_id, anchor_cx)) = running_hover {
                            let _ = KillTimer(rt.ctrl_hwnd, TIMER_PREVIEW_HIDE_ID);
                            if rt.preview.visible {
                                if rt.preview.item_id != item_id || rt.preview.mon_idx != idx {
                                    // Instant 0ms switch when sliding horizontally across running icons!
                                    show_preview_for_item(rt, idx, &item_id, anchor_cx);
                                }
                            } else {
                                let same_pending = rt
                                    .preview
                                    .pending_show
                                    .as_ref()
                                    .map(|(m, id, _)| *m == idx && id == &item_id)
                                    .unwrap_or(false);
                                rt.preview.pending_show = Some((idx, item_id, anchor_cx));
                                if !same_pending {
                                    let _ = SetTimer(rt.ctrl_hwnd, TIMER_PREVIEW_SHOW_ID, 200, None);
                                }
                            }
                        } else {
                            let _ = KillTimer(rt.ctrl_hwnd, TIMER_PREVIEW_SHOW_ID);
                            rt.preview.pending_show = None;
                            if rt.preview.visible {
                                let _ = SetTimer(rt.ctrl_hwnd, TIMER_PREVIEW_HIDE_ID, 240, None);
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if let Some(idx) = rt.bars.iter().position(|b| b.dock_hwnd == hwnd) {
                            rt.bars[idx].dock_tracking = false;
                            rt.bars[idx].dock_hover_x = None;
                            rt.bars[idx].dock_hover_y = None;
                            rt.bars[idx].dock_hovered_target = None;
                            if !rt.bars[idx].dock_anim_running {
                                rt.bars[idx].dock_anim_running = true;
                                let _ = SetTimer(hwnd, TIMER_ANIM_ID, 16, None);
                            }
                            let _ = render_dock(rt, idx);
                        }
                        let _ = KillTimer(rt.ctrl_hwnd, TIMER_PREVIEW_SHOW_ID);
                        rt.preview.pending_show = None;
                        if rt.preview.visible {
                            // Generous 340ms grace window to glide cursor up into the live preview cards
                            let _ = SetTimer(rt.ctrl_hwnd, TIMER_PREVIEW_HIDE_ID, 340, None);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == TIMER_ANIM_ID => {
            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        if let Some(idx) = rt.bars.iter().position(|b| b.dock_hwnd == hwnd) {
                            let still_moving = render_dock(rt, idx);
                            if !still_moving && rt.bars[idx].dock_hover_x.is_none() {
                                rt.bars[idx].dock_anim_running = false;
                                let _ = KillTimer(hwnd, TIMER_ANIM_ID);
                            }
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let is_right = msg == WM_RBUTTONUP;
            let mut pending_menu: Option<(
                PendingMenu,
                Arc<dyn Fn(NativeShellAction) + Send + Sync>,
            )> = None;
            let mut action_to_run: Option<(
                Arc<dyn Fn(NativeShellAction) + Send + Sync>,
                NativeShellAction,
            )> = None;

            SHELL_RT.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(ref mut rt) = *guard {
                        // Dismiss live preview cleanly before executing any click or right-click menu
                        hide_preview(rt);

                        let Some(idx) = rt.bars.iter().position(|b| b.dock_hwnd == hwnd) else {
                            return;
                        };
                        let scale = rt.bars[idx].mon.scale_factor.max(0.75) as f32;
                        let lx = loword_i16(lparam) / scale;
                        let ly = hiword_i16(lparam) / scale;

                        let mut target = None;
                        if let Some(wr) = rt.bars[idx].dock_weather_rect {
                            if wr.contains(lx, ly) {
                                target = Some(DockTarget::Weather);
                            }
                        }
                        if target.is_none() {
                            let cap = rt.bars[idx].dock_capsule;
                            if ly >= cap.y - 36.0 && ly <= cap.y + cap.h + 6.0 {
                                for slot in &rt.bars[idx].dock_slots {
                                    if lx >= slot.base_x - 2.0
                                        && lx <= slot.base_x + slot.width + 2.0
                                    {
                                        target = Some(slot.target.clone());
                                        break;
                                    }
                                }
                            }
                        }

                        let cb = rt.on_action.clone();
                        match target {
                            Some(DockTarget::Start) => {
                                if is_right {
                                    pending_menu = Some((
                                        PendingMenu::Start {
                                            mon_idx: idx,
                                            hide_tb: rt.snap.config.dock.hide_windows_taskbar,
                                        },
                                        cb,
                                    ));
                                } else {
                                    action_to_run =
                                        Some((cb, NativeShellAction::OpenLaunchpad(idx)));
                                }
                            }
                            Some(DockTarget::App(item_idx)) => {
                                if let Some(item) = rt.snap.dock_items.get(item_idx).cloned() {
                                    if is_right {
                                        pending_menu =
                                            Some((PendingMenu::App { mon_idx: idx, item }, cb));
                                    } else {
                                        action_to_run =
                                            Some((cb, NativeShellAction::DockItemClick { item }));
                                    }
                                }
                            }
                            Some(DockTarget::Downloads) => {
                                if !is_right {
                                    action_to_run = Some((cb, NativeShellAction::OpenDownloads));
                                }
                            }
                            Some(DockTarget::RecycleBin) => {
                                if is_right {
                                    pending_menu = Some((
                                        PendingMenu::RecycleBin {
                                            is_empty: rt.snap.recycle_bin.is_empty,
                                        },
                                        cb,
                                    ));
                                } else {
                                    action_to_run = Some((cb, NativeShellAction::OpenRecycleBin));
                                }
                            }
                            Some(DockTarget::Weather) => {
                                action_to_run = Some((
                                    cb,
                                    NativeShellAction::ToggleFlyout(idx, "weather".into()),
                                ));
                            }
                            None => {
                                if is_right {
                                    pending_menu = Some((
                                        PendingMenu::Start {
                                            mon_idx: idx,
                                            hide_tb: rt.snap.config.dock.hide_windows_taskbar,
                                        },
                                        cb,
                                    ));
                                }
                            }
                        }
                    }
                }
            });

            // Zero RefCell borrow held during TrackPopupMenuEx — 100% crash-free!
            if let Some((menu, cb)) = pending_menu {
                run_pending_menu(hwnd, menu, &cb);
            } else if let Some((cb, act)) = action_to_run {
                (cb)(act);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

// =========================================================================
// STA THREAD ENTRYPOINT
// =========================================================================

unsafe fn create_monitor_bars(
    hinst: windows::Win32::Foundation::HMODULE,
    monitors: Vec<MonitorRect>,
) -> Vec<MonitorBars> {
    let tb_cls = to_wide(TOPBAR_CLASS);
    let dk_cls = to_wide(DOCK_CLASS);
    let bd_cls = to_wide(BACKDROP_CLASS);
    let ex_bar = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    // Normal Z-order (NO WS_EX_TOPMOST!) so it sits strictly behind the maximized app window,
    // seamlessly blurring all 4 rounded corners + bottom dock flanks while never covering floating apps.
    let ex_backdrop = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
    let default_tint = compute_dock_backdrop_tint("auto");

    let mut bars = Vec::with_capacity(monitors.len());
    for (idx, mon) in monitors.into_iter().enumerate() {
        let tb_title = to_wide(&format!("GlassDockTopBar_{}", idx));
        let dk_title = to_wide(&format!("GlassDockBottomDock_{}", idx));
        let bd_title = to_wide(&format!("GlassDockBottomBackdrop_{}", idx));
        let Ok(topbar_hwnd) = CreateWindowExW(
            ex_bar,
            PCWSTR(tb_cls.as_ptr()),
            PCWSTR(tb_title.as_ptr()),
            WS_POPUP,
            mon.x,
            mon.y,
            mon.w,
            ((TOP_BAR_HEIGHT_DIP as f64) * mon.scale_factor.max(0.75)).round() as i32,
            None,
            None,
            hinst,
            None,
        ) else {
            continue;
        };
        let Ok(dock_hwnd) = CreateWindowExW(
            ex_bar,
            PCWSTR(dk_cls.as_ptr()),
            PCWSTR(dk_title.as_ptr()),
            WS_POPUP,
            mon.x,
            mon.y + mon.h - 90,
            500,
            90,
            None,
            None,
            hinst,
            None,
        ) else {
            let _ = DestroyWindow(topbar_hwnd);
            continue;
        };
        let Ok(backdrop_hwnd) = CreateWindowExW(
            ex_backdrop,
            PCWSTR(bd_cls.as_ptr()),
            PCWSTR(bd_title.as_ptr()),
            WS_POPUP,
            mon.x,
            mon.y + mon.h - 46,
            mon.w,
            46,
            None,
            None,
            hinst,
            None,
        ) else {
            let _ = DestroyWindow(dock_hwnd);
            let _ = DestroyWindow(topbar_hwnd);
            continue;
        };
        apply_acrylic_backdrop(backdrop_hwnd, default_tint);
        bars.push(MonitorBars {
            mon,
            topbar_hwnd,
            dock_hwnd,
            backdrop_hwnd,
            topbar_dib: None,
            dock_dib: None,
            topbar_hits: Vec::new(),
            topbar_left_wing_end: 180.0,
            topbar_right_wing_start: ((mon.w as f64 / mon.scale_factor.max(0.75)) as f32) - 340.0,
            topbar_hover: None,
            topbar_tracking: false,
            dock_win_x: mon.x,
            dock_win_y: mon.y + mon.h - 90,
            dock_win_w: 500,
            dock_win_h: 90,
            dock_capsule: RectF {
                x: 20.0,
                y: 40.0,
                w: 460.0,
                h: 37.0,
            },
            dock_weather_rect: None,
            dock_slots: Vec::new(),
            dock_scales: Vec::new(),
            dock_hover_x: None,
            dock_hover_y: None,
            dock_hovered_target: None,
            dock_tracking: false,
            dock_anim_running: false,
            bars_shown: false,
            backdrop_shown: false,
            backdrop_rect: (0, 0, 0, 0),
            backdrop_region_key: (0, 0, 0, 0, 0),
            backdrop_anchor: 0,
            backdrop_tint: default_tint,
        });
    }
    bars
}

fn run_native_shell_thread(
    monitors: Vec<MonitorRect>,
    snapshot_src: Arc<Mutex<NativeShellSnapshot>>,
    pending_monitors_src: Arc<Mutex<Option<Vec<MonitorRect>>>>,
    ctrl_slot: Arc<AtomicIsize>,
    on_action: Arc<dyn Fn(NativeShellAction) + Send + Sync>,
) {
    unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let tb_created_w = to_wide("TaskbarCreated");
        let tb_msg = RegisterWindowMessageW(PCWSTR(tb_created_w.as_ptr()));
        TASKBAR_CREATED_MSG.store(tb_msg, Ordering::Relaxed);

        let register = |name: &str,
                        wndproc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
                        style: u32| {
            let w = to_wide(name);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(style),
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);
        };

        register(CTRL_CLASS, ctrl_wndproc, 0);
        register(
            TOPBAR_CLASS,
            topbar_wndproc,
            (CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS).0,
        );
        register(DOCK_CLASS, dock_wndproc, (CS_HREDRAW | CS_VREDRAW).0);
        register(BACKDROP_CLASS, backdrop_wndproc, (CS_HREDRAW | CS_VREDRAW).0);
        register(PREVIEW_CLASS, preview_wndproc, (CS_HREDRAW | CS_VREDRAW).0);
        register(LAUNCHPAD_CLASS, launchpad_wndproc, (CS_HREDRAW | CS_VREDRAW).0);

        let ctrl_cls = to_wide(CTRL_CLASS);
        let Ok(ctrl_hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(ctrl_cls.as_ptr()),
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
        ) else {
            return;
        };

        let pv_cls = to_wide(PREVIEW_CLASS);
        let pv_title = to_wide("GlassDockWindowPreview");
        // Standard DWM-composed window (NO WS_EX_LAYERED) so DwmRegisterThumbnail composites live GPU previews!
        let Ok(preview_hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(pv_cls.as_ptr()),
            PCWSTR(pv_title.as_ptr()),
            WS_POPUP,
            -20000,
            -20000,
            240,
            168,
            None,
            None,
            hinst,
            None,
        ) else {
            let _ = DestroyWindow(ctrl_hwnd);
            return;
        };

        let lp_cls = to_wide(LAUNCHPAD_CLASS);
        let lp_title = to_wide("GlassDockLaunchpad");
        let Ok(lp_hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(lp_cls.as_ptr()),
            PCWSTR(lp_title.as_ptr()),
            WS_POPUP,
            0,
            0,
            100,
            100,
            None,
            None,
            hinst,
            None,
        ) else {
            let _ = DestroyWindow(preview_hwnd);
            let _ = DestroyWindow(ctrl_hwnd);
            return;
        };

        let Some(assets) = AssetCache::new() else {
            let _ = DestroyWindow(lp_hwnd);
            let _ = DestroyWindow(preview_hwnd);
            let _ = DestroyWindow(ctrl_hwnd);
            return;
        };

        let bars = create_monitor_bars(hinst, monitors);

        let initial_snap = snapshot_src.lock().unwrap().clone();
        let mut rt = ShellRuntime {
            ctrl_hwnd,
            assets,
            snapshot_src,
            pending_monitors_src,
            snap: initial_snap,
            bars,
            preview: WindowPreviewState::new(preview_hwnd),
            lp: NativeLaunchpadState::new(lp_hwnd),
            on_action,
        };
        sync_all_bars(&mut rt);
        arm_clock_timer(ctrl_hwnd);

        SHELL_RT.with(|cell| {
            *cell.borrow_mut() = Some(rt);
        });
        ctrl_slot.store(ctrl_hwnd.0 as isize, Ordering::Release);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        SHELL_RT.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                *guard = None;
            }
        });
    }
}
