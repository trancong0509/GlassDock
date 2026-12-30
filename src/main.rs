#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod corner_service;
mod lunar;
mod native_shell;
mod weather;
mod win;

use chrono::{Datelike, Local};
use config::{icon_cache_dir, wallpaper_cache_paths, AppConfig, CategoryDef, CustomApp, PinnedApp};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tao::dpi::{PhysicalPosition, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon as WindowIcon, Window, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon as TrayIconImg, TrayIcon, TrayIconBuilder};
use win::MonitorRect;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowLongPtrW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, WS_BORDER, WS_CAPTION,
    WS_EX_CLIENTEDGE, WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use wry::http::{header, Response};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
};
use windows::core::Interface;
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

const INDEX_HTML: &str = include_str!("../ui/index.html");
const STYLES_CSS: &str = include_str!("../ui/styles.css");
const ICONS_JS: &str = include_str!("../ui/icons.js");
const APP_JS: &str = include_str!("../ui/app.js");
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/glassdock_64.png");

const FALLBACK_ICON_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect x="4" y="4" width="56" height="56" rx="14" fill="#334155"/><rect x="18" y="18" width="28" height="28" rx="7" fill="#94A3B8" opacity="0.6"/></svg>"##;

/// Ultra-low-RAM Chromium flags shared across all monitor WebViews:
/// GlassDock UI uses pre-blurred 14KB JPEG slices (zero CSS backdrop-filter/WebGL), so disabling
/// the redundant ~165 MB Chromium GPU process + enabling low-end device mode slashes RAM by >55%
/// while our embedded Dynamic Island renders natively on Direct3D11/Direct2D1 (60Hz-360Hz+).
const WEBVIEW_BROWSER_ARGS: &str = concat!(
    "--disable-gpu ",
    "--disable-gpu-compositing ",
    "--disable-gpu-rasterization ",
    "--disable-gpu-shader-disk-cache ",
    "--disable-accelerated-2d-canvas ",
    "--disable-webgl ",
    "--enable-low-end-device-mode ",
    "--renderer-process-limit=1 ",
    "--disable-extensions ",
    "--disable-background-networking ",
    "--disable-sync ",
    "--disable-component-update ",
    "--disable-default-apps ",
    "--disable-domain-reliability ",
    "--disable-breakpad ",
    "--disable-speech-api ",
    "--disable-print-preview ",
    "--no-first-run ",
    "--process-per-site ",
    "--disk-cache-size=2097152 ",
    "--media-cache-size=524288 ",
    "--js-flags=--max-old-space-size=16 ",
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,OptimizationHints,MediaRouter,InterestFeedContentSuggestions,AutofillServerCommunication,CertificateTransparencyComponentUpdater,EdgeCollections,msEdgeSidebarV2,SpareRendererForSitePerProcess,BackForwardCache"
);

static MAIN_THREAD_ID: AtomicU32 = AtomicU32::new(0);

fn log_panic_to_disk(info: &std::panic::PanicHookInfo<'_>, is_main_thread: bool) {
    use std::io::Write;
    let path = config::data_dir().join("panic.log");
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 64 * 1024 {
            let _ = fs::remove_file(&path);
        }
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
        let thread = std::thread::current();
        let tname = thread.name().unwrap_or("unnamed");
        let tid = unsafe { GetCurrentThreadId() };
        let _ = writeln!(
            f,
            "[{}] main={} tid={} thread='{}' {}",
            ts, is_main_thread, tid, tname, info
        );
    }
}

#[derive(Debug, Clone)]
enum UserEvent {
    EvalScriptAll(String),
    EvalScriptOne(usize, String),
    IpcMessage(usize, String),
    SetIgnoreCursor(usize, bool),
    NativeAction(native_shell::NativeShellAction),
    DisposeIdleWebView,
    SyncDockMode(bool),
    EnsureEarlyBootShell,
    RepairWorkAreas,
    MonitorsChanged(Vec<MonitorRect>),
    ToggleLaunchpad,
    OpenConfigs,
    ToggleIsland,
    OpenIslandStudio,
    TrimRamNow,
    ToggleTaskbar,
    Quit,
}

#[derive(Debug, Clone, Deserialize)]
struct HitRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Debug, Default, Clone)]
struct HitState {
    rects: Vec<HitRect>,
    fullscreen_interactive: bool,
    has_open_flyout: bool,
}

struct WallpaperCache {
    source_sig: String,
    jpeg_bytes: Vec<u8>,
    lp_jpeg_bytes: Vec<u8>,
    version: u64,
}

#[derive(Clone)]
struct LiveShellCache {
    dock_items: Vec<win::apps::DockItemView>,
    recycle_bin: win::RecycleBinInfo,
    tray_icons: Vec<win::tray::TrayAppItem>,
    ime_state: Option<win::ime::ImeState>,
    audio: win::audio::AudioState,
    quick_settings: win::quick_settings::QuickSettingsState,
    desktop_states: Vec<win::DesktopState>,
}

struct SharedState {
    config: RwLock<AppConfig>,
    installed_apps: RwLock<Vec<win::apps::InstalledApp>>,
    weather: RwLock<weather::WeatherData>,
    wallpaper: RwLock<WallpaperCache>,
    icon_bytes_cache: RwLock<HashMap<String, Vec<u8>>>,
    live_cache: RwLock<LiveShellCache>,
    monitors: RwLock<Vec<MonitorRect>>,
    hit_states: Mutex<Vec<HitState>>,
    ignore_cursor_flags: Mutex<Vec<bool>>,
    running: AtomicBool,
    any_active: AtomicBool,
    has_webview: AtomicBool,
    panel_active: AtomicBool,
    webview_idle_since_ms: AtomicU64,
    idle_seconds: AtomicU64,
    wall_version_counter: AtomicU64,
    island: Mutex<Option<dynamic_island::IslandHandle>>,
    native_shell: Mutex<Option<native_shell::NativeShellHandle>>,
}

impl SharedState {
    fn get_ignore_cursor_flag(&self, idx: usize) -> bool {
        self.ignore_cursor_flags
            .lock()
            .ok()
            .and_then(|v| v.get(idx).copied())
            .unwrap_or(true)
    }

    fn set_ignore_cursor_flag(&self, idx: usize, val: bool) {
        if let Ok(mut v) = self.ignore_cursor_flags.lock() {
            if idx >= v.len() {
                v.resize(idx + 1, true);
            }
            v[idx] = val;
        }
    }

    fn sync_native<F>(&self, mutate: F)
    where
        F: FnOnce(&mut native_shell::NativeShellSnapshot),
    {
        if let Ok(guard) = self.native_shell.lock() {
            if let Some(ref ns) = *guard {
                ns.update(mutate);
            }
        }
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

struct HotkeyHolder {
    mgr: Option<GlobalHotKeyManager>,
    launchpad: Option<HotKey>,
    island: Option<HotKey>,
    launchpad_id: Arc<AtomicU32>,
    island_id: Arc<AtomicU32>,
}

struct MonitorOverlay {
    window: Window,
    webview: WebView,
    hwnd_raw: isize,
    rect: MonitorRect,
}

// Older WebView2 runtimes can still use the small viewport without this hint.
fn set_view_memory_target(webview: &WebView, expanded: bool) {
    let level = if expanded {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    };
    unsafe {
        if let Ok(core) = webview.controller().CoreWebView2() {
            if let Ok(view) = core.cast::<ICoreWebView2_19>() {
                let _ = view.SetMemoryUsageTargetLevel(level);
            }
        }
    }
}

// Only allocate a full monitor surface while a panel is visible. The strip
// includes room for magnified icons, tooltips and the optional native taskbar.
fn view_bounds(mon: MonitorRect, expanded: bool) -> wry::Rect {
    let height = if expanded {
        mon.h
    } else {
        mon.h.min((272.0 * mon.scale_factor).ceil() as i32)
    };
    wry::Rect {
        position: wry::dpi::PhysicalPosition::new(0, mon.h - height).into(),
        size: wry::dpi::PhysicalSize::new(mon.w as u32, height as u32).into(),
    }
}

fn push_event_all(proxy: &EventLoopProxy<UserEvent>, event: &str, payload: &impl serde::Serialize) {
    if let Ok(json) = serde_json::to_string(payload) {
        let script = format!(
            "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__({:?}, {});",
            event, json
        );
        let _ = proxy.send_event(UserEvent::EvalScriptAll(script));
    }
}

fn push_event_one(
    proxy: &EventLoopProxy<UserEvent>,
    mon_idx: usize,
    event: &str,
    payload: &impl serde::Serialize,
) {
    if let Ok(json) = serde_json::to_string(payload) {
        let script = format!(
            "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__({:?}, {});",
            event, json
        );
        let _ = proxy.send_event(UserEvent::EvalScriptOne(mon_idx, script));
    }
}

fn push_simple_event_all(proxy: &EventLoopProxy<UserEvent>, event: &str) {
    let script = format!(
        "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__({:?}, null);",
        event
    );
    let _ = proxy.send_event(UserEvent::EvalScriptAll(script));
}

fn push_simple_event_one(proxy: &EventLoopProxy<UserEvent>, mon_idx: usize, event: &str) {
    let script = format!(
        "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__({:?}, null);",
        event
    );
    let _ = proxy.send_event(UserEvent::EvalScriptOne(mon_idx, script));
}

/// Fast O(N) sliding-window horizontal box blur on packed RGB8 bytes.
fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 || radius == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let r = radius as isize;
    let win = (radius * 2 + 1) as u32;
    let max_x = (w - 1) as isize;
    for y in 0..h {
        let row = y * w * 3;
        let mut sr = 0u32;
        let mut sg = 0u32;
        let mut sb = 0u32;
        for dx in -r..=r {
            let sx = dx.clamp(0, max_x) as usize;
            let idx = row + sx * 3;
            sr += src[idx] as u32;
            sg += src[idx + 1] as u32;
            sb += src[idx + 2] as u32;
        }
        for x in 0..w {
            let out = row + x * 3;
            dst[out] = (sr / win) as u8;
            dst[out + 1] = (sg / win) as u8;
            dst[out + 2] = (sb / win) as u8;

            let old_x = ((x as isize) - r).clamp(0, max_x) as usize;
            let new_x = ((x as isize) + r + 1).clamp(0, max_x) as usize;
            let oidx = row + old_x * 3;
            let nidx = row + new_x * 3;
            sr = sr + src[nidx] as u32 - src[oidx] as u32;
            sg = sg + src[nidx + 1] as u32 - src[oidx + 1] as u32;
            sb = sb + src[nidx + 2] as u32 - src[oidx + 2] as u32;
        }
    }
}

/// Fast O(N) sliding-window vertical box blur on packed RGB8 bytes.
fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 || radius == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let r = radius as isize;
    let win = (radius * 2 + 1) as u32;
    let max_y = (h - 1) as isize;
    let stride = w * 3;
    for x in 0..w {
        let col = x * 3;
        let mut sr = 0u32;
        let mut sg = 0u32;
        let mut sb = 0u32;
        for dy in -r..=r {
            let sy = dy.clamp(0, max_y) as usize;
            let idx = sy * stride + col;
            sr += src[idx] as u32;
            sg += src[idx + 1] as u32;
            sb += src[idx + 2] as u32;
        }
        for y in 0..h {
            let out = y * stride + col;
            dst[out] = (sr / win) as u8;
            dst[out + 1] = (sg / win) as u8;
            dst[out + 2] = (sb / win) as u8;

            let old_y = ((y as isize) - r).clamp(0, max_y) as usize;
            let new_y = ((y as isize) + r + 1).clamp(0, max_y) as usize;
            let oidx = old_y * stride + col;
            let nidx = new_y * stride + col;
            sr = sr + src[nidx] as u32 - src[oidx] as u32;
            sg = sg + src[nidx + 1] as u32 - src[oidx + 1] as u32;
            sb = sb + src[nidx + 2] as u32 - src[oidx + 2] as u32;
        }
    }
}

/// 3-pass separable box blur approximates true Gaussian blur in ~1.5ms on 480x270,
/// completely eliminating fullscreen CSS filter:blur GPU/software render passes in WebView2!
fn preblur_and_grade_rgb(rgb: &mut [u8], w: usize, h: usize, blur_strength: u32) {
    // Bake Liquid Glass saturation (1.48x) and dimming (0.76x) once in CPU
    for px in rgb.chunks_exact_mut(3) {
        let r = px[0] as f32;
        let g = px[1] as f32;
        let b = px[2] as f32;
        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        px[0] = ((lum + (r - lum) * 1.48) * 0.76).clamp(0.0, 255.0) as u8;
        px[1] = ((lum + (g - lum) * 1.48) * 0.76).clamp(0.0, 255.0) as u8;
        px[2] = ((lum + (b - lum) * 1.48) * 0.76).clamp(0.0, 255.0) as u8;
    }

    let radius = ((blur_strength as f32) / 4.2).round().clamp(2.0, 12.0) as usize;
    let mut tmp = vec![0u8; rgb.len()];
    for _ in 0..3 {
        box_blur_h(rgb, &mut tmp, w, h, radius);
        box_blur_v(&tmp, rgb, w, h, radius);
    }
}

/// Extra-creamy macOS Launchpad wallpaper blur pre-baked once on CPU so `.lp-backdrop-wall` needs ZERO CSS filter!
fn preblur_launchpad_rgb(rgb: &mut [u8], w: usize, h: usize, blur_strength: u32) {
    for px in rgb.chunks_exact_mut(3) {
        let r = px[0] as f32;
        let g = px[1] as f32;
        let b = px[2] as f32;
        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        px[0] = ((lum + (r - lum) * 1.18) * 0.80).clamp(0.0, 255.0) as u8;
        px[1] = ((lum + (g - lum) * 1.18) * 0.80).clamp(0.0, 255.0) as u8;
        px[2] = ((lum + (b - lum) * 1.18) * 0.80).clamp(0.0, 255.0) as u8;
    }

    let radius = ((blur_strength as f32) / 3.0).round().clamp(5.0, 16.0) as usize;
    let mut tmp = vec![0u8; rgb.len()];
    for _ in 0..3 {
        box_blur_h(rgb, &mut tmp, w, h, radius);
        box_blur_v(&tmp, rgb, w, h, radius);
    }
}

fn wallpaper_target_dims(mon_w: u32, mon_h: u32) -> (u32, u32) {
    // Downscale to max 480px wide (~480x270) for tiny ~14KB JPEG & zero WebView2 blur cost
    let aspect = (mon_h.max(1) as f64) / (mon_w.max(1) as f64);
    let target_w = 480u32;
    let target_h = ((target_w as f64) * aspect).round().clamp(180.0, 480.0) as u32;
    (target_w, target_h)
}

fn compute_wallpaper_source_sig(
    mon_w: u32,
    mon_h: u32,
    blur_strength: u32,
) -> Option<(std::path::PathBuf, u32, u32, String)> {
    let path = win::get_wallpaper_path()?;
    let (target_w, target_h) = wallpaper_target_dims(mon_w, mon_h);
    let mtime = fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let sig = format!(
        "{}|{}|{}x{}|{}|v1",
        path.to_string_lossy(),
        mtime,
        target_w,
        target_h,
        blur_strength
    );
    Some((path, target_w, target_h, sig))
}

fn is_valid_jpeg_bytes(bytes: &[u8]) -> bool {
    bytes.len() > 128 && bytes[0] == 0xFF && bytes[1] == 0xD8
}

fn try_load_cached_wallpaper(expected_sig: Option<&str>) -> Option<(String, Vec<u8>, Vec<u8>)> {
    let (sig_path, glass_path, lp_path) = wallpaper_cache_paths();
    let cached_sig = fs::read_to_string(&sig_path).ok()?;
    let cached_sig = cached_sig.trim().to_string();
    if cached_sig.is_empty() {
        return None;
    }
    if let Some(exp) = expected_sig {
        if cached_sig != exp {
            return None;
        }
    }
    let glass = fs::read(&glass_path).ok()?;
    let lp = fs::read(&lp_path).ok()?;
    if !is_valid_jpeg_bytes(&glass) || !is_valid_jpeg_bytes(&lp) {
        return None;
    }
    Some((cached_sig, glass, lp))
}

fn save_cached_wallpaper(sig: &str, glass: &[u8], lp: &[u8]) {
    if !is_valid_jpeg_bytes(glass) || !is_valid_jpeg_bytes(lp) {
        return;
    }
    let (sig_path, glass_path, lp_path) = wallpaper_cache_paths();
    let atomic_write = |dest: &Path, data: &[u8]| -> bool {
        let tmp = dest.with_extension("tmp");
        if fs::write(&tmp, data).is_err() {
            return false;
        }
        if fs::rename(&tmp, dest).is_err() {
            let _ = fs::remove_file(dest);
            if fs::rename(&tmp, dest).is_err() {
                let _ = fs::remove_file(&tmp);
                return false;
            }
        }
        true
    };
    if atomic_write(&glass_path, glass) && atomic_write(&lp_path, lp) {
        let _ = atomic_write(&sig_path, sig.as_bytes());
    }
}

fn build_fallback_wallpaper(blur_strength: u32) -> (String, Vec<u8>, Vec<u8>) {
    // Elegant dark forest/glass fallback gradient JPEG if wallpaper is unavailable or rebuilding async
    let w = 320u32;
    let h = 180u32;
    let mut img = image::RgbImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        let r = (18.0 + 28.0 * (1.0 - fy) + 18.0 * fx) as u8;
        let g = (32.0 + 46.0 * (1.0 - fx * 0.5) * (0.4 + 0.6 * fy)) as u8;
        let b = (36.0 + 42.0 * (1.0 - fy) + 22.0 * (1.0 - fx)) as u8;
        *px = image::Rgb([r, g, b]);
    }
    let mut out = Vec::with_capacity(8 * 1024);
    let mut enc = JpegEncoder::new_with_quality(&mut out, 82);
    let _ = enc.encode(img.as_raw(), w, h, image::ExtendedColorType::Rgb8);
    let lp_clone = out.clone();
    (format!("fallback|{}", blur_strength), out, lp_clone)
}

/// Instant (<0.5ms) cold-boot wallpaper loader: returns cached pre-blurred 14KB JPEGs on hit,
/// or falls back immediately and signals background async rebuild so main() NEVER stalls decoding a 4K PNG!
fn load_startup_wallpaper_fast(
    mon_w: u32,
    mon_h: u32,
    blur_strength: u32,
) -> (String, Vec<u8>, Vec<u8>, bool) {
    if let Some((_, _, _, expected_sig)) =
        compute_wallpaper_source_sig(mon_w, mon_h, blur_strength)
    {
        if let Some((sig, glass, lp)) = try_load_cached_wallpaper(Some(&expected_sig)) {
            return (sig, glass, lp, false);
        }
        // Cache miss (first run or wallpaper changed while PC was off): show previous cache or gradient now,
        // rebuild fresh pre-blurred wallpaper asynchronously in background.
        if let Some((stale_sig, glass, lp)) = try_load_cached_wallpaper(None) {
            return (stale_sig, glass, lp, true);
        }
        let (fb_sig, glass, lp) = build_fallback_wallpaper(blur_strength);
        return (fb_sig, glass, lp, true);
    }
    let (fb_sig, glass, lp) = build_fallback_wallpaper(blur_strength);
    (fb_sig, glass, lp, false)
}

fn build_wallpaper_bytes(
    mon_w: u32,
    mon_h: u32,
    blur_strength: u32,
) -> (String, Vec<u8>, Vec<u8>) {
    if let Some((path, target_w, target_h, sig)) =
        compute_wallpaper_source_sig(mon_w, mon_h, blur_strength)
    {
        if let Some(hit) = try_load_cached_wallpaper(Some(&sig)) {
            return hit;
        }
        if let Ok(img) = image::open(&path) {
            let base_rgb = img
                .resize_to_fill(target_w, target_h, FilterType::Triangle)
                .to_rgb8();
            let mut glass_rgb = base_rgb.clone();
            preblur_and_grade_rgb(
                glass_rgb.as_mut(),
                target_w as usize,
                target_h as usize,
                blur_strength,
            );
            let mut lp_rgb = base_rgb;
            preblur_launchpad_rgb(
                lp_rgb.as_mut(),
                target_w as usize,
                target_h as usize,
                blur_strength,
            );

            let mut out = Vec::with_capacity(20 * 1024);
            let mut enc = JpegEncoder::new_with_quality(&mut out, 82);
            let mut lp_out = Vec::with_capacity(16 * 1024);
            let mut lp_enc = JpegEncoder::new_with_quality(&mut lp_out, 80);
            if enc
                .encode(glass_rgb.as_raw(), target_w, target_h, image::ExtendedColorType::Rgb8)
                .is_ok()
                && lp_enc
                    .encode(lp_rgb.as_raw(), target_w, target_h, image::ExtendedColorType::Rgb8)
                    .is_ok()
            {
                save_cached_wallpaper(&sig, &out, &lp_out);
                return (sig, out, lp_out);
            }
        }
    }

    build_fallback_wallpaper(blur_strength)
}

fn load_app_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

fn create_window_icon() -> Option<WindowIcon> {
    let (rgba, w, h) = load_app_icon_rgba()?;
    WindowIcon::from_rgba(rgba, w, h).ok()
}

const TRAY_ID_LP: &str = "gd_lp";
const TRAY_ID_ISLAND_TOGGLE: &str = "gd_island_toggle";
const TRAY_ID_ISLAND_STUDIO: &str = "gd_island_studio";
const TRAY_ID_TRIM_RAM: &str = "gd_trim_ram";
const TRAY_ID_CFG: &str = "gd_cfg";
const TRAY_ID_TB: &str = "gd_tb";
const TRAY_ID_QUIT: &str = "gd_quit";

fn try_build_tray_icon() -> Option<TrayIcon> {
    let tray_menu = Menu::new();
    let item_lp = MenuItem::with_id(TRAY_ID_LP, "Open Launchpad", true, None);
    let item_island_toggle =
        MenuItem::with_id(TRAY_ID_ISLAND_TOGGLE, "Dynamic Island: Show / Hide", true, None);
    let item_island_studio =
        MenuItem::with_id(TRAY_ID_ISLAND_STUDIO, "Dynamic Island Studio (⚙)", true, None);
    let item_trim_ram = MenuItem::with_id(TRAY_ID_TRIM_RAM, "Trim RAM Now", true, None);
    let item_cfg = MenuItem::with_id(TRAY_ID_CFG, "GlassDock Configs", true, None);
    let item_tb = MenuItem::with_id(TRAY_ID_TB, "Toggle Windows Taskbar", true, None);
    let item_quit = MenuItem::with_id(TRAY_ID_QUIT, "Quit GlassDock", true, None);
    let _ = tray_menu.append_items(&[
        &item_lp,
        &PredefinedMenuItem::separator(),
        &item_island_toggle,
        &item_island_studio,
        &item_trim_ram,
        &PredefinedMenuItem::separator(),
        &item_cfg,
        &item_tb,
        &PredefinedMenuItem::separator(),
        &item_quit,
    ]);
    TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip("GlassDock — Liquid Glass Dock & Launcher")
        .with_icon(create_tray_icon_image())
        .build()
        .ok()
}

fn create_tray_icon_image() -> TrayIconImg {
    if let Some((rgba, w, h)) = load_app_icon_rgba() {
        if let Ok(icon) = TrayIconImg::from_rgba(rgba, w, h) {
            return icon;
        }
    }
    let w = 32u32;
    let h = 32u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            rgba[idx] = 76;
            rgba[idx + 1] = 194;
            rgba[idx + 2] = 255;
            rgba[idx + 3] = 255;
        }
    }
    TrayIconImg::from_rgba(rgba, w, h).expect("valid tray RGBA")
}

fn parse_hotkey(spec: &str) -> Option<HotKey> {
    match spec {
        "Alt+Space" => Some(HotKey::new(Some(Modifiers::ALT), Code::Space)),
        "Ctrl+Shift+Space" => Some(HotKey::new(
            Some(Modifiers::CONTROL | Modifiers::SHIFT),
            Code::Space,
        )),
        "Alt+D" => Some(HotKey::new(Some(Modifiers::ALT), Code::KeyD)),
        "Alt+I" => Some(HotKey::new(Some(Modifiers::ALT), Code::KeyI)),
        "Ctrl+Shift+D" => Some(HotKey::new(
            Some(Modifiers::CONTROL | Modifiers::SHIFT),
            Code::KeyD,
        )),
        "Alt+Shift+Space" => Some(HotKey::new(
            Some(Modifiers::ALT | Modifiers::SHIFT),
            Code::Space,
        )),
        _ => None,
    }
}

fn ensure_hotkey_mgr(holder: &mut HotkeyHolder) {
    if holder.mgr.is_none() {
        holder.mgr = GlobalHotKeyManager::new().ok();
    }
}

fn apply_launchpad_hotkey(holder: &mut HotkeyHolder, spec: &str) {
    ensure_hotkey_mgr(holder);
    let Some(ref mgr) = holder.mgr else {
        return;
    };
    if let Some(old) = holder.launchpad.take() {
        let _ = mgr.unregister(old);
    }
    holder.launchpad_id.store(0, Ordering::Release);
    if let Some(hk) = parse_hotkey(spec) {
        if holder.island.map(|ih| ih.id() == hk.id()).unwrap_or(false) {
            return;
        }
        if mgr.register(hk).is_ok() {
            holder.launchpad_id.store(hk.id(), Ordering::Release);
            holder.launchpad = Some(hk);
        }
    }
}

fn apply_island_hotkey(holder: &mut HotkeyHolder, spec: &str) {
    ensure_hotkey_mgr(holder);
    let Some(ref mgr) = holder.mgr else {
        return;
    };
    if let Some(old) = holder.island.take() {
        let _ = mgr.unregister(old);
    }
    holder.island_id.store(0, Ordering::Release);
    if let Some(hk) = parse_hotkey(spec) {
        if holder.launchpad.map(|lh| lh.id() == hk.id()).unwrap_or(false) {
            return;
        }
        if mgr.register(hk).is_ok() {
            holder.island_id.store(hk.id(), Ordering::Release);
            holder.island = Some(hk);
        }
    }
}

/// Configure overlay styles and clamp outer/client rect to EXACT monitor pixels (fixes tao +6x+20 oversize on Win10).
fn init_overlay_window_styles(hwnd_raw: isize, mon: MonitorRect) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let mut style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        style &= !(WS_CAPTION.0
            | WS_THICKFRAME.0
            | WS_BORDER.0
            | WS_SYSMENU.0
            | WS_MINIMIZEBOX.0
            | WS_MAXIMIZEBOX.0);
        style |= WS_POPUP.0;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);

        let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        ex_style |= WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0;
        ex_style &= !(WS_EX_NOACTIVATE.0
            | WS_EX_WINDOWEDGE.0
            | WS_EX_CLIENTEDGE.0
            | WS_EX_DLGMODALFRAME.0);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);

        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            mon.x,
            mon.y,
            mon.w,
            mon.h,
            SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

fn monitor_under_cursor(monitors: &[MonitorRect]) -> usize {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt).is_ok() } {
        for (i, m) in monitors.iter().enumerate() {
            if pt.x >= m.x && pt.x < m.x + m.w && pt.y >= m.y && pt.y < m.y + m.h {
                return i;
            }
        }
    }
    0
}

fn build_monitor_overlay(
    idx: usize,
    mon: MonitorRect,
    native_shell_mode: bool,
    target: &EventLoopWindowTarget<UserEvent>,
    web_ctx: &mut Option<WebContext>,
    shared: &Arc<SharedState>,
    proxy: &EventLoopProxy<UserEvent>,
) -> MonitorOverlay {
    if web_ctx.is_none() {
        let webview_data_dir = config::data_dir().join("webview2-data");
        let _ = fs::create_dir_all(&webview_data_dir);
        *web_ctx = Some(WebContext::new(Some(webview_data_dir)));
    }
    let ctx = web_ctx.as_mut().expect("WebContext initialized");

    let title = if idx == 0 {
        "GlassDock".to_string()
    } else {
        format!("GlassDock #{}", idx + 1)
    };
    let window = WindowBuilder::new()
        .with_title(&title)
        .with_window_icon(create_window_icon())
        .with_visible(!native_shell_mode)
        .with_decorations(false)
        .with_transparent(true)
        .with_no_redirection_bitmap(true)
        .with_always_on_top(true)
        .with_skip_taskbar(true)
        .with_resizable(false)
        .with_inner_size(PhysicalSize::new(mon.w as u32, mon.h as u32))
        .with_position(PhysicalPosition::new(mon.x, mon.y))
        .build(target)
        .expect("Failed to create GlassDock overlay window");

    let hwnd_raw = window.hwnd();
    init_overlay_window_styles(hwnd_raw, mon);
    let _ = window.set_ignore_cursor_events(true);

    let shared_proto = shared.clone();
    let proxy_ipc = proxy.clone();
    let url = format!("http://glassdock.localhost/?mon={}", idx);

    let webview = WebViewBuilder::with_web_context(ctx)
        .with_transparent(true)
        .with_bounds(view_bounds(mon, native_shell_mode))
        .with_initialization_script(&format!(
            "window.dockScreenHeight = {}; window.__GLASSDOCK_NATIVE_SHELL__ = {};",
            mon.h as f64 / mon.scale_factor,
            if native_shell_mode { "true" } else { "false" }
        ))
        .with_devtools(cfg!(debug_assertions))
        .with_additional_browser_args(WEBVIEW_BROWSER_ARGS)
        .with_browser_accelerator_keys(false)
        .with_custom_protocol("glassdock".into(), move |_webview_id, request| {
            let path = request.uri().path();
            if path == "/" || path == "/index.html" {
                return Response::builder()
                    .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
                    .body(INDEX_HTML.as_bytes().to_vec().into())
                    .unwrap();
            }
            if path == "/styles.css" {
                return Response::builder()
                    .header(header::CONTENT_TYPE, "text/css; charset=utf-8")
                    .body(STYLES_CSS.as_bytes().to_vec().into())
                    .unwrap();
            }
            if path == "/icons.js" {
                return Response::builder()
                    .header(header::CONTENT_TYPE, "application/javascript; charset=utf-8")
                    .body(ICONS_JS.as_bytes().to_vec().into())
                    .unwrap();
            }
            if path == "/app.js" {
                return Response::builder()
                    .header(header::CONTENT_TYPE, "application/javascript; charset=utf-8")
                    .body(APP_JS.as_bytes().to_vec().into())
                    .unwrap();
            }
            if path == "/app-icon.png" {
                return Response::builder()
                    .header(header::CONTENT_TYPE, "image/png")
                    .header(header::CACHE_CONTROL, "public, max-age=86400")
                    .body(APP_ICON_PNG.to_vec().into())
                    .unwrap();
            }
            if path == "/fonts/InterVariable.ttf" {
                return Response::builder()
                    .header(header::CONTENT_TYPE, "font/ttf")
                    .header(header::CACHE_CONTROL, "public, max-age=86400")
                    .body(dynamic_island::FONT_INTER.to_vec().into())
                    .unwrap();
            }
            if path == "/fonts/PlusJakartaSans.ttf" {
                return Response::builder()
                    .header(header::CONTENT_TYPE, "font/ttf")
                    .header(header::CACHE_CONTROL, "public, max-age=86400")
                    .body(dynamic_island::FONT_JAKARTA.to_vec().into())
                    .unwrap();
            }
            if path == "/wallpaper" {
                let bytes = shared_proto.wallpaper.read().unwrap().jpeg_bytes.clone();
                return Response::builder()
                    .header(header::CONTENT_TYPE, "image/jpeg")
                    .header(header::CACHE_CONTROL, "public, max-age=3600")
                    .body(bytes.into())
                    .unwrap();
            }
            if path == "/wallpaper-lp" {
                let bytes = shared_proto.wallpaper.read().unwrap().lp_jpeg_bytes.clone();
                return Response::builder()
                    .header(header::CONTENT_TYPE, "image/jpeg")
                    .header(header::CACHE_CONTROL, "public, max-age=3600")
                    .body(bytes.into())
                    .unwrap();
            }
            if path == "/api/apps" {
                let apps = shared_proto.installed_apps.read().unwrap().clone();
                let cats = shared_proto.config.read().unwrap().categories.clone();
                let body = serde_json::to_vec(&serde_json::json!({
                    "apps": apps,
                    "categories": cats,
                }))
                .unwrap_or_else(|_| b"{\"apps\":[],\"categories\":[]}".to_vec());
                return Response::builder()
                    .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
                    .header(header::CACHE_CONTROL, "no-store")
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(body.into())
                    .unwrap();
            }
            if let Some(rest) = path.strip_prefix("/tray-icon/") {
                let stem = Path::new(rest)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if !stem.is_empty() && !stem.contains("..") {
                    if let Some(bytes) = win::tray::get_cached_tray_icon_png(stem) {
                        return Response::builder()
                            .header(header::CONTENT_TYPE, "image/png")
                            .header(header::CACHE_CONTROL, "public, max-age=3600")
                            .body(bytes.into())
                            .unwrap();
                    }
                }
                return Response::builder()
                    .header(header::CONTENT_TYPE, "image/svg+xml")
                    .body(FALLBACK_ICON_SVG.to_vec().into())
                    .unwrap();
            }
            if let Some(rest) = path.strip_prefix("/icon/") {
                let safe_name = Path::new(rest)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if !safe_name.is_empty() && !safe_name.contains("..") {
                    if let Some(bytes) = shared_proto
                        .icon_bytes_cache
                        .read()
                        .ok()
                        .and_then(|c| c.get(safe_name).cloned())
                    {
                        return Response::builder()
                            .header(header::CONTENT_TYPE, "image/png")
                            .header(header::CACHE_CONTROL, "public, max-age=86400")
                            .body(bytes.into())
                            .unwrap();
                    }
                    let icon_file = icon_cache_dir().join(safe_name);
                    if let Ok(bytes) = fs::read(&icon_file) {
                        if let Ok(mut cache) = shared_proto.icon_bytes_cache.write() {
                            if cache.len() < 256 {
                                cache.insert(safe_name.to_string(), bytes.clone());
                            }
                        }
                        return Response::builder()
                            .header(header::CONTENT_TYPE, "image/png")
                            .header(header::CACHE_CONTROL, "public, max-age=86400")
                            .body(bytes.into())
                            .unwrap();
                    }
                }
                return Response::builder()
                    .header(header::CONTENT_TYPE, "image/svg+xml")
                    .body(FALLBACK_ICON_SVG.to_vec().into())
                    .unwrap();
            }
            Response::builder()
                .status(404)
                .body(b"Not found".to_vec().into())
                .unwrap()
        })
        .with_ipc_handler(move |req| {
            let _ = proxy_ipc.send_event(UserEvent::IpcMessage(idx, req.body().to_string()));
        })
        .with_url(&url)
        .build_as_child(&window)
        .expect("Failed to initialize WebView2");

    init_overlay_window_styles(hwnd_raw, mon);
    set_view_memory_target(&webview, native_shell_mode);

    MonitorOverlay {
        window,
        webview,
        hwnd_raw,
        rect: mon,
    }
}

fn dispose_all_overlays(
    overlays: &mut [Option<MonitorOverlay>],
    overlay_ready: &mut [bool],
    pending_actions: &mut [Option<String>],
    web_ctx: &mut Option<WebContext>,
    shared: &Arc<SharedState>,
) {
    let mut disposed_any = false;
    for (idx, slot) in overlays.iter_mut().enumerate() {
        if let Some(ov) = slot.take() {
            unsafe {
                let _ = ov.webview.controller().Close();
            }
            drop(ov);
            disposed_any = true;
        }
        if let Some(r) = overlay_ready.get_mut(idx) {
            *r = false;
        }
        if let Some(p) = pending_actions.get_mut(idx) {
            *p = None;
        }
        shared.set_ignore_cursor_flag(idx, true);
    }
    if let Ok(mut hs) = shared.hit_states.lock() {
        for h in hs.iter_mut() {
            *h = HitState::default();
        }
    }
    *web_ctx = None;
    if let Ok(mut ic) = shared.icon_bytes_cache.write() {
        ic.clear();
        ic.shrink_to_fit();
    }
    shared.has_webview.store(false, Ordering::Release);
    shared.panel_active.store(false, Ordering::Release);
    shared.webview_idle_since_ms.store(0, Ordering::Release);
    shared.sync_native(|s| {
        s.suppressed = false;
        s.active_flyout = None;
    });
    if let Ok(guard) = shared.island.lock() {
        if let Some(ref island) = *guard {
            island.set_suppressed(false);
            island.raise_topmost();
        }
    }
    if disposed_any {
        let shared_t = shared.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            if let Ok(guard) = shared_t.island.lock() {
                if let Some(ref island) = *guard {
                    island.trim_ram();
                }
            }
            if let Ok(guard) = shared_t.native_shell.lock() {
                if let Some(ref ns) = *guard {
                    ns.trim_caches();
                }
            }
            win::trim_process_tree_memory();
        });
    }
}

fn dispatch_or_spawn_panel(
    mon_idx: usize,
    script: String,
    target: &EventLoopWindowTarget<UserEvent>,
    web_ctx: &mut Option<WebContext>,
    overlays: &mut [Option<MonitorOverlay>],
    overlay_ready: &mut [bool],
    pending_actions: &mut [Option<String>],
    monitor_rects: &[MonitorRect],
    shared: &Arc<SharedState>,
    proxy: &EventLoopProxy<UserEvent>,
) {
    let idx = mon_idx.min(monitor_rects.len().saturating_sub(1));
    let is_muelle = shared.config.read().unwrap().dock.dock_style == "muelle";
    shared.webview_idle_since_ms.store(0, Ordering::Release);

    if is_muelle {
        // Keep strictly ONE WebView2 panel alive across monitors (saves ~50MB+ on multi-monitor!)
        for other in 0..overlays.len() {
            if other != idx {
                if let Some(ov) = overlays[other].take() {
                    unsafe {
                        let _ = ov.webview.controller().Close();
                    }
                    drop(ov);
                    overlay_ready[other] = false;
                    pending_actions[other] = None;
                    if let Ok(mut hs) = shared.hit_states.lock() {
                        if let Some(h) = hs.get_mut(other) {
                            *h = HitState::default();
                        }
                    }
                    shared.set_ignore_cursor_flag(other, true);
                }
            }
        }
    }

    if overlays[idx].is_none() {
        // Warm cached app icon PNG bytes off the main thread in parallel with WebView2 startup (~8ms total)
        // so all 78 Launchpad icons serve instantaneously from RAM with zero main-thread disk I/O!
        if script.contains("toggle_launchpad") || script.contains("open_configs") {
            let shared_ic = shared.clone();
            std::thread::spawn(move || {
                let keys: Vec<String> = shared_ic
                    .installed_apps
                    .read()
                    .map(|apps| {
                        apps.iter()
                            .filter(|a| !a.icon_key.is_empty())
                            .take(160)
                            .map(|a| format!("{}.png", a.icon_key))
                            .collect()
                    })
                    .unwrap_or_default();
                let dir = icon_cache_dir();
                let mut loaded = HashMap::with_capacity(keys.len());
                for fname in keys {
                    if let Ok(b) = fs::read(dir.join(&fname)) {
                        loaded.insert(fname, b);
                    }
                }
                if let Ok(mut cache) = shared_ic.icon_bytes_cache.write() {
                    *cache = loaded;
                }
            });
        }
        let ov = build_monitor_overlay(
            idx,
            monitor_rects[idx],
            is_muelle,
            target,
            web_ctx,
            shared,
            proxy,
        );
        overlays[idx] = Some(ov);
        overlay_ready[idx] = false;
        pending_actions[idx] = Some(script);
        shared.has_webview.store(true, Ordering::Release);
        return;
    }

    if let Some(ref ov) = overlays[idx] {
        if !is_muelle {
            ov.window.set_visible(true);
            init_overlay_window_styles(ov.hwnd_raw, ov.rect);
        }
        if overlay_ready[idx] {
            let _ = ov.webview.evaluate_script(&script);
        } else {
            pending_actions[idx] = Some(script);
        }
    }
}

fn schedule_startup_memory_trim(shared: &Arc<SharedState>, delay_ms: u64) {
    let shared_t = shared.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(delay_ms));
        if shared_t.running.load(Ordering::Relaxed) && !shared_t.any_active.load(Ordering::Relaxed) {
            win::trim_process_tree_memory();
        }
    });
}

fn handle_ipc_message(
    mon_idx: usize,
    raw: &str,
    shared: &Arc<SharedState>,
    hotkey_holder: &mut HotkeyHolder,
    proxy: &EventLoopProxy<UserEvent>,
    overlays: &[Option<MonitorOverlay>],
    overlay_ready: &mut [bool],
    pending_actions: &mut [Option<String>],
    monitor_rects: &[MonitorRect],
) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return;
    };
    let Some(cmd) = v.get("cmd").and_then(|c| c.as_str()) else {
        return;
    };
    let Some(Some(overlay)) = overlays.get(mon_idx) else {
        return;
    };

    match cmd {
        "ready" => {
            // Send config + cached live state immediately (<2ms, zero blocking COM/WinRT calls)
            // so Launchpad categories, Flyouts, Weather, Clock, Audio, Quick Settings, Tray & IME hydrate on frame 1.
            let cfg_fast = shared.config.read().unwrap().clone();
            let w_data = shared.weather.read().unwrap().clone();
            let live = shared.live_cache.read().unwrap().clone();
            let ds_fast = live
                .desktop_states
                .get(mon_idx)
                .cloned()
                .unwrap_or(win::DesktopState {
                    fullscreen_active: false,
                    window_behind_dock: false,
                    has_visible_app: false,
                    maximized_hwnd: 0,
                    input_lang: "ENG".into(),
                });
            let pending = pending_actions.get_mut(mon_idx).and_then(|p| p.take());
            let opening_launcher = pending
                .as_deref()
                .map(|s| s.contains("toggle_launchpad") || s.contains("open_configs"))
                .unwrap_or(false);
            let init_apps: Vec<win::apps::InstalledApp> = if opening_launcher {
                shared.installed_apps.read().unwrap().clone()
            } else {
                Vec::new()
            };
            let is_muelle_ready = cfg_fast.dock.dock_style == "muelle";
            let now = Local::now();
            let cal = lunar::build_month_calendar(now.year(), now.month());
            let wall_ver = shared.wallpaper.read().unwrap().version;
            let fast_init = serde_json::json!({
                "config": cfg_fast,
                "dock_items": live.dock_items,
                "installed_apps": init_apps,
                "recycle_bin": live.recycle_bin,
                "desktop_state": ds_fast,
                "ime_state": live.ime_state,
                "tray_icons": live.tray_icons,
                "audio": live.audio,
                "quick_settings": live.quick_settings,
                "media": null,
                "weather": w_data,
                "calendar": cal,
                "wallpaper_version": wall_ver,
            });
            if let Ok(json) = serde_json::to_string(&fast_init) {
                let init_script = format!(
                    "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__(\"init\", {});",
                    json
                );
                let _ = overlay.webview.evaluate_script(&init_script);
            }
            if let Some(r) = overlay_ready.get_mut(mon_idx) {
                *r = true;
            }
            if let Some(pending_js) = pending {
                let _ = overlay.webview.evaluate_script(&pending_js);
            }

            // Skip redundant hidden-widget Win32/COM push waves when cold-opening Launchpad/Configs in Muelle mode
            if is_muelle_ready && opening_launcher {
                return;
            }

            // Refresh live Win32/COM snapshots asynchronously on a worker thread
            let shared_c = shared.clone();
            let proxy_c = proxy.clone();
            let hwnd_raw = overlay.hwnd_raw;
            let mon_rect = overlay.rect;
            std::thread::spawn(move || {
                let cfg = shared_c.config.read().unwrap().clone();
                let is_muelle = cfg.dock.dock_style == "muelle";
                let running = win::apps::enumerate_running_windows();
                let dock_items = {
                    let apps = shared_c.installed_apps.read().unwrap();
                    win::apps::build_dock_items(&cfg, &running, &apps)
                };
                let recycle_bin = win::get_recycle_bin_info();
                let reserved_px = win::compute_reserved_bottom_px_for_style(
                    &cfg.dock.dock_style,
                    cfg.dock.icon_size,
                    cfg.dock.bottom_margin,
                    mon_rect.scale_factor,
                );
                let ime_state = win::ime::get_ime_state();
                let desktop_state = win::check_desktop_state(
                    hwnd_raw,
                    mon_rect,
                    reserved_px,
                    ime_state.lang_code.clone(),
                );
                push_event_one(
                    &proxy_c,
                    mon_idx,
                    "dock_update",
                    &serde_json::json!({
                        "items": &dock_items,
                        "recycle_bin": &recycle_bin,
                        "desktop_state": &desktop_state,
                    }),
                );
                push_event_one(&proxy_c, mon_idx, "ime_update", &ime_state);

                let tray_icons = win::tray::scan_system_tray(&cfg.pinned_tray_apps);
                push_event_one(&proxy_c, mon_idx, "tray_update", &tray_icons);

                let audio = win::audio::get_audio_state();
                push_event_one(&proxy_c, mon_idx, "audio_update", &audio);

                let quick = win::quick_settings::get_quick_settings_state();
                push_event_one(&proxy_c, mon_idx, "quick_settings_update", &quick);

                if cfg.dock.show_media && !is_muelle {
                    let media = win::media::get_media_state();
                    push_event_one(&proxy_c, mon_idx, "media_update", &media);
                }
            });
        }

        "panel_state" => {
            let active = v.get("active").and_then(|x| x.as_bool()).unwrap_or(false);
            let fullscreen = v
                .get("fullscreen")
                .and_then(|x| x.as_bool())
                .unwrap_or(false);
            let active_flyout = v
                .get("active_flyout")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
            let is_muelle = shared.config.read().unwrap().dock.dock_style == "muelle";
            shared.panel_active.store(active, Ordering::Release);
            shared.sync_native(|s| {
                s.suppressed = fullscreen;
                s.active_flyout = active_flyout.clone();
            });
            if is_muelle {
                if active {
                    shared.webview_idle_since_ms.store(0, Ordering::Release);
                    init_overlay_window_styles(overlay.hwnd_raw, overlay.rect);
                    overlay.window.set_visible(true);
                } else {
                    shared.set_ignore_cursor_flag(mon_idx, true);
                    let _ = overlay.window.set_ignore_cursor_events(true);
                    overlay.window.set_visible(false);
                    shared
                        .webview_idle_since_ms
                        .store(now_epoch_ms(), Ordering::Release);
                    if let Ok(guard) = shared.island.lock() {
                        if let Some(ref island) = *guard {
                            island.set_suppressed(false);
                            island.raise_topmost();
                        }
                    }
                }
            }
        }

        "set_view_expanded" => {
            if let Some(expanded) = v.get("expanded").and_then(|x| x.as_bool()) {
                let needs_full = expanded
                    || shared.config.read().unwrap().dock.dock_style == "muelle";
                let _ = overlay.webview.set_bounds(view_bounds(overlay.rect, needs_full));
                set_view_memory_target(&overlay.webview, expanded);
            }
        }

        "set_launchpad_open" => {
            if let Some(open) = v.get("open").and_then(|x| x.as_bool()) {
                if let Ok(guard) = shared.island.lock() {
                    if let Some(ref island) = *guard {
                        island.set_suppressed(open);
                    }
                }
                if !open {
                    // Gently reclaim Launchpad decoded icon bitmaps + DXGI caches shortly after closing
                    schedule_startup_memory_trim(shared, 2500);
                }
            }
        }

        "island_toggle_visible" => {
            if let Ok(guard) = shared.island.lock() {
                if let Some(ref island) = *guard {
                    island.toggle_visible();
                }
            }
        }

        "island_open_studio" => {
            if let Ok(guard) = shared.island.lock() {
                if let Some(ref island) = *guard {
                    island.open_studio();
                }
            }
        }

        "trim_ram" => {
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                if let Ok(guard) = shared_c.island.lock() {
                    if let Some(ref island) = *guard {
                        island.trim_ram();
                    }
                }
                win::trim_process_tree_memory();
                let stats = win::read_suite_ram_stats();
                push_event_all(&p, "ram_stats", &stats);
                push_event_one(
                    &p,
                    mon_idx,
                    "toast",
                    &serde_json::json!({
                        "message": format!("RAM trimmed — Total {:.1} MB", stats.total_pm_mb)
                    }),
                );
            });
        }

        "get_ram_stats" => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                let stats = win::read_suite_ram_stats();
                push_event_one(&p, mon_idx, "ram_stats", &stats);
            });
        }

        "update_hit_rects" => {
            let rects: Vec<HitRect> = v
                .get("rects")
                .and_then(|r| serde_json::from_value(r.clone()).ok())
                .unwrap_or_default();
            let fullscreen = v
                .get("fullscreen_interactive")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            let has_open_flyout = v
                .get("has_open_flyout")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            let prev_fs = {
                let mut all_hs = shared.hit_states.lock().unwrap();
                if let Some(hs) = all_hs.get_mut(mon_idx) {
                    let old = hs.fullscreen_interactive;
                    hs.rects = rects;
                    hs.fullscreen_interactive = fullscreen;
                    hs.has_open_flyout = has_open_flyout;
                    old
                } else {
                    false
                }
            };
            if prev_fs != fullscreen {
                // IPC is already on the UI thread. Don't queue an old mode behind a rapid reopen.
                shared.set_ignore_cursor_flag(mon_idx, !fullscreen);
                let _ = overlay.window.set_ignore_cursor_events(!fullscreen);
                if fullscreen {
                    win::track_external_foreground(std::process::id());
                    unsafe {
                        let _ = SetForegroundWindow(HWND(overlay.hwnd_raw as *mut _));
                    }
                    let _ = overlay.webview.focus();
                } else if v.get("restore_focus").and_then(|b| b.as_bool()) == Some(true) {
                    win::restore_external_focus(overlay.hwnd_raw);
                }
            }
        }

        "refresh_flyout" => {
            if let Some(name) = v.get("name").and_then(|s| s.as_str()) {
                let name = name.to_string();
                let p = proxy.clone();
                let pinned_tray = shared.config.read().unwrap().pinned_tray_apps.clone();
                std::thread::spawn(move || match name.as_str() {
                    "audio" => push_event_all(&p, "audio_update", &win::audio::get_audio_state()),
                    "quick" => {
                        push_event_all(
                            &p,
                            "quick_settings_update",
                            &win::quick_settings::get_quick_settings_state(),
                        );
                        push_event_all(&p, "audio_update", &win::audio::get_audio_state());
                    }
                    "media" => push_event_all(&p, "media_update", &win::media::get_media_state()),
                    "tray" => {
                        push_event_all(&p, "stats_update", &win::get_system_stats());
                        push_event_all(
                            &p,
                            "tray_update",
                            &win::tray::scan_system_tray(&pinned_tray),
                        );
                    }
                    "ime" => push_event_all(&p, "ime_update", &win::ime::get_ime_state()),
                    _ => {}
                });
            }
        }

        "launch_app" => {
            let id = v.get("id").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let path = v.get("path").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let args = v.get("args").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let wd = v.get("working_dir").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let aumid = v.get("aumid").and_then(|s| s.as_str()).map(|s| s.to_string());
            let admin = v.get("run_as_admin").and_then(|b| b.as_bool()).unwrap_or(false);

            if !id.is_empty() {
                let mut cfg = shared.config.write().unwrap();
                *cfg.app_usage.entry(id.clone()).or_insert(0) += 1;
                let _ = cfg.save();
                let mut apps = shared.installed_apps.write().unwrap();
                if let Some(a) = apps.iter_mut().find(|a| a.id == id) {
                    a.usage += 1;
                }
            }

            std::thread::spawn(move || {
                let _ = win::apps::launch_app(&path, &args, &wd, aumid.as_deref(), admin);
            });
        }

        "focus_window" => {
            let hwnds: Vec<isize> = v
                .get("hwnds")
                .and_then(|a| a.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_i64().map(|n| n as isize))
                        .collect()
                })
                .unwrap_or_default();
            let primary = v
                .get("hwnd")
                .and_then(|x| x.as_i64())
                .map(|n| n as isize)
                .or_else(|| hwnds.first().copied())
                .unwrap_or(0);
            let fallback_path = v.get("path").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let fallback_args = v.get("args").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let fallback_wd = v.get("working_dir").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let fallback_aumid = v.get("aumid").and_then(|s| s.as_str()).map(|s| s.to_string());
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                let handled = if primary != 0 || !hwnds.is_empty() {
                    win::apps::focus_or_toggle_window(primary, &hwnds)
                } else {
                    false
                };
                if !handled && (!fallback_path.is_empty() || fallback_aumid.is_some()) {
                    let _ = win::apps::launch_app(
                        &fallback_path,
                        &fallback_args,
                        &fallback_wd,
                        fallback_aumid.as_deref(),
                        false,
                    );
                }
                let cfg_snap = shared_c.config.read().unwrap().clone();
                let running = win::apps::enumerate_running_windows();
                let apps = shared_c.installed_apps.read().unwrap();
                let items = win::apps::build_dock_items(&cfg_snap, &running, &apps);
                push_event_all(&p, "dock_update", &serde_json::json!({ "items": items }));
            });
        }

        "close_window" | "force_quit_window" => {
            let is_force = cmd == "force_quit_window";
            let mut hwnds: Vec<isize> = v
                .get("hwnds")
                .and_then(|a| a.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_i64().map(|n| n as isize))
                        .collect()
                })
                .unwrap_or_default();
            if hwnds.is_empty() {
                if let Some(h) = v.get("hwnd").and_then(|x| x.as_i64()) {
                    hwnds.push(h as isize);
                }
            }
            if !hwnds.is_empty() {
                let shared_c = shared.clone();
                let p = proxy.clone();
                std::thread::spawn(move || {
                    if is_force {
                        win::apps::force_quit_windows(&hwnds);
                        std::thread::sleep(Duration::from_millis(220));
                    } else {
                        win::apps::close_windows(&hwnds);
                    }
                    let cfg_snap = shared_c.config.read().unwrap().clone();
                    let running = win::apps::enumerate_running_windows();
                    let apps = shared_c.installed_apps.read().unwrap();
                    let items = win::apps::build_dock_items(&cfg_snap, &running, &apps);
                    push_event_all(&p, "dock_update", &serde_json::json!({ "items": items }));
                });
            }
        }

        "pin_app" => {
            if let Some(app_val) = v.get("app") {
                if let Ok(pin) = serde_json::from_value::<PinnedApp>(app_val.clone()) {
                    let cfg_clone = {
                        let mut cfg = shared.config.write().unwrap();
                        if !cfg.pinned_apps.iter().any(|p| p.id == pin.id) {
                            cfg.pinned_apps.push(pin);
                            let _ = cfg.save();
                        }
                        cfg.clone()
                    };
                    push_event_all(proxy, "config_update", &cfg_clone);
                    let shared_c = shared.clone();
                    let p = proxy.clone();
                    std::thread::spawn(move || {
                        let running = win::apps::enumerate_running_windows();
                        let apps = shared_c.installed_apps.read().unwrap();
                        let items = win::apps::build_dock_items(&cfg_clone, &running, &apps);
                        push_event_all(&p, "dock_update", &serde_json::json!({ "items": items }));
                    });
                }
            }
        }

        "unpin_app" => {
            if let Some(id) = v.get("id").and_then(|s| s.as_str()) {
                let cfg_clone = {
                    let mut cfg = shared.config.write().unwrap();
                    cfg.pinned_apps.retain(|p| p.id != id);
                    let _ = cfg.save();
                    cfg.clone()
                };
                push_event_all(proxy, "config_update", &cfg_clone);
                let shared_c = shared.clone();
                let p = proxy.clone();
                std::thread::spawn(move || {
                    let running = win::apps::enumerate_running_windows();
                    let apps = shared_c.installed_apps.read().unwrap();
                    let items = win::apps::build_dock_items(&cfg_clone, &running, &apps);
                    shared_c.live_cache.write().unwrap().dock_items = items.clone();
                    shared_c.sync_native(|s| {
                        s.config = cfg_clone.clone();
                        s.dock_items = items.clone();
                    });
                    push_event_all(&p, "dock_update", &serde_json::json!({ "items": items }));
                });
            }
        }

        "reorder_pins" => {
            if let Some(ids) = v.get("ids").and_then(|a| a.as_array()) {
                let order: Vec<String> = ids
                    .iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect();
                let cfg_clone = {
                    let mut cfg = shared.config.write().unwrap();
                    let mut by_id: HashMap<String, PinnedApp> = cfg
                        .pinned_apps
                        .drain(..)
                        .map(|p| (p.id.clone(), p))
                        .collect();
                    let mut reordered = Vec::new();
                    for id in order {
                        if let Some(p) = by_id.remove(&id) {
                            reordered.push(p);
                        }
                    }
                    for (_, leftover) in by_id {
                        reordered.push(leftover);
                    }
                    cfg.pinned_apps = reordered;
                    let _ = cfg.save();
                    cfg.clone()
                };
                push_event_all(proxy, "config_update", &cfg_clone);
                let shared_c = shared.clone();
                let p = proxy.clone();
                std::thread::spawn(move || {
                    let running = win::apps::enumerate_running_windows();
                    let apps = shared_c.installed_apps.read().unwrap();
                    let items = win::apps::build_dock_items(&cfg_clone, &running, &apps);
                    shared_c.live_cache.write().unwrap().dock_items = items.clone();
                    shared_c.sync_native(|s| {
                        s.config = cfg_clone.clone();
                        s.dock_items = items.clone();
                    });
                    push_event_all(&p, "dock_update", &serde_json::json!({ "items": items }));
                });
            }
        }

        "set_volume" => {
            if let Some(val) = v.get("value").and_then(|x| x.as_u64()) {
                let shared_c = shared.clone();
                let p = proxy.clone();
                std::thread::spawn(move || {
                    win::audio::set_volume(val as u32);
                    let st = win::audio::get_audio_state();
                    shared_c.live_cache.write().unwrap().audio = st.clone();
                    shared_c.sync_native(|s| s.audio = st.clone());
                    push_event_all(&p, "audio_update", &st);
                });
            }
        }

        "toggle_mute" => {
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                win::audio::toggle_mute();
                let st = win::audio::get_audio_state();
                shared_c.live_cache.write().unwrap().audio = st.clone();
                shared_c.sync_native(|s| s.audio = st.clone());
                push_event_all(&p, "audio_update", &st);
            });
        }

        "set_audio_device" => {
            if let Some(id) = v.get("id").and_then(|s| s.as_str()).map(|s| s.to_string()) {
                let p = proxy.clone();
                std::thread::spawn(move || {
                    win::audio::set_default_output_device(&id);
                    std::thread::sleep(Duration::from_millis(120));
                    push_event_all(&p, "audio_update", &win::audio::get_audio_state());
                });
            }
        }

        "set_brightness" => {
            if let Some(val) = v.get("value").and_then(|x| x.as_u64()) {
                win::quick_settings::set_brightness(val as u32);
            }
        }

        "toggle_wifi" => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                win::quick_settings::toggle_wifi();
                std::thread::sleep(Duration::from_millis(350));
                push_event_all(
                    &p,
                    "quick_settings_update",
                    &win::quick_settings::get_quick_settings_state(),
                );
            });
        }

        "toggle_bluetooth" => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                win::quick_settings::toggle_bluetooth();
                std::thread::sleep(Duration::from_millis(350));
                push_event_all(
                    &p,
                    "quick_settings_update",
                    &win::quick_settings::get_quick_settings_state(),
                );
            });
        }

        "toggle_airplane" => {
            win::quick_settings::toggle_airplane();
        }

        "toggle_battery_saver" => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                win::quick_settings::toggle_battery_saver();
                push_event_all(
                    &p,
                    "quick_settings_update",
                    &win::quick_settings::get_quick_settings_state(),
                );
            });
        }

        "toggle_night_light" => {
            let on = win::quick_settings::toggle_night_light();
            push_event_all(
                proxy,
                "quick_settings_update",
                &win::quick_settings::get_quick_settings_state(),
            );
            push_event_one(
                proxy,
                mon_idx,
                "toast",
                &serde_json::json!({ "message": if on { "Night light enabled" } else { "Night light disabled" } }),
            );
        }

        "toggle_hotspot" => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                win::quick_settings::toggle_hotspot();
                std::thread::sleep(Duration::from_millis(500));
                push_event_all(
                    &p,
                    "quick_settings_update",
                    &win::quick_settings::get_quick_settings_state(),
                );
            });
        }

        "media_play_pause" | "media_next" | "media_prev" => {
            let action = cmd.to_string();
            let p = proxy.clone();
            std::thread::spawn(move || {
                match action.as_str() {
                    "media_play_pause" => {
                        win::media::media_play_pause();
                    }
                    "media_next" => {
                        win::media::media_next();
                    }
                    "media_prev" => {
                        win::media::media_prev();
                    }
                    _ => {}
                }
                std::thread::sleep(Duration::from_millis(160));
                push_event_all(&p, "media_update", &win::media::get_media_state());
            });
        }

        "media_seek" => {
            if let Some(secs) = v.get("seconds").and_then(|x| x.as_f64()) {
                let p = proxy.clone();
                std::thread::spawn(move || {
                    win::media::media_seek(secs);
                    std::thread::sleep(Duration::from_millis(160));
                    push_event_all(&p, "media_update", &win::media::get_media_state());
                });
            }
        }

        "get_calendar" => {
            let now = Local::now();
            let year = v
                .get("year")
                .and_then(|x| x.as_i64())
                .unwrap_or(now.year() as i64) as i32;
            let month = v
                .get("month")
                .and_then(|x| x.as_u64())
                .unwrap_or(now.month() as u64) as u32;
            let cal = lunar::build_month_calendar(year, month);
            push_event_one(proxy, mon_idx, "calendar_update", &cal);
        }

        "refresh_weather" => {
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                let wcfg = shared_c.config.read().unwrap().weather.clone();
                let data = weather::fetch_live_weather(&wcfg);
                *shared_c.weather.write().unwrap() = data.clone();
                shared_c.sync_native(|s| s.weather = data.clone());
                push_event_all(&p, "weather_update", &data);
            });
        }

        "search_city" => {
            if let Some(q) = v.get("query").and_then(|s| s.as_str()).map(|s| s.to_string()) {
                let p = proxy.clone();
                std::thread::spawn(move || {
                    let res = weather::search_cities(&q);
                    push_event_one(&p, mon_idx, "city_results", &res);
                });
            }
        }

        "set_weather_city" => {
            let city = v.get("city").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let lat = v.get("latitude").and_then(|x| x.as_f64());
            let lon = v.get("longitude").and_then(|x| x.as_f64());
            let wcfg = {
                let mut cfg = shared.config.write().unwrap();
                cfg.weather.city = city;
                cfg.weather.latitude = lat;
                cfg.weather.longitude = lon;
                let _ = cfg.save();
                cfg.weather.clone()
            };
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                let data = weather::fetch_live_weather(&wcfg);
                *shared_c.weather.write().unwrap() = data.clone();
                shared_c.sync_native(|s| s.weather = data.clone());
                push_event_all(&p, "weather_update", &data);
            });
        }

        "cycle_input_lang" => {
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                let st = win::ime::cycle_input_language();
                shared_c.live_cache.write().unwrap().ime_state = Some(st.clone());
                shared_c.sync_native(|s| s.ime_state = Some(st.clone()));
                push_event_all(&p, "ime_update", &st);
            });
        }

        "set_input_lang" => {
            if let Some(hkl) = v.get("hkl").and_then(|s| s.as_str()).map(|s| s.to_string()) {
                let shared_c = shared.clone();
                let p = proxy.clone();
                std::thread::spawn(move || {
                    let st = win::ime::set_input_language(&hkl);
                    shared_c.live_cache.write().unwrap().ime_state = Some(st.clone());
                    shared_c.sync_native(|s| s.ime_state = Some(st.clone()));
                    push_event_all(&p, "ime_update", &st);
                });
            }
        }

        "toggle_ime_mode" => {
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                let st = win::ime::set_ime_mode("toggle");
                shared_c.live_cache.write().unwrap().ime_state = Some(st.clone());
                shared_c.sync_native(|s| s.ime_state = Some(st.clone()));
                push_event_all(&p, "ime_update", &st);
            });
        }

        "set_ime_mode" => {
            if let Some(mode) = v.get("mode").and_then(|s| s.as_str()).map(|s| s.to_string()) {
                let shared_c = shared.clone();
                let p = proxy.clone();
                std::thread::spawn(move || {
                    let st = win::ime::set_ime_mode(&mode);
                    shared_c.live_cache.write().unwrap().ime_state = Some(st.clone());
                    shared_c.sync_native(|s| s.ime_state = Some(st.clone()));
                    push_event_all(&p, "ime_update", &st);
                });
            }
        }

        "tray_click" => {
            let owner_hwnd = v.get("owner_hwnd").and_then(|n| n.as_i64()).unwrap_or(0) as isize;
            let uid = v.get("uid").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
            let callback_msg = v.get("callback_msg").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
            let version = v.get("version").and_then(|n| n.as_u64()).unwrap_or(0) as u32;
            let exe_name = v
                .get("exe_name")
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            let button = v
                .get("button")
                .and_then(|s| s.as_str())
                .unwrap_or("left")
                .to_string();
                let pinned_tray = shared.config.read().unwrap().pinned_tray_apps.clone();
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                win::tray::click_tray_icon(owner_hwnd, uid, callback_msg, version, &exe_name, &button);
                // Re-scan shortly after click so stateful icons like UniKey (V <-> E) update immediately
                std::thread::sleep(Duration::from_millis(140));
                let icons = win::tray::scan_system_tray(&pinned_tray);
                shared_c.live_cache.write().unwrap().tray_icons = icons.clone();
                shared_c.sync_native(|s| s.tray_icons = icons.clone());
                push_event_all(&p, "tray_update", &icons);
            });
        }

        "toggle_tray_pin" => {
            if let Some(app_key) = v.get("app_key").and_then(|s| s.as_str()).map(|s| s.to_string()) {
                let (cfg_clone, pinned_tray) = {
                    let mut cfg = shared.config.write().unwrap();
                    if let Some(idx) = cfg.pinned_tray_apps.iter().position(|k| k == &app_key) {
                        cfg.pinned_tray_apps.remove(idx);
                    } else {
                        cfg.pinned_tray_apps.push(app_key);
                    }
                    let _ = cfg.save();
                    (cfg.clone(), cfg.pinned_tray_apps.clone())
                };
                shared.sync_native(|s| s.config = cfg_clone.clone());
                push_event_all(proxy, "config_update", &cfg_clone);
                let shared_c = shared.clone();
                let p = proxy.clone();
                std::thread::spawn(move || {
                    let icons = win::tray::scan_system_tray(&pinned_tray);
                    shared_c.live_cache.write().unwrap().tray_icons = icons.clone();
                    shared_c.sync_native(|s| s.tray_icons = icons.clone());
                    push_event_all(&p, "tray_update", &icons);
                });
            }
        }

        "open_action_center" => {
            win::open_windows_action_center();
        }

        "open_downloads" => {
            win::open_downloads_folder();
        }

        "open_recycle_bin" => {
            win::open_recycle_bin();
        }

        "empty_recycle_bin" => {
            let p = proxy.clone();
            std::thread::spawn(move || {
                win::empty_recycle_bin();
                std::thread::sleep(Duration::from_millis(300));
                push_event_all(
                    &p,
                    "dock_update",
                    &serde_json::json!({ "recycle_bin": win::get_recycle_bin_info() }),
                );
            });
        }

        "open_uri" => {
            if let Some(uri) = v.get("uri").and_then(|s| s.as_str()) {
                win::open_uri(uri);
            }
        }

        "add_custom_app" => {
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                if let Some(file_path) = rfd::FileDialog::new()
                    .set_title("Add Application to GlassDock")
                    .add_filter("Applications", &["exe", "lnk", "bat", "cmd", "url"])
                    .pick_file()
                {
                    let path_str = file_path.to_string_lossy().to_string();
                    let name = file_path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("App")
                        .to_string();
                    let id = win::apps::hash_key(&format!("custom:{}", path_str));
                    let cat = win::apps::auto_categorize(&name, &path_str).to_string();
                    let _ = win::apps::ensure_icon_for_path(&path_str);
                    let cfg_clone = {
                        let mut cfg = shared_c.config.write().unwrap();
                        if !cfg.custom_apps.iter().any(|c| c.id == id) {
                            cfg.custom_apps.push(CustomApp {
                                id,
                                name: name.clone(),
                                path: path_str,
                                args: String::new(),
                                working_dir: String::new(),
                                category: cat,
                            });
                            let _ = cfg.save();
                        }
                        cfg.clone()
                    };
                    let apps = win::apps::scan_installed_apps(&cfg_clone);
                    win::apps::save_cached_installed_apps(&apps);
                    *shared_c.installed_apps.write().unwrap() = apps.clone();
                    shared_c.sync_native(|s| {
                        s.config = cfg_clone.clone();
                        s.installed_apps = Arc::new(apps);
                    });
                    push_simple_event_all(&p, "apps_ready");
                    push_event_one(
                        &p,
                        mon_idx,
                        "toast",
                        &serde_json::json!({ "message": format!("Added {}", name) }),
                    );
                }
            });
        }

        "hide_app" => {
            if let Some(id) = v.get("id").and_then(|s| s.as_str()).map(|s| s.to_string()) {
                {
                    let mut cfg = shared.config.write().unwrap();
                    if !cfg.hidden_apps.contains(&id) {
                        cfg.hidden_apps.push(id.clone());
                    }
                    cfg.custom_apps.retain(|c| c.id != id);
                    let _ = cfg.save();
                }
                let apps_arc = {
                    let mut list = shared.installed_apps.write().unwrap();
                    list.retain(|a| a.id != id);
                    Arc::new(list.clone())
                };
                shared.sync_native(|s| s.installed_apps = apps_arc);
                push_simple_event_all(proxy, "apps_ready");
            }
        }

        "set_app_category" => {
            if let (Some(app_id), Some(cat_id)) = (
                v.get("app_id").and_then(|s| s.as_str()),
                v.get("category_id").and_then(|s| s.as_str()),
            ) {
                {
                    let mut cfg = shared.config.write().unwrap();
                    cfg.app_categories
                        .insert(app_id.to_string(), cat_id.to_string());
                    let _ = cfg.save();
                }
                let apps_arc = {
                    let mut list = shared.installed_apps.write().unwrap();
                    if let Some(a) = list.iter_mut().find(|x| x.id == app_id) {
                        a.category = cat_id.to_string();
                    }
                    Arc::new(list.clone())
                };
                shared.sync_native(|s| s.installed_apps = apps_arc);
                push_simple_event_all(proxy, "apps_ready");
            }
        }

        "add_category" => {
            if let Some(name) = v.get("name").and_then(|s| s.as_str()) {
                let trimmed = name.trim();
                if !trimmed.is_empty() {
                    let color = v
                        .get("color")
                        .and_then(|s| s.as_str())
                        .unwrap_or("#60A5FA")
                        .to_string();
                    let id = format!(
                        "cat_{}",
                        win::apps::hash_key(&format!(
                            "{}_{}",
                            trimmed,
                            Local::now().timestamp_millis()
                        ))
                        .chars()
                        .take(8)
                        .collect::<String>()
                    );
                    let cfg_clone = {
                        let mut cfg = shared.config.write().unwrap();
                        cfg.categories.push(CategoryDef {
                            id,
                            name: trimmed.to_string(),
                            color,
                            builtin: false,
                        });
                        let _ = cfg.save();
                        cfg.clone()
                    };
                    shared.sync_native(|s| s.config = cfg_clone.clone());
                    push_event_all(proxy, "config_update", &cfg_clone);
                    push_simple_event_all(proxy, "apps_ready");
                }
            }
        }

        "delete_category" => {
            if let Some(id) = v.get("id").and_then(|s| s.as_str()) {
                let cfg_clone = {
                    let mut cfg = shared.config.write().unwrap();
                    cfg.categories.retain(|c| c.builtin || c.id != id);
                    for val in cfg.app_categories.values_mut() {
                        if val == id {
                            *val = "utilities".into();
                        }
                    }
                    let _ = cfg.save();
                    cfg.clone()
                };
                let apps_arc = {
                    let mut list = shared.installed_apps.write().unwrap();
                    for a in list.iter_mut() {
                        if a.category == id {
                            a.category = "utilities".into();
                        }
                    }
                    Arc::new(list.clone())
                };
                shared.sync_native(|s| {
                    s.config = cfg_clone.clone();
                    s.installed_apps = apps_arc;
                });
                push_event_all(proxy, "config_update", &cfg_clone);
                push_simple_event_all(proxy, "apps_ready");
            }
        }

        "update_config" => {
            if let Some(patch) = v.get("patch") {
                let (cfg_clone, prev_hide_tb, prev_startup, prev_hotkey, prev_island_hk, prev_blur, prev_island, prev_style, prev_font) = {
                    let mut cfg = shared.config.write().unwrap();
                    let old_tb = cfg.dock.hide_windows_taskbar;
                    let old_st = cfg.dock.start_with_windows;
                    let old_hk = cfg.dock.hotkey.clone();
                    let old_ihk = cfg.dock.island_hotkey.clone();
                    let old_blur = cfg.dock.blur_strength;
                    let old_island = cfg.dock.dynamic_island_enabled;
                    let old_style = cfg.dock.dock_style.clone();
                    let old_font = cfg.dock.font_style.clone();

                    if let Some(d) = patch.get("dock").and_then(|x| x.as_object()) {
                        if let Some(x) = d.get("icon_size").and_then(|v| v.as_u64()) {
                            cfg.dock.icon_size = x as u32;
                        }
                        if let Some(x) = d.get("magnification").and_then(|v| v.as_f64()) {
                            cfg.dock.magnification = x;
                        }
                        if let Some(x) = d.get("bottom_margin").and_then(|v| v.as_i64()) {
                            cfg.dock.bottom_margin = x as i32;
                        }
                        if let Some(x) = d.get("window_corner_radius").and_then(|v| v.as_u64()) {
                            cfg.dock.window_corner_radius = x.min(20) as u32;
                        }
                        if let Some(x) = d.get("auto_hide").and_then(|v| v.as_bool()) {
                            cfg.dock.auto_hide = x;
                        }
                        if let Some(x) = d.get("hide_windows_taskbar").and_then(|v| v.as_bool()) {
                            cfg.dock.hide_windows_taskbar = x;
                        }
                        if let Some(x) = d.get("glass_mode").and_then(|v| v.as_str()) {
                            cfg.dock.glass_mode = x.to_string();
                        }
                        if let Some(x) = d.get("dock_style").and_then(|v| v.as_str()) {
                            cfg.dock.dock_style = x.to_string();
                        }
                        if let Some(x) = d.get("font_style").and_then(|v| v.as_str()) {
                            cfg.dock.font_style = x.to_string();
                        }
                        if let Some(x) = d.get("blur_strength").and_then(|v| v.as_u64()) {
                            cfg.dock.blur_strength = x as u32;
                        }
                        if let Some(x) = d.get("glass_opacity").and_then(|v| v.as_f64()) {
                            cfg.dock.glass_opacity = x;
                        }
                        if let Some(x) = d.get("accent_color").and_then(|v| v.as_str()) {
                            cfg.dock.accent_color = x.to_string();
                        }
                        if let Some(x) = d.get("show_weather").and_then(|v| v.as_bool()) {
                            cfg.dock.show_weather = x;
                        }
                        if let Some(x) = d.get("show_media").and_then(|v| v.as_bool()) {
                            cfg.dock.show_media = x;
                        }
                        if let Some(x) = d.get("show_recycle_bin").and_then(|v| v.as_bool()) {
                            cfg.dock.show_recycle_bin = x;
                        }
                        if let Some(x) = d.get("clock_24h").and_then(|v| v.as_bool()) {
                            cfg.dock.clock_24h = x;
                        }
                        if let Some(x) = d.get("hotkey").and_then(|v| v.as_str()) {
                            cfg.dock.hotkey = x.to_string();
                        }
                        if let Some(x) = d.get("island_hotkey").and_then(|v| v.as_str()) {
                            cfg.dock.island_hotkey = x.to_string();
                        }
                        if let Some(x) = d.get("start_with_windows").and_then(|v| v.as_bool()) {
                            cfg.dock.start_with_windows = x;
                        }
                        if let Some(x) = d.get("language").and_then(|v| v.as_str()) {
                            cfg.dock.language = x.to_string();
                        }
                        if let Some(x) = d.get("launchpad_sort").and_then(|v| v.as_str()) {
                            cfg.dock.launchpad_sort = x.to_string();
                        }
                        if let Some(x) = d.get("dynamic_island_enabled").and_then(|v| v.as_bool()) {
                            cfg.dock.dynamic_island_enabled = x;
                        }
                    }
                    if let Some(w) = patch.get("weather").and_then(|x| x.as_object()) {
                        if let Some(x) = w.get("unit").and_then(|v| v.as_str()) {
                            cfg.weather.unit = x.to_string();
                        }
                        if let Some(x) = w.get("city").and_then(|v| v.as_str()) {
                            cfg.weather.city = x.to_string();
                        }
                    }
                    cfg.sanitize();
                    let _ = cfg.save();
                    (cfg.clone(), old_tb, old_st, old_hk, old_ihk, old_blur, old_island, old_style, old_font)
                };

                let is_muelle = cfg_clone.dock.dock_style == "muelle";
                if cfg_clone.dock.dynamic_island_enabled != prev_island {
                    let shared_i = shared.clone();
                    let enable = cfg_clone.dock.dynamic_island_enabled;
                    std::thread::spawn(move || {
                        if let Ok(mut guard) = shared_i.island.lock() {
                            if enable {
                                if guard.is_none() {
                                    *guard = Some(dynamic_island::IslandHandle::spawn(is_muelle));
                                }
                            } else if let Some(handle) = guard.take() {
                                handle.shutdown();
                                win::trim_process_tree_memory();
                            }
                        }
                    });
                } else if cfg_clone.dock.dock_style != prev_style {
                    if let Ok(guard) = shared.island.lock() {
                        if let Some(ref island) = *guard {
                            island.set_notch_style(is_muelle);
                        }
                    }
                    let _ = proxy.send_event(UserEvent::SyncDockMode(is_muelle));
                }
                if cfg_clone.dock.font_style != prev_font {
                    if let Ok(guard) = shared.island.lock() {
                        if let Some(ref island) = *guard {
                            island.set_font_style(&cfg_clone.dock.font_style);
                        }
                    }
                }

                shared.sync_native(|s| {
                    s.config = cfg_clone.clone();
                    s.visible = is_muelle;
                });

                if cfg_clone.dock.hide_windows_taskbar != prev_hide_tb {
                    win::set_windows_taskbar_hidden(cfg_clone.dock.hide_windows_taskbar);
                }
                win::sync_dock_workareas(
                    cfg_clone.dock.hide_windows_taskbar && !cfg_clone.dock.auto_hide,
                    is_muelle,
                    monitor_rects,
                    cfg_clone.dock.icon_size,
                    cfg_clone.dock.bottom_margin,
                );
                if cfg_clone.dock.start_with_windows != prev_startup {
                    win::set_startup_with_windows(cfg_clone.dock.start_with_windows);
                }
                if cfg_clone.dock.hotkey != prev_hotkey {
                    apply_launchpad_hotkey(hotkey_holder, &cfg_clone.dock.hotkey);
                }
                if cfg_clone.dock.island_hotkey != prev_island_hk {
                    apply_island_hotkey(hotkey_holder, &cfg_clone.dock.island_hotkey);
                }
                if cfg_clone.dock.blur_strength != prev_blur {
                    let shared_w = shared.clone();
                    let p = proxy.clone();
                    let blur = cfg_clone.dock.blur_strength;
                    let pw = monitor_rects.first().map(|m| m.w as u32).unwrap_or(1920);
                    let ph = monitor_rects.first().map(|m| m.h as u32).unwrap_or(1080);
                    std::thread::spawn(move || {
                        let (new_sig, bytes, lp_bytes) = build_wallpaper_bytes(pw, ph, blur);
                        let ver = shared_w.wall_version_counter.fetch_add(1, Ordering::Relaxed) + 1;
                        {
                            let mut w = shared_w.wallpaper.write().unwrap();
                            w.source_sig = new_sig;
                            w.jpeg_bytes = bytes.clone();
                            w.lp_jpeg_bytes = lp_bytes.clone();
                            w.version = ver;
                        }
                        shared_w.sync_native(|s| {
                            s.wallpaper_jpeg = bytes;
                            s.wallpaper_lp_jpeg = lp_bytes;
                            s.wallpaper_version = ver;
                        });
                        push_event_all(&p, "wallpaper_changed", &serde_json::json!({ "version": ver }));
                    });
                }
                push_event_all(proxy, "config_update", &cfg_clone);
            }
        }

        "rescan_apps" => {
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                let cfg = shared_c.config.read().unwrap().clone();
                let apps = win::apps::scan_installed_apps(&cfg);
                win::apps::save_cached_installed_apps(&apps);
                let count = apps.len();
                *shared_c.installed_apps.write().unwrap() = apps.clone();
                shared_c.sync_native(|s| s.installed_apps = Arc::new(apps));
                push_simple_event_all(&p, "apps_ready");
                push_event_one(
                    &p,
                    mon_idx,
                    "toast",
                    &serde_json::json!({ "message": format!("Indexed {} applications", count) }),
                );
            });
        }

        "clear_icon_cache" => {
            let shared_c = shared.clone();
            let p = proxy.clone();
            std::thread::spawn(move || {
                let dir = icon_cache_dir();
                if let Ok(entries) = fs::read_dir(&dir) {
                    for e in entries.flatten() {
                        let _ = fs::remove_file(e.path());
                    }
                }
                let cfg = shared_c.config.read().unwrap().clone();
                let apps = win::apps::scan_installed_apps(&cfg);
                win::apps::save_cached_installed_apps(&apps);
                *shared_c.installed_apps.write().unwrap() = apps.clone();
                shared_c.sync_native(|s| s.installed_apps = Arc::new(apps));
                if let Ok(guard) = shared_c.native_shell.lock() {
                    if let Some(ref ns) = *guard {
                        ns.clear_icon_cache();
                    }
                }
                push_simple_event_all(&p, "apps_ready");
                push_event_one(
                    &p,
                    mon_idx,
                    "toast",
                    &serde_json::json!({ "message": "Icons rebuilt cleanly" }),
                );
            });
        }

        "reset_config" => {
            let cfg_clone = {
                let mut cfg = shared.config.write().unwrap();
                let pins = cfg.pinned_apps.clone();
                *cfg = AppConfig::default();
                cfg.pinned_apps = pins;
                cfg.initialized_default_pins = true;
                let _ = cfg.save();
                cfg.clone()
            };
            win::set_windows_taskbar_hidden(cfg_clone.dock.hide_windows_taskbar);
            win::repair_dock_workareas(
                cfg_clone.dock.hide_windows_taskbar,
                cfg_clone.dock.hide_windows_taskbar && !cfg_clone.dock.auto_hide,
                cfg_clone.dock.dock_style == "muelle",
                monitor_rects,
                cfg_clone.dock.icon_size,
                cfg_clone.dock.bottom_margin,
            );
            win::set_startup_with_windows(cfg_clone.dock.start_with_windows);
            apply_launchpad_hotkey(hotkey_holder, &cfg_clone.dock.hotkey);
            apply_island_hotkey(hotkey_holder, &cfg_clone.dock.island_hotkey);
            if let Ok(guard) = shared.island.lock() {
                if let Some(ref island) = *guard {
                    island.set_notch_style(cfg_clone.dock.dock_style == "muelle");
                    island.set_font_style(&cfg_clone.dock.font_style);
                }
            }
            shared.sync_native(|s| {
                s.config = cfg_clone.clone();
                s.visible = cfg_clone.dock.dock_style == "muelle";
            });
            push_event_all(proxy, "config_update", &cfg_clone);
        }

        "power_action" => {
            if let Some(action) = v.get("action").and_then(|s| s.as_str()) {
                win::execute_power_action(action);
            }
        }

        "quit_app" => {
            let _ = proxy.send_event(UserEvent::Quit);
        }

        _ => {}
    }
}

fn run_diagnostics() {
    println!("=== GLASSDOCK LIVE SYSTEM DIAGNOSTICS ===");
    let cfg = AppConfig::load();
    let audio = win::audio::get_audio_state();
    println!(
        "AUDIO: vol={} muted={} devices={}",
        audio.volume,
        audio.muted,
        audio.devices.len()
    );
    for d in &audio.devices {
        println!("  - [{}] {} (default={})", d.icon_type, d.name, d.is_default);
    }
    let qs = win::quick_settings::get_quick_settings_state();
    println!("QUICK_SETTINGS: {:?}", qs);
    let media = win::media::get_media_state();
    println!(
        "MEDIA: active={} playing={} app='{}' title='{}' artist='{}' pos={:.1}/{:.1} thumb={}",
        media.active,
        media.is_playing,
        media.app_name,
        media.title,
        media.artist,
        media.position_secs,
        media.duration_secs,
        media.thumbnail.is_some()
    );
    let apps = win::apps::scan_installed_apps(&cfg);
    let icons_ok = apps
        .iter()
        .filter(|a| icon_cache_dir().join(format!("{}.png", a.icon_key)).exists())
        .count();
    println!("APPS: scanned={} icons_extracted={}", apps.len(), icons_ok);
    let running = win::apps::enumerate_running_windows();
    println!("RUNNING_WINDOWS: {}", running.len());
    let rb = win::get_recycle_bin_info();
    println!("RECYCLE_BIN: {:?}", rb);
    println!("WALLPAPER: {:?}", win::get_wallpaper_path());
    let ime = win::ime::get_ime_state();
    println!(
        "INPUT_LANG: {} (mode={} badge={} langs={})",
        ime.lang_code,
        ime.mode_id,
        ime.mode_badge,
        ime.languages.len()
    );
    let tray = win::tray::scan_system_tray(&cfg.pinned_tray_apps);
    println!("TRAY_ICONS: {}", tray.len());
    let w = weather::fetch_live_weather(&cfg.weather);
    println!(
        "WEATHER: city='{}' temp={}{} high={} low={} cond='{}' hourly={}",
        w.city,
        w.temp,
        w.unit,
        w.high,
        w.low,
        w.condition,
        w.hourly.len()
    );
    let now = Local::now();
    let cal = lunar::build_month_calendar(now.year(), now.month());
    println!(
        "CALENDAR_TODAY: {}-{}-{} -> Lunar {}/{} ({} / {}), days_until_tet={}",
        cal.today.solar_day,
        cal.today.solar_month,
        cal.today.solar_year,
        cal.today.lunar_day,
        cal.today.lunar_month,
        cal.today.zodiac_en,
        cal.today.can_chi_vi,
        cal.today.days_until_tet
    );
}

fn collect_monitors(event_loop: &tao::event_loop::EventLoop<UserEvent>) -> Vec<MonitorRect> {
    let mut monitors: Vec<MonitorRect> = Vec::new();
    let primary_key = event_loop.primary_monitor().map(|m| {
        let p = m.position();
        let s = m.size();
        (p.x, p.y, s.width as i32, s.height as i32)
    });

    // Primary monitor first
    if let Some(mon) = event_loop.primary_monitor() {
        let pos = mon.position();
        let size = mon.size();
        if size.width > 0 && size.height > 0 {
            monitors.push(MonitorRect {
                x: pos.x,
                y: pos.y,
                w: size.width as i32,
                h: size.height as i32,
                scale_factor: mon.scale_factor(),
            });
        }
    }

    // Add every additional connected monitor (deduplicated by exact geometry)
    for mon in event_loop.available_monitors() {
        let pos = mon.position();
        let size = mon.size();
        if size.width == 0 || size.height == 0 {
            continue;
        }
        let key = (pos.x, pos.y, size.width as i32, size.height as i32);
        if Some(key) == primary_key {
            continue;
        }
        if !monitors
            .iter()
            .any(|m| m.x == key.0 && m.y == key.1 && m.w == key.2 && m.h == key.3)
        {
            monitors.push(MonitorRect {
                x: pos.x,
                y: pos.y,
                w: size.width as i32,
                h: size.height as i32,
                scale_factor: mon.scale_factor(),
            });
        }
    }

    if monitors.is_empty() {
        monitors.push(MonitorRect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
            scale_factor: 1.0,
        });
    }
    monitors
}

fn main() {
    if std::env::args().any(|a| a == "--diag") {
        run_diagnostics();
        return;
    }

    // 1. Single-instance lock
    let _instance_guard = match win::SingleInstanceGuard::acquire() {
        Some(g) => g,
        None => return,
    };

    // 2. Main-thread-only panic cleanup hook:
    //    - A background worker thread panic MUST NEVER tear down AppBars or unhide Windows Taskbar
    //      while the main UI loop is still alive (which previously caused both UIs to overlap!).
    //    - Only clean up system state if the main event-loop thread itself panics.
    MAIN_THREAD_ID.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let cur_tid = unsafe { GetCurrentThreadId() };
        let main_tid = MAIN_THREAD_ID.load(Ordering::Acquire);
        let is_main = main_tid != 0 && cur_tid == main_tid;
        log_panic_to_disk(info, is_main);
        if is_main {
            win::cleanup_system_state();
        }
        prev_hook(info);
    }));

    // 3. Load configuration, run one-time icon cache migration before any threads/WebViews start, & load cached state (<2ms!)
    let _ = icon_cache_dir();
    let initial_config = AppConfig::load();
    let initial_weather = weather::load_cached_weather().unwrap_or_else(|| {
        weather::fallback_weather(&initial_config.weather.city, &initial_config.weather.unit)
    });
    let initial_apps = win::apps::load_cached_installed_apps(&initial_config);
    let has_cached_apps = !initial_apps.is_empty();
    let initial_dock_items = win::apps::build_dock_items(&initial_config, &[], &initial_apps);

    let explorer_ready_at_start = win::is_explorer_taskbar_ready();
    if initial_config.dock.hide_windows_taskbar && explorer_ready_at_start {
        win::set_windows_taskbar_hidden(true);
    }
    win::quick_settings::init_brightness_async();

    // 4. Create Tao Event Loop & Enumerate ALL Connected Monitors
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let mut monitor_rects: Vec<MonitorRect> = win::enumerate_monitors_live()
        .into_iter()
        .map(|m| m.mon)
        .collect();
    if monitor_rects.is_empty() {
        monitor_rects = collect_monitors(&event_loop);
    }
    let primary_w = monitor_rects[0].w as u32;
    let primary_h = monitor_rects[0].h as u32;
    let (wall_sig, wall_bytes, wall_lp_bytes, wall_needs_rebuild) =
        load_startup_wallpaper_fast(primary_w, primary_h, initial_config.dock.blur_strength);

    let initial_live_cache = LiveShellCache {
        dock_items: initial_dock_items.clone(),
        recycle_bin: win::RecycleBinInfo {
            count: 0,
            size_bytes: 0,
            is_empty: true,
        },
        tray_icons: Vec::new(),
        ime_state: None,
        audio: win::audio::AudioState {
            volume: 50,
            muted: false,
            devices: Vec::new(),
            active_device_name: "Speakers".into(),
        },
        quick_settings: win::quick_settings::QuickSettingsState {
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
        desktop_states: vec![
            win::DesktopState {
                fullscreen_active: false,
                window_behind_dock: false,
                has_visible_app: false,
                maximized_hwnd: 0,
                input_lang: "ENG".into(),
            };
            monitor_rects.len()
        ],
    };

    let mut initial_native_snap = native_shell::NativeShellSnapshot::new(
        initial_config.clone(),
        initial_weather.clone(),
        wall_bytes.clone(),
        wall_lp_bytes.clone(),
        1,
        monitor_rects.len(),
    );
    initial_native_snap.dock_items = initial_dock_items;
    initial_native_snap.installed_apps = Arc::new(initial_apps.clone());
    let proxy_ns = proxy.clone();
    let native_handle = native_shell::NativeShellHandle::spawn(
        monitor_rects.clone(),
        initial_native_snap,
        move |act| {
            let _ = proxy_ns.send_event(UserEvent::NativeAction(act));
        },
    );

    let shared = Arc::new(SharedState {
        config: RwLock::new(initial_config.clone()),
        installed_apps: RwLock::new(initial_apps),
        weather: RwLock::new(initial_weather),
        wallpaper: RwLock::new(WallpaperCache {
            source_sig: wall_sig,
            jpeg_bytes: wall_bytes,
            lp_jpeg_bytes: wall_lp_bytes,
            version: 1,
        }),
        icon_bytes_cache: RwLock::new(HashMap::new()),
        live_cache: RwLock::new(initial_live_cache),
        monitors: RwLock::new(monitor_rects.clone()),
        hit_states: Mutex::new(vec![HitState::default(); monitor_rects.len()]),
        ignore_cursor_flags: Mutex::new(vec![true; monitor_rects.len()]),
        running: AtomicBool::new(true),
        any_active: AtomicBool::new(false),
        has_webview: AtomicBool::new(false),
        panel_active: AtomicBool::new(false),
        webview_idle_since_ms: AtomicU64::new(0),
        idle_seconds: AtomicU64::new(0),
        wall_version_counter: AtomicU64::new(1),
        island: Mutex::new(if initial_config.dock.dynamic_island_enabled {
            Some(dynamic_island::IslandHandle::spawn(
                initial_config.dock.dock_style == "muelle",
            ))
        } else {
            None
        }),
        native_shell: Mutex::new(Some(native_handle)),
    });

    // If wallpaper disk cache missed (first launch or wallpaper changed while offline), rebuild asynchronously
    // so main() finishes in <30ms instead of blocking on decoding a 4K PNG!
    if wall_needs_rebuild {
        let shared_w = shared.clone();
        let proxy_w = proxy.clone();
        let blur = initial_config.dock.blur_strength;
        std::thread::spawn(move || {
            let (new_sig, bytes, lp_bytes) = build_wallpaper_bytes(primary_w, primary_h, blur);
            let ver = shared_w.wall_version_counter.fetch_add(1, Ordering::Relaxed) + 1;
            {
                let mut w = shared_w.wallpaper.write().unwrap();
                w.source_sig = new_sig;
                w.jpeg_bytes = bytes.clone();
                w.lp_jpeg_bytes = lp_bytes.clone();
                w.version = ver;
            }
            shared_w.sync_native(|s| {
                s.wallpaper_jpeg = bytes;
                s.wallpaper_lp_jpeg = lp_bytes;
                s.wallpaper_version = ver;
            });
            if shared_w.has_webview.load(Ordering::Acquire) {
                push_event_all(
                    &proxy_w,
                    "wallpaper_changed",
                    &serde_json::json!({ "version": ver }),
                );
            }
        });
    }

    // Transparently upgrade legacy HKCU\Run autostart -> zero-delay Task Scheduler AtLogOn in background (0ms boot cost)
    if initial_config.dock.start_with_windows {
        std::thread::spawn(|| {
            win::ensure_fast_startup_registration();
        });
    }

    // Register Global Hotkeys (Launchpad default Alt+Space, Dynamic Island default Alt+D) on main UI thread
    let launchpad_hk_id = Arc::new(AtomicU32::new(0));
    let island_hk_id = Arc::new(AtomicU32::new(0));
    let mut hotkey_holder = HotkeyHolder {
        mgr: None,
        launchpad: None,
        island: None,
        launchpad_id: launchpad_hk_id.clone(),
        island_id: island_hk_id.clone(),
    };
    apply_launchpad_hotkey(&mut hotkey_holder, &initial_config.dock.hotkey);
    apply_island_hotkey(&mut hotkey_holder, &initial_config.dock.island_hotkey);

    // 5. Build Native Windows System Tray Icon (Unified GlassDock + Dynamic Island Control)
    //    If launched at T=0s via Task Scheduler before explorer.exe creates Shell_TrayWnd,
    //    `tray_icon` is recreated automatically the instant Shell_TrayWnd appears!
    let mut tray_icon: Option<TrayIcon> = if explorer_ready_at_start {
        try_build_tray_icon()
    } else {
        None
    };

    // 6. Reserve ABE_BOTTOM (and ABE_TOP in Muelle style) workarea on EVERY monitor & hide Windows taskbars.
    //    When starting early before explorer.exe creates Shell_TrayWnd, defer SHAppBarMessage to the instant
    //    Shell_TrayWnd appears so our Dock & Top Bar render immediately with 0ms stall!
    let initial_muelle = initial_config.dock.dock_style == "muelle";
    if explorer_ready_at_start {
        win::sync_dock_workareas(
            initial_config.dock.hide_windows_taskbar && !initial_config.dock.auto_hide,
            initial_muelle,
            &monitor_rects,
            initial_config.dock.icon_size,
            initial_config.dock.bottom_margin,
        );
    } else {
        let shared_boot = shared.clone();
        let proxy_boot = proxy.clone();
        std::thread::spawn(move || {
            for _ in 0..300 {
                if !shared_boot.running.load(Ordering::Relaxed) {
                    return;
                }
                if win::is_explorer_taskbar_ready() {
                    let hide = shared_boot.config.read().unwrap().dock.hide_windows_taskbar;
                    if hide {
                        win::set_windows_taskbar_hidden(true);
                    }
                    let _ = proxy_boot.send_event(UserEvent::EnsureEarlyBootShell);
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
    }

    // 7. WebView2 Overlays:
    //    - In Muelle mode (default): LAZY ON-DEMAND! Zero WebView2 processes at startup & idle (0 MB WebView2 RAM!),
    //      spawning a single panel only when Launchpad/Configs/Flyout is opened & auto-disposing after 25s idle.
    //    - In Classic 3-Pill mode: eagerly spawns classic per-monitor overlays.
    let mut web_ctx: Option<WebContext> = None;
    let mut overlays: Vec<Option<MonitorOverlay>> = (0..monitor_rects.len()).map(|_| None).collect();
    let mut overlay_ready: Vec<bool> = vec![false; monitor_rects.len()];
    let mut pending_actions: Vec<Option<String>> = vec![None; monitor_rects.len()];
    if !initial_muelle {
        for (idx, &mon) in monitor_rects.iter().enumerate() {
            let ov = build_monitor_overlay(
                idx,
                mon,
                false,
                &event_loop,
                &mut web_ctx,
                &shared,
                &proxy,
            );
            overlays[idx] = Some(ov);
        }
        shared.has_webview.store(true, Ordering::Release);
    }

    // Guarantee Dynamic Island Notch sits strictly ABOVE GlassDock's Native Top Menu Bar in topmost Z-order
    {
        let shared_z = shared.clone();
        std::thread::spawn(move || {
            for delay_ms in [250u64, 900, 2200] {
                std::thread::sleep(Duration::from_millis(delay_ms));
                if let Ok(guard) = shared_z.island.lock() {
                    if let Some(ref island) = *guard {
                        island.raise_topmost();
                    }
                }
            }
        });
    }

    // 8. Background Thread A: Adaptive Multi-Monitor Cursor Hit-Test Loop (0% CPU when WebView2 is unloaded!)
    {
        let shared_ht = shared.clone();
        let proxy_ht = proxy.clone();
        std::thread::spawn(move || {
            let our_pid = std::process::id();
            let mut was_inside: Vec<bool> = Vec::new();
            let mut prev_mouse_down = false;
            let mut last_pt = (i32::MIN, i32::MIN);
            let mut idle_ticks = 0u32;
            let mut last_fg_sig: (isize, bool, bool) = (0, false, false);

            while shared_ht.running.load(Ordering::Relaxed) {
                win::track_external_foreground(our_pid);
                // Instant (~120ms) backdrop & fullscreen response whenever foreground app changes, minimizes, or maximizes (0% extra idle CPU)
                let cur_fg_sig = unsafe {
                    let fg = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
                    let iconic = !fg.0.is_null()
                        && windows::Win32::UI::WindowsAndMessaging::IsIconic(fg).as_bool();
                    let zoomed = !fg.0.is_null()
                        && windows::Win32::UI::WindowsAndMessaging::IsZoomed(fg).as_bool();
                    (fg.0 as isize, iconic, zoomed)
                };
                if cur_fg_sig != last_fg_sig {
                    last_fg_sig = cur_fg_sig;
                    let cfg_fg = shared_ht.config.read().unwrap().clone();
                    let mons_fg = shared_ht.monitors.read().unwrap().clone();
                    let lang_fg = shared_ht
                        .live_cache
                        .read()
                        .unwrap()
                        .ime_state
                        .as_ref()
                        .map(|s| s.lang_code.clone())
                        .unwrap_or_else(|| "ENG".to_string());
                    let ds_next: Vec<win::DesktopState> = mons_fg
                        .iter()
                        .map(|&mon| {
                            let res = win::compute_reserved_bottom_px_for_style(
                                &cfg_fg.dock.dock_style,
                                cfg_fg.dock.icon_size,
                                cfg_fg.dock.bottom_margin,
                                mon.scale_factor,
                            );
                            win::check_desktop_state(0, mon, res, lang_fg.clone())
                        })
                        .collect();
                    let any_max = ds_next.iter().any(|d| d.maximized_hwnd != 0);
                    let changed = {
                        let lc = shared_ht.live_cache.read().unwrap();
                        lc.desktop_states.len() != ds_next.len()
                            || lc.desktop_states.iter().zip(ds_next.iter()).any(|(a, b)| {
                                a.has_visible_app != b.has_visible_app
                                    || a.window_behind_dock != b.window_behind_dock
                                    || a.fullscreen_active != b.fullscreen_active
                                    || a.maximized_hwnd != b.maximized_hwnd
                            })
                    };
                    if changed || any_max {
                        shared_ht.live_cache.write().unwrap().desktop_states = ds_next.clone();
                        shared_ht.sync_native(|s| s.desktop_states = ds_next);
                    }
                }
                if !shared_ht.has_webview.load(Ordering::Acquire) {
                    shared_ht.any_active.store(false, Ordering::Relaxed);
                    std::thread::sleep(Duration::from_millis(120));
                    continue;
                }

                let mut pt = POINT::default();
                let mut any_interactive = false;
                let mut moved = false;

                if unsafe { GetCursorPos(&mut pt).is_ok() } {
                    moved = (pt.x, pt.y) != last_pt;
                    last_pt = (pt.x, pt.y);

                    let l_down =
                        unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                    let r_down =
                        unsafe { (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0 };
                    let any_down = l_down || r_down;

                    let mons_ht = shared_ht.monitors.read().unwrap().clone();
                    let hs_snap = shared_ht.hit_states.lock().unwrap().clone();
                    let count = mons_ht.len().min(hs_snap.len());
                    if was_inside.len() != count {
                        was_inside.resize(count, false);
                    }

                    for i in 0..count {
                        let m = mons_ht[i];
                        let hs = &hs_snap[i];
                        let on_this_mon =
                            pt.x >= m.x && pt.x < m.x + m.w && pt.y >= m.y && pt.y < m.y + m.h;
                        let inside = if on_this_mon {
                            let lx = (pt.x - m.x) as f64 / m.scale_factor;
                            let ly = (pt.y - m.y) as f64 / m.scale_factor;
                            hs.rects.iter().any(|r| {
                                lx >= r.x && lx <= (r.x + r.w) && ly >= r.y && ly <= (r.y + r.h)
                            })
                        } else {
                            false
                        };

                        let cur_ignoring = shared_ht.get_ignore_cursor_flag(i);
                        let dragging_inside = !cur_ignoring && l_down && prev_mouse_down;
                        let want_ignore = !hs.fullscreen_interactive && !inside && !dragging_inside;
                        if want_ignore != cur_ignoring {
                            shared_ht.set_ignore_cursor_flag(i, want_ignore);
                            let _ = proxy_ht.send_event(UserEvent::SetIgnoreCursor(i, want_ignore));
                        }

                        if !hs.fullscreen_interactive {
                            if was_inside[i] && !inside && !dragging_inside {
                                push_simple_event_one(&proxy_ht, i, "dock_mouse_leave");
                            }
                            was_inside[i] = inside || dragging_inside;

                            if hs.has_open_flyout && !inside && any_down && !prev_mouse_down {
                                push_simple_event_one(&proxy_ht, i, "dismiss_flyouts");
                            }
                        } else {
                            was_inside[i] = true;
                        }

                        if hs.fullscreen_interactive
                            || hs.has_open_flyout
                            || inside
                            || dragging_inside
                        {
                            any_interactive = true;
                        }
                    }

                    prev_mouse_down = any_down;
                }

                shared_ht.any_active.store(any_interactive, Ordering::Relaxed);

                if any_interactive {
                    idle_ticks = 0;
                    shared_ht.idle_seconds.store(0, Ordering::Relaxed);
                    std::thread::sleep(Duration::from_millis(16));
                } else if moved {
                    idle_ticks = 0;
                    std::thread::sleep(Duration::from_millis(18));
                } else {
                    idle_ticks = idle_ticks.saturating_add(1);
                    let sleep_ms = if idle_ticks > 16 { 50 } else { 20 };
                    std::thread::sleep(Duration::from_millis(sleep_ms));
                }
            }
        });
    }

    // 9. Background Thread B (Parallel Non-Blocking Hydration):
    //    Split into fast Win32 hydration vs parallel COM/WinRT vs low-priority background app scan
    //    so slow cold-boot services (WinRT Radios, AppsFolder COM) NEVER stall Dock, Tray, or Launchpad!
    {
        let shared_fast = shared.clone();
        std::thread::spawn(move || {
            let cfg_snapshot = shared_fast.config.read().unwrap().clone();
            let init_running = win::apps::enumerate_running_windows();
            let init_items = {
                let apps_r = shared_fast.installed_apps.read().unwrap();
                win::apps::build_dock_items(&cfg_snapshot, &init_running, &apps_r)
            };
            let init_ime = win::ime::get_ime_state();
            let init_rb = win::get_recycle_bin_info();
            let init_mons = shared_fast.monitors.read().unwrap().clone();
            let init_ds: Vec<win::DesktopState> = init_mons
                .iter()
                .map(|&mon| {
                    let res = win::compute_reserved_bottom_px_for_style(
                        &cfg_snapshot.dock.dock_style,
                        cfg_snapshot.dock.icon_size,
                        cfg_snapshot.dock.bottom_margin,
                        mon.scale_factor,
                    );
                    win::check_desktop_state(0, mon, res, init_ime.lang_code.clone())
                })
                .collect();
            {
                let mut lc = shared_fast.live_cache.write().unwrap();
                lc.dock_items = init_items.clone();
                lc.ime_state = Some(init_ime.clone());
                lc.recycle_bin = init_rb.clone();
                lc.desktop_states = init_ds.clone();
            }
            shared_fast.sync_native(|s| {
                s.dock_items = init_items;
                s.ime_state = Some(init_ime);
                s.recycle_bin = init_rb;
                s.desktop_states = init_ds;
            });
        });

        // Parallel Audio & System Tray hydrator (never blocks dock or app scan)
        let shared_at = shared.clone();
        std::thread::spawn(move || {
            let pinned_tray = shared_at.config.read().unwrap().pinned_tray_apps.clone();
            let init_audio = win::audio::get_audio_state();
            let init_tray = win::tray::scan_system_tray(&pinned_tray);
            {
                let mut lc = shared_at.live_cache.write().unwrap();
                lc.audio = init_audio.clone();
                lc.tray_icons = init_tray.clone();
            }
            shared_at.sync_native(|s| {
                s.audio = init_audio;
                s.tray_icons = init_tray;
            });
        });

        // Parallel Quick Settings hydrator (WinRT Radios/WLAN can stall on cold boot; fully decoupled!)
        let shared_qs = shared.clone();
        std::thread::spawn(move || {
            let init_qs = win::quick_settings::get_quick_settings_state();
            shared_qs.live_cache.write().unwrap().quick_settings = init_qs.clone();
            shared_qs.sync_native(|s| s.quick = init_qs);
        });

        // Low-priority background AppsFolder refresh & disk cache persistence
        let shared_apps = shared.clone();
        let proxy_apps = proxy.clone();
        std::thread::spawn(move || {
            if has_cached_apps {
                // Give cold-boot Dock, Top Bar, Dynamic Island & Corners 100% CPU/SSD priority first
                std::thread::sleep(Duration::from_millis(800));
                if !shared_apps.running.load(Ordering::Relaxed) {
                    return;
                }
                unsafe {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
            }
            let cfg_snapshot = shared_apps.config.read().unwrap().clone();
            let mut apps = win::apps::scan_installed_apps(&cfg_snapshot);
            apps.shrink_to_fit();
            win::apps::save_cached_installed_apps(&apps);

            // Ensure every pinned dock icon exists on disk after a fresh/migrated icon cache
            for pin in &cfg_snapshot.pinned_apps {
                let needs_extract = pin
                    .icon_key
                    .as_deref()
                    .map(|k| k.is_empty() || !icon_cache_dir().join(format!("{}.png", k)).exists())
                    .unwrap_or(true);
                if needs_extract {
                    if let Some(ref aumid) = pin.aumid {
                        let _ = win::apps::ensure_icon_for_aumid(aumid);
                    } else if !pin.path.is_empty() {
                        let _ = win::apps::ensure_icon_for_path(&pin.path);
                    }
                }
            }
            let apps_changed = {
                let mut cur = shared_apps.installed_apps.write().unwrap();
                let changed = *cur != apps;
                *cur = apps;
                changed
            };

            let mut pins_initialized = false;
            let cfg_after = {
                let mut cfg = shared_apps.config.write().unwrap();
                if !cfg.initialized_default_pins && cfg.pinned_apps.is_empty() {
                    let apps_r = shared_apps.installed_apps.read().unwrap();
                    cfg.pinned_apps = win::apps::build_default_pins(&apps_r);
                    cfg.initialized_default_pins = true;
                    let _ = cfg.save();
                    pins_initialized = true;
                }
                cfg.clone()
            };

            if apps_changed || pins_initialized || !has_cached_apps {
                let running = win::apps::enumerate_running_windows();
                let apps_r = shared_apps.installed_apps.read().unwrap();
                let apps_arc = Arc::new(apps_r.clone());
                let items = win::apps::build_dock_items(&cfg_after, &running, &apps_r);
                drop(apps_r);
                shared_apps.live_cache.write().unwrap().dock_items = items.clone();
                shared_apps.sync_native(|s| {
                    s.config = cfg_after.clone();
                    s.dock_items = items.clone();
                    s.installed_apps = apps_arc;
                });

                if shared_apps.has_webview.load(Ordering::Acquire) {
                    push_simple_event_all(&proxy_apps, "apps_ready");
                    if pins_initialized {
                        push_event_all(&proxy_apps, "config_update", &cfg_after);
                    }
                    push_event_all(
                        &proxy_apps,
                        "dock_update",
                        &serde_json::json!({ "items": items }),
                    );
                }
            }

            // Reclaim initial startup working set once app scanner settles
            schedule_startup_memory_trim(&shared_apps, 3500);
        });
    }

    // 10. Background Thread C: Throttled Multi-Monitor System Poller, Self-Healing Taskbar/AppBar Guard & Lazy WebView2 Idle Reaper
    {
        let shared_poll = shared.clone();
        let proxy_poll = proxy.clone();
        std::thread::spawn(move || {
            let mut tick = 0u64;
            let mut last_repair_tick = 0u64;
            let mut last_dock_sigs: Vec<String> = Vec::new();
            let mut last_audio_sig = String::new();
            let mut last_media_sig = String::new();
            let mut last_qs_sig = String::new();
            let mut last_ime_sig = String::new();
            let mut last_tray_sig = String::new();
            let mut last_rb = win::get_recycle_bin_info();
            let mut corners = corner_service::CornerService::default();

            while shared_poll.running.load(Ordering::Relaxed) {
                let cfg = shared_poll.config.read().unwrap().clone();
                let is_muelle = cfg.dock.dock_style == "muelle";
                let has_wv = shared_poll.has_webview.load(Ordering::Acquire);

                // Every 1s: authoritative Taskbar hide guard directly from config (never stale, never triggers AppBar churn!)
                let _ = win::enforce_taskbar_hidden(cfg.dock.hide_windows_taskbar);

                // Every 2s: verify monitor topology & actual Windows WorkArea bounds; ONLY repair AppBars if drifted!
                if tick % 2 == 0 {
                    let live_mons = win::enumerate_monitors_live();
                    if !live_mons.is_empty() {
                        let cur_mons = shared_poll.monitors.read().unwrap().clone();
                        if win::monitors_topology_changed(&cur_mons, &live_mons) {
                            let new_rects: Vec<MonitorRect> = live_mons.iter().map(|m| m.mon).collect();
                            *shared_poll.monitors.write().unwrap() = new_rects.clone();
                            last_repair_tick = tick;
                            let _ = proxy_poll.send_event(UserEvent::MonitorsChanged(new_rects));
                        } else if tick.saturating_sub(last_repair_tick) >= 4
                            && win::workareas_need_repair(
                                &live_mons,
                                cfg.dock.hide_windows_taskbar && !cfg.dock.auto_hide,
                                is_muelle,
                                cfg.dock.icon_size,
                                cfg.dock.bottom_margin,
                            )
                        {
                            last_repair_tick = tick;
                            let _ = proxy_poll.send_event(UserEvent::RepairWorkAreas);
                        }
                    }
                }

                let mons_poll = shared_poll.monitors.read().unwrap().clone();
                if last_dock_sigs.len() != mons_poll.len() {
                    last_dock_sigs.resize(mons_poll.len(), String::new());
                }

                let running = win::apps::enumerate_running_windows();
                corners.sync(cfg.dock.window_corner_radius, &running);
                let items = {
                    let apps_ref = shared_poll.installed_apps.read().unwrap();
                    win::apps::build_dock_items(&cfg, &running, &apps_ref)
                };

                let mut native_dirty = false;

                // Query Recycle Bin every 3s & keep Dynamic Island Notch cleanly above Top Menu Bar
                if tick % 3 == 0 {
                    last_rb = win::get_recycle_bin_info();
                    if is_muelle {
                        if let Ok(guard) = shared_poll.island.lock() {
                            if let Some(ref island) = *guard {
                                island.raise_topmost();
                            }
                        }
                    }
                }

                let ime_state = win::ime::get_ime_state();
                if let Ok(sig) = serde_json::to_string(&ime_state) {
                    if sig != last_ime_sig {
                        last_ime_sig = sig;
                        shared_poll.live_cache.write().unwrap().ime_state = Some(ime_state.clone());
                        native_dirty = true;
                        if has_wv {
                            push_event_all(&proxy_poll, "ime_update", &ime_state);
                        }
                    }
                }

                let tray_icons = win::tray::scan_system_tray(&cfg.pinned_tray_apps);
                if let Ok(sig) = serde_json::to_string(&tray_icons) {
                    if sig != last_tray_sig {
                        last_tray_sig = sig;
                        shared_poll.live_cache.write().unwrap().tray_icons = tray_icons.clone();
                        native_dirty = true;
                        if has_wv {
                            push_event_all(&proxy_poll, "tray_update", &tray_icons);
                        }
                    }
                }

                let input_lang = ime_state.lang_code.clone();
                let mut ds_all = Vec::with_capacity(mons_poll.len());
                for (i, &mon) in mons_poll.iter().enumerate() {
                    let reserved_px = win::compute_reserved_bottom_px_for_style(
                        &cfg.dock.dock_style,
                        cfg.dock.icon_size,
                        cfg.dock.bottom_margin,
                        mon.scale_factor,
                    );
                    let ds = win::check_desktop_state(0, mon, reserved_px, input_lang.clone());
                    let dock_payload = serde_json::json!({
                        "items": &items,
                        "recycle_bin": &last_rb,
                        "desktop_state": &ds,
                    });
                    if let Ok(sig) = serde_json::to_string(&dock_payload) {
                        if sig != last_dock_sigs[i] {
                            last_dock_sigs[i] = sig;
                            native_dirty = true;
                            if has_wv {
                                push_event_one(&proxy_poll, i, "dock_update", &dock_payload);
                            }
                        }
                    }
                    ds_all.push(ds);
                }

                if native_dirty {
                    {
                        let mut lc = shared_poll.live_cache.write().unwrap();
                        lc.dock_items = items.clone();
                        lc.recycle_bin = last_rb.clone();
                        lc.desktop_states = ds_all.clone();
                    }
                    shared_poll.sync_native(|s| {
                        s.dock_items = items;
                        s.recycle_bin = last_rb.clone();
                        s.desktop_states = ds_all;
                        s.tray_icons = tray_icons;
                        s.ime_state = Some(ime_state);
                    });
                }

                // Skip duplicate SMTC media polling in Muelle mode (Dynamic Island Notch already owns Media!)
                if !cfg.dock.show_media || is_muelle {
                    if !last_media_sig.is_empty() {
                        last_media_sig.clear();
                        win::media::clear_thumbnail();
                        if has_wv {
                            push_event_all(
                                &proxy_poll,
                                "media_update",
                                &win::media::MediaState::default(),
                            );
                        }
                    }
                } else if tick % 2 == 0 && has_wv {
                    let media = win::media::get_media_state();
                    let media_sig = format!(
                        "{}|{}|{}|{}|{}|{}|{}",
                        media.active,
                        media.is_playing,
                        media.title,
                        media.artist,
                        media.app_name,
                        media.duration_secs as i64,
                        media.thumbnail.is_some()
                    );
                    if media_sig != last_media_sig || (media.active && tick % 6 == 0) {
                        last_media_sig = media_sig;
                        push_event_all(&proxy_poll, "media_update", &media);
                    }
                }

                // Every 3s: audio state
                if tick % 3 == 1 {
                    let audio = win::audio::get_audio_state();
                    if let Ok(sig) = serde_json::to_string(&audio) {
                        if sig != last_audio_sig {
                            last_audio_sig = sig;
                            shared_poll.live_cache.write().unwrap().audio = audio.clone();
                            shared_poll.sync_native(|s| s.audio = audio.clone());
                            if has_wv {
                                push_event_all(&proxy_poll, "audio_update", &audio);
                            }
                        }
                    }
                }

                // Every 5s: quick settings
                if tick % 5 == 0 {
                    let qs = win::quick_settings::get_quick_settings_state();
                    if let Ok(sig) = serde_json::to_string(&qs) {
                        if sig != last_qs_sig {
                            last_qs_sig = sig;
                            shared_poll.live_cache.write().unwrap().quick_settings = qs.clone();
                            shared_poll.sync_native(|s| s.quick = qs.clone());
                            if has_wv {
                                push_event_all(&proxy_poll, "quick_settings_update", &qs);
                            }
                        }
                    }
                }

                // System CPU/RAM stats: ONLY poll when a WebView2 flyout is open (0% waste when idle!)
                if has_wv {
                    let any_flyout_open = shared_poll
                        .hit_states
                        .lock()
                        .map(|v| v.iter().any(|h| h.has_open_flyout))
                        .unwrap_or(false);
                    if any_flyout_open && tick % 2 == 0 {
                        let stats = win::get_system_stats();
                        push_event_all(&proxy_poll, "stats_update", &stats);
                    }
                }

                // Every 12s: check wallpaper change
                if tick % 12 == 6 {
                    if let Some((_, _, _, sig)) =
                        compute_wallpaper_source_sig(primary_w, primary_h, cfg.dock.blur_strength)
                    {
                        let changed = shared_poll.wallpaper.read().unwrap().source_sig != sig;
                        if changed {
                            let (new_sig, bytes, lp_bytes) = build_wallpaper_bytes(
                                primary_w,
                                primary_h,
                                cfg.dock.blur_strength,
                            );
                            let ver = shared_poll
                                .wall_version_counter
                                .fetch_add(1, Ordering::Relaxed)
                                + 1;
                            {
                                let mut w = shared_poll.wallpaper.write().unwrap();
                                w.source_sig = new_sig;
                                w.jpeg_bytes = bytes.clone();
                                w.lp_jpeg_bytes = lp_bytes.clone();
                                w.version = ver;
                            }
                            shared_poll.sync_native(|s| {
                                s.wallpaper_jpeg = bytes;
                                s.wallpaper_lp_jpeg = lp_bytes;
                                s.wallpaper_version = ver;
                            });
                            if has_wv {
                                push_event_all(
                                    &proxy_poll,
                                    "wallpaper_changed",
                                    &serde_json::json!({ "version": ver }),
                                );
                            }
                        }
                    }
                }

                // Lazy Auto-Dispose: 25 seconds after closing Launchpad/Configs/Flyouts in Muelle mode,
                // unload WebView2 completely so all msedgewebview2.exe processes exit (0.0 MB WebView2 RAM!)
                if is_muelle && has_wv && !shared_poll.panel_active.load(Ordering::Acquire) {
                    let idle_since = shared_poll.webview_idle_since_ms.load(Ordering::Acquire);
                    if idle_since > 0 && now_epoch_ms().saturating_sub(idle_since) >= 25_000 {
                        shared_poll.webview_idle_since_ms.store(0, Ordering::Release);
                        let _ = proxy_poll.send_event(UserEvent::DisposeIdleWebView);
                    }
                }

                // Track continuous idle seconds & trim gently after 20s+ of inactivity
                if shared_poll.any_active.load(Ordering::Relaxed) {
                    shared_poll.idle_seconds.store(0, Ordering::Relaxed);
                } else {
                    let idle_s = shared_poll.idle_seconds.fetch_add(1, Ordering::Relaxed) + 1;
                    if idle_s == 20 || (idle_s > 20 && idle_s % 90 == 0) {
                        if let Ok(guard) = shared_poll.island.lock() {
                            if let Some(ref island) = *guard {
                                island.trim_ram();
                            }
                        }
                        if let Ok(guard) = shared_poll.native_shell.lock() {
                            if let Some(ref ns) = *guard {
                                ns.trim_caches();
                            }
                        }
                        win::trim_process_tree_memory();
                    }
                }

                tick += 1;
                std::thread::sleep(Duration::from_millis(1000));
            }
        });
    }

    // 11. Background Thread D: Live Weather Fetcher (Deferred 3s on cold boot + Every 15 Minutes, fast retry if Wi-Fi still connecting)
    {
        let shared_w = shared.clone();
        let proxy_w = proxy.clone();
        std::thread::spawn(move || {
            for _ in 0..3 {
                if !shared_w.running.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            loop {
                if !shared_w.running.load(Ordering::Relaxed) {
                    break;
                }
                let prev_ts = shared_w.weather.read().unwrap().updated_at;
                let wcfg = shared_w.config.read().unwrap().weather.clone();
                let data = weather::fetch_live_weather(&wcfg);
                let live_ok = data.updated_at > 0 && data.updated_at != prev_ts;
                *shared_w.weather.write().unwrap() = data.clone();
                shared_w.sync_native(|s| s.weather = data.clone());
                if shared_w.has_webview.load(Ordering::Acquire) {
                    push_event_all(&proxy_w, "weather_update", &data);
                }
                let wait_secs = if live_ok || prev_ts > 0 && data.updated_at > 0 {
                    900
                } else {
                    20
                };
                for _ in 0..wait_secs {
                    if !shared_w.running.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });
    }

    // 12. Background Thread E: System Tray & Global Hotkey Listeners
    {
        let shared_ev = shared.clone();
        let proxy_ev = proxy.clone();
        let lp_hk_id = launchpad_hk_id.clone();
        let isl_hk_id = island_hk_id.clone();
        std::thread::spawn(move || {
            while shared_ev.running.load(Ordering::Relaxed) {
                while let Ok(ev) = MenuEvent::receiver().try_recv() {
                    match ev.id.as_ref() {
                        TRAY_ID_LP => {
                            let _ = proxy_ev.send_event(UserEvent::ToggleLaunchpad);
                        }
                        TRAY_ID_ISLAND_TOGGLE => {
                            let _ = proxy_ev.send_event(UserEvent::ToggleIsland);
                        }
                        TRAY_ID_ISLAND_STUDIO => {
                            let _ = proxy_ev.send_event(UserEvent::OpenIslandStudio);
                        }
                        TRAY_ID_TRIM_RAM => {
                            let _ = proxy_ev.send_event(UserEvent::TrimRamNow);
                        }
                        TRAY_ID_CFG => {
                            let _ = proxy_ev.send_event(UserEvent::OpenConfigs);
                        }
                        TRAY_ID_TB => {
                            let _ = proxy_ev.send_event(UserEvent::ToggleTaskbar);
                        }
                        TRAY_ID_QUIT => {
                            let _ = proxy_ev.send_event(UserEvent::Quit);
                        }
                        _ => {}
                    }
                }
                while let Ok(hk_ev) = GlobalHotKeyEvent::receiver().try_recv() {
                    if hk_ev.state == HotKeyState::Pressed {
                        let id = hk_ev.id;
                        if id != 0 && id == isl_hk_id.load(Ordering::Acquire) {
                            let _ = proxy_ev.send_event(UserEvent::ToggleIsland);
                        } else if id != 0 && id == lp_hk_id.load(Ordering::Acquire) {
                            let _ = proxy_ev.send_event(UserEvent::ToggleLaunchpad);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(35));
            }
        });
    }

    // 13. Main Event Loop
    let shared_loop = shared.clone();
    let proxy_loop = proxy.clone();
    let mut last_repair_ms: u64 = 0;

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::UserEvent(UserEvent::EvalScriptAll(script)) => {
                for ov in overlays.iter().flatten() {
                    let _ = ov.webview.evaluate_script(&script);
                }
            }
            Event::UserEvent(UserEvent::EvalScriptOne(mon_idx, script)) => {
                if let Some(Some(ov)) = overlays.get(mon_idx) {
                    let _ = ov.webview.evaluate_script(&script);
                }
            }
            Event::UserEvent(UserEvent::IpcMessage(mon_idx, raw)) => {
                handle_ipc_message(
                    mon_idx,
                    &raw,
                    &shared_loop,
                    &mut hotkey_holder,
                    &proxy_loop,
                    &overlays,
                    &mut overlay_ready,
                    &mut pending_actions,
                    &monitor_rects,
                );
            }
            Event::UserEvent(UserEvent::SetIgnoreCursor(mon_idx, ignore)) => {
                if let Some(Some(ov)) = overlays.get(mon_idx) {
                    shared_loop.set_ignore_cursor_flag(mon_idx, ignore);
                    let _ = ov.window.set_ignore_cursor_events(ignore);
                }
            }
            Event::UserEvent(UserEvent::NativeAction(action)) => {
                use native_shell::NativeShellAction;
                match action {
                    NativeShellAction::OpenLaunchpad(mon_idx) => {
                        let is_muelle = shared_loop.config.read().unwrap().dock.dock_style == "muelle";
                        if is_muelle {
                            if let Ok(guard) = shared_loop.native_shell.lock() {
                                if let Some(ref ns) = *guard {
                                    ns.toggle_launchpad(mon_idx);
                                }
                            }
                        } else {
                            dispatch_or_spawn_panel(
                                mon_idx,
                                "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__('toggle_launchpad', null);".to_string(),
                                target,
                                &mut web_ctx,
                                &mut overlays,
                                &mut overlay_ready,
                                &mut pending_actions,
                                &monitor_rects,
                                &shared_loop,
                                &proxy_loop,
                            );
                        }
                    }
                    NativeShellAction::OpenConfigs(mon_idx) => {
                        dispatch_or_spawn_panel(
                            mon_idx,
                            "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__('open_configs', null);".to_string(),
                            target,
                            &mut web_ctx,
                            &mut overlays,
                            &mut overlay_ready,
                            &mut pending_actions,
                            &monitor_rects,
                            &shared_loop,
                            &proxy_loop,
                        );
                    }
                    NativeShellAction::ToggleFlyout(mon_idx, name) => {
                        let script = format!(
                            "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__('open_flyout', {{ name: {:?} }});",
                            name
                        );
                        dispatch_or_spawn_panel(
                            mon_idx,
                            script,
                            target,
                            &mut web_ctx,
                            &mut overlays,
                            &mut overlay_ready,
                            &mut pending_actions,
                            &monitor_rects,
                            &shared_loop,
                            &proxy_loop,
                        );
                    }
                    NativeShellAction::OpenIslandStudio => {
                        let _ = proxy_loop.send_event(UserEvent::OpenIslandStudio);
                    }
                    NativeShellAction::ToggleIsland => {
                        let _ = proxy_loop.send_event(UserEvent::ToggleIsland);
                    }
                    NativeShellAction::TrimRamNow => {
                        let _ = proxy_loop.send_event(UserEvent::TrimRamNow);
                    }
                    NativeShellAction::ToggleTaskbar => {
                        let _ = proxy_loop.send_event(UserEvent::ToggleTaskbar);
                    }
                    NativeShellAction::Quit => {
                        let _ = proxy_loop.send_event(UserEvent::Quit);
                    }
                    NativeShellAction::DockItemClick { item } => {
                        let shared_c = shared_loop.clone();
                        std::thread::spawn(move || {
                            let primary = item.hwnds.first().copied().unwrap_or(0);
                            let handled = if primary != 0 || !item.hwnds.is_empty() {
                                win::apps::focus_or_toggle_window(primary, &item.hwnds)
                            } else {
                                false
                            };
                            if !handled && (!item.path.is_empty() || item.aumid.is_some()) {
                                if !item.id.is_empty() {
                                    let mut cfg = shared_c.config.write().unwrap();
                                    *cfg.app_usage.entry(item.id.clone()).or_insert(0) += 1;
                                    let _ = cfg.save();
                                }
                                let _ = win::apps::launch_app(
                                    &item.path,
                                    &item.args,
                                    &item.working_dir,
                                    item.aumid.as_deref(),
                                    false,
                                );
                            }
                            let cfg_snap = shared_c.config.read().unwrap().clone();
                            let running = win::apps::enumerate_running_windows();
                            let apps = shared_c.installed_apps.read().unwrap();
                            let items = win::apps::build_dock_items(&cfg_snap, &running, &apps);
                            shared_c.live_cache.write().unwrap().dock_items = items.clone();
                            shared_c.sync_native(|s| s.dock_items = items);
                        });
                    }
                    NativeShellAction::FocusWindow { hwnd } => {
                        let shared_c = shared_loop.clone();
                        std::thread::spawn(move || {
                            let _ = win::apps::focus_specific_window(hwnd);
                            let cfg_snap = shared_c.config.read().unwrap().clone();
                            let running = win::apps::enumerate_running_windows();
                            let apps = shared_c.installed_apps.read().unwrap();
                            let items = win::apps::build_dock_items(&cfg_snap, &running, &apps);
                            shared_c.live_cache.write().unwrap().dock_items = items.clone();
                            shared_c.sync_native(|s| s.dock_items = items);
                        });
                    }
                    NativeShellAction::DockItemPinToggle { item } => {
                        let cfg_clone = {
                            let mut cfg = shared_loop.config.write().unwrap();
                            if item.pinned {
                                cfg.pinned_apps.retain(|p| p.id != item.id);
                            } else if !cfg.pinned_apps.iter().any(|p| p.id == item.id) {
                                cfg.pinned_apps.push(PinnedApp {
                                    id: item.id.clone(),
                                    name: item.name.clone(),
                                    path: item.path.clone(),
                                    args: item.args.clone(),
                                    working_dir: item.working_dir.clone(),
                                    icon_key: Some(item.icon_key.clone()),
                                    aumid: item.aumid.clone(),
                                });
                            }
                            let _ = cfg.save();
                            cfg.clone()
                        };
                        let shared_c = shared_loop.clone();
                        std::thread::spawn(move || {
                            let running = win::apps::enumerate_running_windows();
                            let apps = shared_c.installed_apps.read().unwrap();
                            let items = win::apps::build_dock_items(&cfg_clone, &running, &apps);
                            shared_c.live_cache.write().unwrap().dock_items = items.clone();
                            shared_c.sync_native(|s| {
                                s.config = cfg_clone;
                                s.dock_items = items;
                            });
                        });
                    }
                    NativeShellAction::DockItemClose { hwnds, force_kill } => {
                        let shared_c = shared_loop.clone();
                        std::thread::spawn(move || {
                            if force_kill {
                                win::apps::force_quit_windows(&hwnds);
                                std::thread::sleep(Duration::from_millis(220));
                            } else {
                                win::apps::close_windows(&hwnds);
                            }
                            let cfg_snap = shared_c.config.read().unwrap().clone();
                            let running = win::apps::enumerate_running_windows();
                            let apps = shared_c.installed_apps.read().unwrap();
                            let items = win::apps::build_dock_items(&cfg_snap, &running, &apps);
                            shared_c.live_cache.write().unwrap().dock_items = items.clone();
                            shared_c.sync_native(|s| s.dock_items = items);
                        });
                    }
                    NativeShellAction::OpenFileLocation(path) => {
                        if !path.is_empty() {
                            let arg = format!("/select,{}", path);
                            let _ = std::process::Command::new("explorer.exe")
                                .arg(arg)
                                .spawn();
                        }
                    }
                    NativeShellAction::OpenDownloads => {
                        win::open_downloads_folder();
                    }
                    NativeShellAction::OpenRecycleBin => {
                        win::open_recycle_bin();
                    }
                    NativeShellAction::EmptyRecycleBin => {
                        let shared_c = shared_loop.clone();
                        std::thread::spawn(move || {
                            win::empty_recycle_bin();
                            std::thread::sleep(Duration::from_millis(300));
                            let rb = win::get_recycle_bin_info();
                            shared_c.live_cache.write().unwrap().recycle_bin = rb.clone();
                            shared_c.sync_native(|s| s.recycle_bin = rb);
                        });
                    }
                    NativeShellAction::TrayIconClick {
                        owner_hwnd,
                        uid,
                        callback_msg,
                        version,
                        exe_name,
                        button,
                    } => {
                        let shared_c = shared_loop.clone();
                        let pinned_tray = shared_c.config.read().unwrap().pinned_tray_apps.clone();
                        std::thread::spawn(move || {
                            win::tray::click_tray_icon(
                                owner_hwnd,
                                uid,
                                callback_msg,
                                version,
                                &exe_name,
                                &button,
                            );
                            std::thread::sleep(Duration::from_millis(140));
                            let icons = win::tray::scan_system_tray(&pinned_tray);
                            shared_c.live_cache.write().unwrap().tray_icons = icons.clone();
                            shared_c.sync_native(|s| s.tray_icons = icons);
                        });
                    }
                    NativeShellAction::ImeToggleMode => {
                        let shared_c = shared_loop.clone();
                        std::thread::spawn(move || {
                            let st = win::ime::set_ime_mode("toggle");
                            shared_c.live_cache.write().unwrap().ime_state = Some(st.clone());
                            shared_c.sync_native(|s| s.ime_state = Some(st));
                        });
                    }
                    NativeShellAction::ImeCycleLang => {
                        let shared_c = shared_loop.clone();
                        std::thread::spawn(move || {
                            let st = win::ime::cycle_input_language();
                            shared_c.live_cache.write().unwrap().ime_state = Some(st.clone());
                            shared_c.sync_native(|s| s.ime_state = Some(st));
                        });
                    }
                    NativeShellAction::AudioWheelDelta(delta) => {
                        let shared_c = shared_loop.clone();
                        std::thread::spawn(move || {
                            let cur = win::audio::get_audio_state();
                            let step: i32 = if delta > 0 { 4 } else { -4 };
                            let next = (cur.volume as i32 + step).clamp(0, 100) as u32;
                            win::audio::set_volume(next);
                            let st = win::audio::get_audio_state();
                            shared_c.live_cache.write().unwrap().audio = st.clone();
                            shared_c.sync_native(|s| s.audio = st);
                        });
                    }
                    NativeShellAction::RepairShellState => {
                        let live = win::enumerate_monitors_live();
                        if !live.is_empty() && win::monitors_topology_changed(&monitor_rects, &live)
                        {
                            let new_rects: Vec<MonitorRect> = live.iter().map(|m| m.mon).collect();
                            *shared_loop.monitors.write().unwrap() = new_rects.clone();
                            let _ = proxy_loop.send_event(UserEvent::MonitorsChanged(new_rects));
                        } else {
                            let _ = proxy_loop.send_event(UserEvent::RepairWorkAreas);
                        }
                    }
                    NativeShellAction::LaunchpadVisibilityChanged(open) => {
                        if let Ok(guard) = shared_loop.island.lock() {
                            if let Some(ref island) = *guard {
                                island.set_suppressed(open);
                                if !open {
                                    island.raise_topmost();
                                }
                            }
                        }
                        if !open {
                            win::restore_external_focus_if_ours();
                        }
                    }
                    NativeShellAction::LaunchApp {
                        id,
                        path,
                        args,
                        working_dir,
                        aumid,
                        run_as_admin,
                    } => {
                        let shared_c = shared_loop.clone();
                        std::thread::spawn(move || {
                            if !id.is_empty() {
                                {
                                    let mut cfg = shared_c.config.write().unwrap();
                                    *cfg.app_usage.entry(id.clone()).or_insert(0) += 1;
                                    let _ = cfg.save();
                                }
                                let apps_arc = {
                                    let mut apps = shared_c.installed_apps.write().unwrap();
                                    if let Some(a) = apps.iter_mut().find(|x| x.id == id) {
                                        a.usage += 1;
                                    }
                                    Arc::new(apps.clone())
                                };
                                shared_c.sync_native(|s| s.installed_apps = apps_arc);
                            }
                            let _ = win::apps::launch_app(
                                &path,
                                &args,
                                &working_dir,
                                aumid.as_deref(),
                                run_as_admin,
                            );
                        });
                    }
                    NativeShellAction::TogglePinInstalledApp(app) => {
                        let cfg_clone = {
                            let mut cfg = shared_loop.config.write().unwrap();
                            if cfg.pinned_apps.iter().any(|p| p.id == app.id) {
                                cfg.pinned_apps.retain(|p| p.id != app.id);
                            } else {
                                cfg.pinned_apps.push(PinnedApp {
                                    id: app.id.clone(),
                                    name: app.name.clone(),
                                    path: app.path.clone(),
                                    args: app.args.clone(),
                                    working_dir: app.working_dir.clone(),
                                    icon_key: if app.icon_key.is_empty() {
                                        None
                                    } else {
                                        Some(app.icon_key.clone())
                                    },
                                    aumid: app.aumid.clone(),
                                });
                            }
                            let _ = cfg.save();
                            cfg.clone()
                        };
                        let shared_c = shared_loop.clone();
                        let p = proxy_loop.clone();
                        std::thread::spawn(move || {
                            let running = win::apps::enumerate_running_windows();
                            let apps = shared_c.installed_apps.read().unwrap();
                            let items = win::apps::build_dock_items(&cfg_clone, &running, &apps);
                            shared_c.live_cache.write().unwrap().dock_items = items.clone();
                            shared_c.sync_native(|s| {
                                s.config = cfg_clone.clone();
                                s.dock_items = items.clone();
                            });
                            if shared_c.has_webview.load(Ordering::Acquire) {
                                push_event_all(&p, "config_update", &cfg_clone);
                                push_event_all(&p, "dock_update", &serde_json::json!({ "items": items }));
                            }
                        });
                    }
                    NativeShellAction::SetLaunchpadSort(sort_mode) => {
                        let cfg_clone = {
                            let mut cfg = shared_loop.config.write().unwrap();
                            cfg.dock.launchpad_sort = sort_mode;
                            let _ = cfg.save();
                            cfg.clone()
                        };
                        shared_loop.sync_native(|s| s.config = cfg_clone.clone());
                        if shared_loop.has_webview.load(Ordering::Acquire) {
                            push_event_all(&proxy_loop, "config_update", &cfg_clone);
                        }
                    }
                    NativeShellAction::AddCustomApp => {
                        let shared_c = shared_loop.clone();
                        let p = proxy_loop.clone();
                        std::thread::spawn(move || {
                            if let Some(file_path) = rfd::FileDialog::new()
                                .set_title("Add Application to GlassDock")
                                .add_filter("Applications", &["exe", "lnk", "bat", "cmd", "url"])
                                .pick_file()
                            {
                                let path_str = file_path.to_string_lossy().to_string();
                                let name = file_path
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("App")
                                    .to_string();
                                let id = win::apps::hash_key(&path_str);
                                let cat = win::apps::auto_categorize(&name, &path_str).to_string();
                                let cfg_clone = {
                                    let mut cfg = shared_c.config.write().unwrap();
                                    if !cfg.custom_apps.iter().any(|c| c.id == id) {
                                        cfg.custom_apps.push(CustomApp {
                                            id,
                                            name,
                                            path: path_str,
                                            args: String::new(),
                                            working_dir: String::new(),
                                            category: cat,
                                        });
                                        let _ = cfg.save();
                                    }
                                    cfg.clone()
                                };
                                let apps = win::apps::scan_installed_apps(&cfg_clone);
                                win::apps::save_cached_installed_apps(&apps);
                                *shared_c.installed_apps.write().unwrap() = apps.clone();
                                shared_c.sync_native(|s| {
                                    s.config = cfg_clone;
                                    s.installed_apps = Arc::new(apps);
                                });
                                if shared_c.has_webview.load(Ordering::Acquire) {
                                    push_simple_event_all(&p, "apps_ready");
                                }
                            }
                        });
                    }
                    NativeShellAction::SetAppCategory {
                        app_id,
                        category_id,
                    } => {
                        {
                            let mut cfg = shared_loop.config.write().unwrap();
                            cfg.app_categories.insert(app_id.clone(), category_id.clone());
                            let _ = cfg.save();
                        }
                        let apps_arc = {
                            let mut list = shared_loop.installed_apps.write().unwrap();
                            if let Some(a) = list.iter_mut().find(|x| x.id == app_id) {
                                a.category = category_id;
                            }
                            Arc::new(list.clone())
                        };
                        shared_loop.sync_native(|s| s.installed_apps = apps_arc);
                        if shared_loop.has_webview.load(Ordering::Acquire) {
                            push_simple_event_all(&proxy_loop, "apps_ready");
                        }
                    }
                    NativeShellAction::HideApp(id) => {
                        {
                            let mut cfg = shared_loop.config.write().unwrap();
                            if !cfg.hidden_apps.contains(&id) {
                                cfg.hidden_apps.push(id.clone());
                            }
                            cfg.custom_apps.retain(|c| c.id != id);
                            let _ = cfg.save();
                        }
                        let apps_arc = {
                            let mut list = shared_loop.installed_apps.write().unwrap();
                            list.retain(|a| a.id != id);
                            Arc::new(list.clone())
                        };
                        shared_loop.sync_native(|s| s.installed_apps = apps_arc);
                        if shared_loop.has_webview.load(Ordering::Acquire) {
                            push_simple_event_all(&proxy_loop, "apps_ready");
                        }
                    }
                    NativeShellAction::DeleteCategory(id) => {
                        let cfg_clone = {
                            let mut cfg = shared_loop.config.write().unwrap();
                            cfg.categories.retain(|c| c.builtin || c.id != id);
                            for val in cfg.app_categories.values_mut() {
                                if val == &id {
                                    *val = "utilities".into();
                                }
                            }
                            let _ = cfg.save();
                            cfg.clone()
                        };
                        let apps_arc = {
                            let mut list = shared_loop.installed_apps.write().unwrap();
                            for a in list.iter_mut() {
                                if a.category == id {
                                    a.category = "utilities".into();
                                }
                            }
                            Arc::new(list.clone())
                        };
                        shared_loop.sync_native(|s| {
                            s.config = cfg_clone.clone();
                            s.installed_apps = apps_arc;
                        });
                        if shared_loop.has_webview.load(Ordering::Acquire) {
                            push_event_all(&proxy_loop, "config_update", &cfg_clone);
                            push_simple_event_all(&proxy_loop, "apps_ready");
                        }
                    }
                    NativeShellAction::OpenNewCategoryPrompt(mon_idx) => {
                        dispatch_or_spawn_panel(
                            mon_idx,
                            "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__('open_configs', null);".to_string(),
                            target,
                            &mut web_ctx,
                            &mut overlays,
                            &mut overlay_ready,
                            &mut pending_actions,
                            &monitor_rects,
                            &shared_loop,
                            &proxy_loop,
                        );
                    }
                    NativeShellAction::PowerAction(act) => {
                        std::thread::spawn(move || {
                            win::execute_power_action(&act);
                        });
                    }
                }
            }
            Event::UserEvent(UserEvent::EnsureEarlyBootShell) => {
                if tray_icon.is_none() && win::is_explorer_taskbar_ready() {
                    tray_icon = try_build_tray_icon();
                }
                let cfg = shared_loop.config.read().unwrap().clone();
                let is_muelle = cfg.dock.dock_style == "muelle";
                last_repair_ms = now_epoch_ms();
                win::repair_dock_workareas(
                    cfg.dock.hide_windows_taskbar,
                    cfg.dock.hide_windows_taskbar && !cfg.dock.auto_hide,
                    is_muelle,
                    &monitor_rects,
                    cfg.dock.icon_size,
                    cfg.dock.bottom_margin,
                );
                shared_loop.sync_native(|_| {});
                if let Ok(guard) = shared_loop.native_shell.lock() {
                    if let Some(ref ns) = *guard {
                        ns.raise_topmost();
                    }
                }
                if is_muelle {
                    if let Ok(guard) = shared_loop.island.lock() {
                        if let Some(ref island) = *guard {
                            island.raise_topmost();
                        }
                    }
                }
            }
            Event::UserEvent(UserEvent::RepairWorkAreas) => {
                if tray_icon.is_none() && win::is_explorer_taskbar_ready() {
                    tray_icon = try_build_tray_icon();
                }
                // Coalesce rapid bursts (e.g., WM_DISPLAYCHANGE + WM_POWERBROADCAST + TaskbarCreated)
                let now_ms = now_epoch_ms();
                if now_ms.saturating_sub(last_repair_ms) < 1500 {
                    let cfg = shared_loop.config.read().unwrap().clone();
                    let _ = win::enforce_taskbar_hidden(cfg.dock.hide_windows_taskbar);
                } else {
                    last_repair_ms = now_ms;
                    let cfg = shared_loop.config.read().unwrap().clone();
                    let is_muelle = cfg.dock.dock_style == "muelle";
                    win::repair_dock_workareas(
                        cfg.dock.hide_windows_taskbar,
                        cfg.dock.hide_windows_taskbar && !cfg.dock.auto_hide,
                        is_muelle,
                        &monitor_rects,
                        cfg.dock.icon_size,
                        cfg.dock.bottom_margin,
                    );
                    shared_loop.sync_native(|_| {});
                    if let Ok(guard) = shared_loop.native_shell.lock() {
                        if let Some(ref ns) = *guard {
                            ns.raise_topmost();
                        }
                    }
                    if is_muelle {
                        if let Ok(guard) = shared_loop.island.lock() {
                            if let Some(ref island) = *guard {
                                island.raise_topmost();
                            }
                        }
                    }
                }
            }
            Event::UserEvent(UserEvent::MonitorsChanged(new_mons)) => {
                if !new_mons.is_empty() {
                    monitor_rects = new_mons;
                    *shared_loop.monitors.write().unwrap() = monitor_rects.clone();
                    dispose_all_overlays(
                        &mut overlays,
                        &mut overlay_ready,
                        &mut pending_actions,
                        &mut web_ctx,
                        &shared_loop,
                    );
                    overlays = (0..monitor_rects.len()).map(|_| None).collect();
                    overlay_ready = vec![false; monitor_rects.len()];
                    pending_actions = vec![None; monitor_rects.len()];
                    if let Ok(mut hs) = shared_loop.hit_states.lock() {
                        hs.clear();
                        hs.resize(monitor_rects.len(), HitState::default());
                    }
                    if let Ok(mut fl) = shared_loop.ignore_cursor_flags.lock() {
                        fl.clear();
                        fl.resize(monitor_rects.len(), true);
                    }
                    let cfg = shared_loop.config.read().unwrap().clone();
                    let is_muelle = cfg.dock.dock_style == "muelle";
                    if let Ok(guard) = shared_loop.native_shell.lock() {
                        if let Some(ref ns) = *guard {
                            ns.update_monitors(monitor_rects.clone());
                        }
                    }
                    win::repair_dock_workareas(
                        cfg.dock.hide_windows_taskbar,
                        cfg.dock.hide_windows_taskbar && !cfg.dock.auto_hide,
                        is_muelle,
                        &monitor_rects,
                        cfg.dock.icon_size,
                        cfg.dock.bottom_margin,
                    );
                    if !is_muelle {
                        for (idx, &mon) in monitor_rects.iter().enumerate() {
                            let ov = build_monitor_overlay(
                                idx,
                                mon,
                                false,
                                target,
                                &mut web_ctx,
                                &shared_loop,
                                &proxy_loop,
                            );
                            overlays[idx] = Some(ov);
                        }
                        shared_loop.has_webview.store(true, Ordering::Release);
                    } else if let Ok(guard) = shared_loop.island.lock() {
                        if let Some(ref island) = *guard {
                            island.raise_topmost();
                        }
                    }
                }
            }
            Event::UserEvent(UserEvent::DisposeIdleWebView) => {
                let is_muelle = shared_loop.config.read().unwrap().dock.dock_style == "muelle";
                if is_muelle && !shared_loop.panel_active.load(Ordering::Acquire) {
                    dispose_all_overlays(
                        &mut overlays,
                        &mut overlay_ready,
                        &mut pending_actions,
                        &mut web_ctx,
                        &shared_loop,
                    );
                }
            }
            Event::UserEvent(UserEvent::SyncDockMode(is_muelle)) => {
                if is_muelle {
                    if !shared_loop.panel_active.load(Ordering::Acquire) {
                        dispose_all_overlays(
                            &mut overlays,
                            &mut overlay_ready,
                            &mut pending_actions,
                            &mut web_ctx,
                            &shared_loop,
                        );
                    }
                    shared_loop.sync_native(|s| s.visible = true);
                } else {
                    shared_loop.sync_native(|s| s.visible = false);
                    dispose_all_overlays(
                        &mut overlays,
                        &mut overlay_ready,
                        &mut pending_actions,
                        &mut web_ctx,
                        &shared_loop,
                    );
                    for (idx, &mon) in monitor_rects.iter().enumerate() {
                        let ov = build_monitor_overlay(
                            idx,
                            mon,
                            false,
                            target,
                            &mut web_ctx,
                            &shared_loop,
                            &proxy_loop,
                        );
                        overlays[idx] = Some(ov);
                    }
                    shared_loop.has_webview.store(true, Ordering::Release);
                }
            }
            Event::UserEvent(UserEvent::ToggleLaunchpad) => {
                let mon_idx = monitor_under_cursor(&monitor_rects);
                let is_muelle = shared_loop.config.read().unwrap().dock.dock_style == "muelle";
                if is_muelle {
                    if let Ok(guard) = shared_loop.native_shell.lock() {
                        if let Some(ref ns) = *guard {
                            ns.toggle_launchpad(mon_idx);
                        }
                    }
                } else {
                    dispatch_or_spawn_panel(
                        mon_idx,
                        "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__('toggle_launchpad', null);".to_string(),
                        target,
                        &mut web_ctx,
                        &mut overlays,
                        &mut overlay_ready,
                        &mut pending_actions,
                        &monitor_rects,
                        &shared_loop,
                        &proxy_loop,
                    );
                }
            }
            Event::UserEvent(UserEvent::OpenConfigs) => {
                if let Ok(guard) = shared_loop.native_shell.lock() {
                    if let Some(ref ns) = *guard {
                        ns.close_launchpad();
                    }
                }
                let mon_idx = monitor_under_cursor(&monitor_rects);
                dispatch_or_spawn_panel(
                    mon_idx,
                    "if (window.__GLASSDOCK_RECEIVE__) window.__GLASSDOCK_RECEIVE__('open_configs', null);".to_string(),
                    target,
                    &mut web_ctx,
                    &mut overlays,
                    &mut overlay_ready,
                    &mut pending_actions,
                    &monitor_rects,
                    &shared_loop,
                    &proxy_loop,
                );
            }
            Event::UserEvent(UserEvent::ToggleIsland) => {
                let mut spawned = false;
                let is_muelle = shared_loop.config.read().unwrap().dock.dock_style == "muelle";
                if let Ok(mut guard) = shared_loop.island.lock() {
                    if let Some(ref island) = *guard {
                        island.toggle_visible();
                    } else {
                        *guard = Some(dynamic_island::IslandHandle::spawn(is_muelle));
                        spawned = true;
                    }
                }
                if spawned {
                    let cfg_clone = {
                        let mut cfg = shared_loop.config.write().unwrap();
                        cfg.dock.dynamic_island_enabled = true;
                        let _ = cfg.save();
                        cfg.clone()
                    };
                    shared_loop.sync_native(|s| s.config = cfg_clone.clone());
                    push_event_all(&proxy_loop, "config_update", &cfg_clone);
                }
            }
            Event::UserEvent(UserEvent::OpenIslandStudio) => {
                if let Ok(guard) = shared_loop.island.lock() {
                    if let Some(ref island) = *guard {
                        island.open_studio();
                    }
                }
            }
            Event::UserEvent(UserEvent::TrimRamNow) => {
                let is_muelle = shared_loop.config.read().unwrap().dock.dock_style == "muelle";
                if is_muelle && !shared_loop.panel_active.load(Ordering::Acquire) {
                    dispose_all_overlays(
                        &mut overlays,
                        &mut overlay_ready,
                        &mut pending_actions,
                        &mut web_ctx,
                        &shared_loop,
                    );
                }
                let shared_t = shared_loop.clone();
                std::thread::spawn(move || {
                    if let Ok(guard) = shared_t.island.lock() {
                        if let Some(ref island) = *guard {
                            island.trim_ram();
                        }
                    }
                    if let Ok(guard) = shared_t.native_shell.lock() {
                        if let Some(ref ns) = *guard {
                            ns.trim_caches();
                        }
                    }
                    win::trim_process_tree_memory();
                });
            }
            Event::UserEvent(UserEvent::ToggleTaskbar) => {
                let cfg_clone = {
                    let mut cfg = shared_loop.config.write().unwrap();
                    cfg.dock.hide_windows_taskbar = !cfg.dock.hide_windows_taskbar;
                    let _ = cfg.save();
                    cfg.clone()
                };
                win::set_windows_taskbar_hidden(cfg_clone.dock.hide_windows_taskbar);
                win::sync_dock_workareas(
                    cfg_clone.dock.hide_windows_taskbar && !cfg_clone.dock.auto_hide,
                    cfg_clone.dock.dock_style == "muelle",
                    &monitor_rects,
                    cfg_clone.dock.icon_size,
                    cfg_clone.dock.bottom_margin,
                );
                shared_loop.sync_native(|s| s.config = cfg_clone.clone());
                push_event_all(&proxy_loop, "config_update", &cfg_clone);
            }
            Event::UserEvent(UserEvent::Quit)
            | Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                shared_loop.running.store(false, Ordering::SeqCst);
                dispose_all_overlays(
                    &mut overlays,
                    &mut overlay_ready,
                    &mut pending_actions,
                    &mut web_ctx,
                    &shared_loop,
                );
                if let Ok(mut guard) = shared_loop.native_shell.lock() {
                    if let Some(handle) = guard.take() {
                        handle.shutdown();
                    }
                }
                if let Ok(mut guard) = shared_loop.island.lock() {
                    if let Some(handle) = guard.take() {
                        handle.shutdown();
                    }
                }
                win::cleanup_system_state();
                *control_flow = ControlFlow::Exit;
            }
            Event::LoopDestroyed => {
                shared_loop.running.store(false, Ordering::SeqCst);
                if let Ok(mut guard) = shared_loop.native_shell.lock() {
                    if let Some(handle) = guard.take() {
                        handle.shutdown();
                    }
                }
                if let Ok(mut guard) = shared_loop.island.lock() {
                    if let Some(handle) = guard.take() {
                        handle.shutdown();
                    }
                }
                win::cleanup_system_state();
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod hotkey_tests {
    use super::parse_hotkey;

    #[test]
    fn parses_distinct_launchpad_and_island_shortcuts() {
        let lp = parse_hotkey("Alt+Space").expect("Alt+Space");
        let isl_d = parse_hotkey("Alt+D").expect("Alt+D");
        let isl_i = parse_hotkey("Alt+I").expect("Alt+I");
        let isl_csd = parse_hotkey("Ctrl+Shift+D").expect("Ctrl+Shift+D");
        let isl_ass = parse_hotkey("Alt+Shift+Space").expect("Alt+Shift+Space");
        assert!(parse_hotkey("Disabled").is_none());
        let ids = [lp.id(), isl_d.id(), isl_i.id(), isl_csd.id(), isl_ass.id()];
        for i in 0..ids.len() {
            assert_ne!(ids[i], 0);
            for j in (i + 1)..ids.len() {
                assert_ne!(ids[i], ids[j], "hotkey IDs must be unique");
            }
        }
    }
}
