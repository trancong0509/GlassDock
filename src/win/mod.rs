pub mod apps;
pub mod audio;
pub mod icon_studio;
pub mod ime;
pub mod media;
pub mod quick_settings;
pub mod tray;

use serde::Serialize;
use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::Mutex;
use windows::core::{Interface, BSTR, PCWSTR, VARIANT};
use windows::Win32::Foundation::{
    BOOL, CloseHandle, FILETIME, HANDLE, HWND, LPARAM, RECT, RPC_E_CHANGED_MODE, S_FALSE, S_OK,
    VARIANT_BOOL, VARIANT_FALSE, VARIANT_TRUE,
};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact};
use windows::Win32::System::ProcessStatus::{
    K32EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::System::Shutdown::{ExitWindowsEx, LockWorkStation, EWX_LOGOFF, SHTDN_REASON_MAJOR_OTHER};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::TaskScheduler::{
    IExecAction, ILogonTrigger, ITaskService, TaskScheduler, TASK_ACTION_EXEC,
    TASK_CREATE_OR_UPDATE, TASK_INSTANCES_IGNORE_NEW, TASK_LOGON_INTERACTIVE_TOKEN,
    TASK_RUNLEVEL_LUA, TASK_TRIGGER_LOGON,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_A,
    VK_LWIN,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, SHEmptyRecycleBinW, SHQueryRecycleBinW, ShellExecuteW, ABE_BOTTOM, ABE_TOP,
    ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA, SHQUERYRBINFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumWindows, FindWindowExW, GetForegroundWindow,
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed,
    SetForegroundWindow, SetWindowPos, ShowWindow, SystemParametersInfoW, GWL_EXSTYLE, GWL_STYLE,
    MONITORINFOF_PRIMARY, SPI_GETDESKWALLPAPER, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
    SW_HIDE, SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_CAPTION, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP, WS_THICKFRAME,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;

static TASKBAR_HIDDEN: AtomicBool = AtomicBool::new(false);
static TASKBAR_SWEEP_GEN: AtomicU64 = AtomicU64::new(0);
static APPBAR_HWNDS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
static TOP_APPBAR_HWNDS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
static LAST_EXTERNAL_HWND: AtomicIsize = AtomicIsize::new(0);
static PREV_IDLE: AtomicU64 = AtomicU64::new(0);
static PREV_KERNEL: AtomicU64 = AtomicU64::new(0);
static PREV_USER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale_factor: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct MonitorWorkArea {
    pub mon: MonitorRect,
    pub work: RECT,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecycleBinInfo {
    pub count: i64,
    pub size_bytes: i64,
    pub is_empty: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemStats {
    pub cpu_percent: u32,
    pub ram_percent: u32,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DesktopState {
    pub fullscreen_active: bool,
    pub window_behind_dock: bool,
    pub has_visible_app: bool,
    pub maximized_hwnd: isize,
    pub input_lang: String,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Ensures only one instance of GlassDock runs at a time.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    pub fn acquire() -> Option<Self> {
        unsafe {
            let name = to_wide("Local\\GlassDock_SingleInstance_v1");
            let handle = CreateMutexW(None, true, PCWSTR(name.as_ptr())).ok()?;
            let err = windows::Win32::Foundation::GetLastError();
            if err == windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                return None;
            }
            Some(Self { handle })
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

fn set_class_windows_visible(
    class_name: &str,
    visible: bool,
    only_if_currently_visible: bool,
) -> bool {
    let wide = to_wide(class_name);
    let cmd = if visible { SW_SHOW } else { SW_HIDE };
    let mut changed = false;
    unsafe {
        let mut prev = HWND::default();
        loop {
            match FindWindowExW(HWND::default(), prev, PCWSTR(wide.as_ptr()), PCWSTR::null()) {
                Ok(hwnd) if !hwnd.0.is_null() => {
                    if !only_if_currently_visible || IsWindowVisible(hwnd).as_bool() {
                        let _ = ShowWindow(hwnd, cmd);
                        changed = true;
                    }
                    prev = hwnd;
                }
                _ => break,
            }
        }
    }
    changed
}

/// Returns `true` once Windows Explorer has created the primary taskbar (`Shell_TrayWnd`),
/// meaning AppBar registration (`SHAppBarMessage`) and System Tray icon creation are ready.
pub fn is_explorer_taskbar_ready() -> bool {
    let wide = to_wide("Shell_TrayWnd");
    unsafe {
        FindWindowExW(
            HWND::default(),
            HWND::default(),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
        )
        .map(|h| !h.0.is_null())
        .unwrap_or(false)
    }
}

/// Safely hides or restores ALL Windows Taskbars (primary & every secondary monitor).
pub fn set_windows_taskbar_hidden(hide: bool) {
    let _ = set_class_windows_visible("Shell_TrayWnd", !hide, false);
    let _ = set_class_windows_visible("Shell_SecondaryTrayWnd", !hide, false);
    TASKBAR_HIDDEN.store(hide, Ordering::SeqCst);
}

/// Authoritative taskbar guard driven directly by `config.dock.hide_windows_taskbar`.
/// Returns `true` if a resurfaced Windows Taskbar was caught and re-hidden.
pub fn enforce_taskbar_hidden(want_hidden: bool) -> bool {
    TASKBAR_HIDDEN.store(want_hidden, Ordering::SeqCst);
    if !want_hidden {
        return false;
    }
    let a = set_class_windows_visible("Shell_TrayWnd", false, true);
    let b = set_class_windows_visible("Shell_SecondaryTrayWnd", false, true);
    a || b
}

/// Zero-cost guard: if Explorer silently re-shows a primary or secondary taskbar (e.g. after AppBar change),
/// hide it again immediately.
pub fn enforce_taskbar_hidden_if_needed() {
    if TASKBAR_HIDDEN.load(Ordering::Relaxed) {
        let _ = set_class_windows_visible("Shell_TrayWnd", false, true);
        let _ = set_class_windows_visible("Shell_SecondaryTrayWnd", false, true);
    }
}

unsafe extern "system" fn mon_workarea_enum_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<MonitorWorkArea>);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let scale = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x >= 48
        {
            dpi_x as f64 / 96.0
        } else {
            1.0
        };
        let r = mi.rcMonitor;
        let w = (r.right - r.left).max(1);
        let h = (r.bottom - r.top).max(1);
        list.push(MonitorWorkArea {
            mon: MonitorRect {
                x: r.left,
                y: r.top,
                w,
                h,
                scale_factor: scale,
            },
            work: mi.rcWork,
            is_primary: (mi.dwFlags & MONITORINFOF_PRIMARY) != 0,
        });
    }
    BOOL(1)
}

/// Live physical monitor geometry + Windows workarea enumeration (primary monitor first).
pub fn enumerate_monitors_live() -> Vec<MonitorWorkArea> {
    let mut out: Vec<MonitorWorkArea> = Vec::with_capacity(4);
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(mon_workarea_enum_proc),
            LPARAM(&mut out as *mut _ as isize),
        );
    }
    out.sort_by_key(|m| (!m.is_primary, m.mon.x, m.mon.y));
    out
}

/// Detects whether monitor count, bounds, or DPI scales changed compared to our active snapshot.
pub fn monitors_topology_changed(current: &[MonitorRect], live: &[MonitorWorkArea]) -> bool {
    if current.len() != live.len() {
        return true;
    }
    current.iter().zip(live.iter()).any(|(a, b)| {
        a.x != b.mon.x
            || a.y != b.mon.y
            || a.w != b.mon.w
            || a.h != b.mon.h
            || (a.scale_factor - b.mon.scale_factor).abs() > 0.02
    })
}

/// Returns `true` when Windows dropped our ABE_TOP / ABE_BOTTOM AppBar reservation on any monitor
/// (e.g. after Explorer restart, sleep/wake, display reset, or third-party workarea reset).
pub fn workareas_need_repair(
    live: &[MonitorWorkArea],
    expect_reserve: bool,
    reserve_top_bar: bool,
    icon_size: u32,
    bottom_margin: i32,
) -> bool {
    if !expect_reserve || live.is_empty() {
        return false;
    }
    let style_str = if reserve_top_bar { "muelle" } else { "classic" };
    for m in live {
        let top_px = compute_reserved_top_px(m.mon.scale_factor);
        let bot_px = compute_reserved_bottom_px_for_style(
            style_str,
            icon_size,
            bottom_margin,
            m.mon.scale_factor,
        );
        if reserve_top_bar && m.work.top < m.mon.y + top_px - 2 {
            return true;
        }
        if m.work.bottom > m.mon.y + m.mon.h - bot_px + 4 {
            return true;
        }
    }
    false
}

pub fn compute_reserved_bottom_px(icon_size: u32, bottom_margin: i32, scale_factor: f64) -> i32 {
    // Match the tallest bottom island (dock bar = icon_size + 8, side pills = clamp(icon_size + 4, 36..=56))
    // plus a crisp 4 DIP breathing gap so maximized rounded windows sit cleanly above the dock.
    let bar_h = (icon_size as i32) + 8;
    let side_pill_h = ((icon_size as i32) + 4).clamp(36, 56);
    let reserved_dip = bar_h.max(side_pill_h) + bottom_margin + 4;
    ((reserved_dip as f64) * scale_factor.max(0.75))
        .round()
        .clamp(36.0, 360.0) as i32
}

pub fn compute_reserved_bottom_px_for_style(
    dock_style: &str,
    icon_size: u32,
    bottom_margin: i32,
    scale_factor: f64,
) -> i32 {
    if dock_style == "muelle" {
        // Ultra-compact Muelle dock bar height is icon_size + 9 (e.g. 28 + 9 = 37 DIP),
        // reserving bar_h + bottom_margin + 2 DIP (43 DIP at default) for maximum viewport area.
        let bar_h = (icon_size as i32) + 9;
        let reserved_dip = bar_h + bottom_margin + 2;
        ((reserved_dip as f64) * scale_factor.max(0.75))
            .round()
            .clamp(34.0, 360.0) as i32
    } else {
        compute_reserved_bottom_px(icon_size, bottom_margin, scale_factor)
    }
}

pub const TOP_BAR_HEIGHT_DIP: i32 = 28;

pub fn compute_reserved_top_px(scale_factor: f64) -> i32 {
    ((TOP_BAR_HEIGHT_DIP as f64) * scale_factor.max(0.75))
        .round()
        .clamp(24.0, 56.0) as i32
}

/// Reserves exact bottom workarea (and optional 28 DIP top menu bar workarea in Muelle style) via
/// dedicated invisible AppBars per monitor so maximized apps sit cleanly between Top Bar and Dock.
pub fn sync_dock_workareas(
    enable_reserve: bool,
    reserve_top_bar: bool,
    monitors: &[MonitorRect],
    icon_size: u32,
    bottom_margin: i32,
) {
    if !enable_reserve || monitors.is_empty() {
        restore_dock_workarea();
        return;
    }

    // 1. Bottom AppBar per monitor
    if let Ok(mut handles) = APPBAR_HWNDS.lock() {
        while handles.len() > monitors.len() {
            if let Some(raw) = handles.pop() {
                remove_single_appbar(raw);
            }
        }
        unsafe {
            let cls = to_wide("STATIC");
            let style_str = if reserve_top_bar { "muelle" } else { "classic" };
            for (idx, mon) in monitors.iter().enumerate() {
                let reserved_px = compute_reserved_bottom_px_for_style(
                    style_str,
                    icon_size,
                    bottom_margin,
                    mon.scale_factor,
                );
                let mut newly_created = false;
                if idx >= handles.len() {
                    let title = to_wide(&format!("GlassDockAppBar_{}", idx));
                    let raw = match CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                        PCWSTR(cls.as_ptr()),
                        PCWSTR(title.as_ptr()),
                        WS_POPUP,
                        mon.x,
                        mon.y + mon.h - reserved_px,
                        mon.w,
                        1,
                        None,
                        None,
                        None,
                        None,
                    ) {
                        Ok(h) if !h.0.is_null() => {
                            newly_created = true;
                            h.0 as isize
                        }
                        _ => 0,
                    };
                    handles.push(raw);
                }

                let raw = handles[idx];
                if raw == 0 {
                    continue;
                }
                let hwnd = HWND(raw as *mut _);
                let desired_top = (mon.y + mon.h - reserved_px).max(mon.y + 200);
                let mut abd = APPBARDATA {
                    cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                    hWnd: hwnd,
                    uCallbackMessage: 0x8000 + 77 + (idx as u32),
                    uEdge: ABE_BOTTOM,
                    rc: RECT {
                        left: mon.x,
                        top: desired_top,
                        right: mon.x + mon.w,
                        bottom: mon.y + mon.h,
                    },
                    ..Default::default()
                };
                if newly_created {
                    let _ = SHAppBarMessage(ABM_NEW, &mut abd);
                }
                let _ = SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                abd.rc.left = mon.x;
                abd.rc.right = mon.x + mon.w;
                abd.rc.top = desired_top.min(abd.rc.bottom);
                let _ = SHAppBarMessage(ABM_SETPOS, &mut abd);
                enforce_taskbar_hidden_if_needed();
            }
        }
    }

    // 2. Top Menu Bar AppBar per monitor (Muelle style: 28 DIP flush at top so maximized windows never clip)
    if let Ok(mut top_handles) = TOP_APPBAR_HWNDS.lock() {
        if !reserve_top_bar {
            for raw in top_handles.drain(..) {
                remove_single_appbar(raw);
            }
        } else {
            while top_handles.len() > monitors.len() {
                if let Some(raw) = top_handles.pop() {
                    remove_single_appbar(raw);
                }
            }
            unsafe {
                let cls = to_wide("STATIC");
                for (idx, mon) in monitors.iter().enumerate() {
                    let top_px = compute_reserved_top_px(mon.scale_factor);
                    let mut newly_created = false;
                    if idx >= top_handles.len() {
                        let title = to_wide(&format!("GlassDockTopBar_{}", idx));
                        let raw = match CreateWindowExW(
                            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                            PCWSTR(cls.as_ptr()),
                            PCWSTR(title.as_ptr()),
                            WS_POPUP,
                            mon.x,
                            mon.y,
                            mon.w,
                            1,
                            None,
                            None,
                            None,
                            None,
                        ) {
                            Ok(h) if !h.0.is_null() => {
                                newly_created = true;
                                h.0 as isize
                            }
                            _ => 0,
                        };
                        top_handles.push(raw);
                    }

                    let raw = top_handles[idx];
                    if raw == 0 {
                        continue;
                    }
                    let hwnd = HWND(raw as *mut _);
                    let desired_bottom = mon.y + top_px;
                    let mut abd = APPBARDATA {
                        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                        hWnd: hwnd,
                        uCallbackMessage: 0x8000 + 117 + (idx as u32),
                        uEdge: ABE_TOP,
                        rc: RECT {
                            left: mon.x,
                            top: mon.y,
                            right: mon.x + mon.w,
                            bottom: desired_bottom,
                        },
                        ..Default::default()
                    };
                    if newly_created {
                        let _ = SHAppBarMessage(ABM_NEW, &mut abd);
                    }
                    let _ = SHAppBarMessage(ABM_QUERYPOS, &mut abd);
                    abd.rc.left = mon.x;
                    abd.rc.right = mon.x + mon.w;
                    abd.rc.top = mon.y;
                    abd.rc.bottom = desired_bottom;
                    let _ = SHAppBarMessage(ABM_SETPOS, &mut abd);
                    enforce_taskbar_hidden_if_needed();
                }
            }
        }
    }

    // Explorer asynchronously re-shows Shell_SecondaryTrayWnd up to ~1.5-2.0s after ABM_SETPOS on multi-monitor setups;
    // sweep immediately + generation-guarded staged sweeps so secondary taskbar stays seamlessly hidden with 0 idle overhead.
    enforce_taskbar_hidden_if_needed();
    if TASKBAR_HIDDEN.load(Ordering::Relaxed) {
        let gen = TASKBAR_SWEEP_GEN.fetch_add(1, Ordering::AcqRel) + 1;
        std::thread::spawn(move || {
            for delay_ms in [50u64, 80, 120, 150, 200, 250, 300, 400, 500] {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                if TASKBAR_SWEEP_GEN.load(Ordering::Acquire) != gen
                    || !TASKBAR_HIDDEN.load(Ordering::Relaxed)
                {
                    break;
                }
                enforce_taskbar_hidden_if_needed();
            }
        });
    }
}

struct NudgeCtx {
    our_pid: u32,
    monitors: Vec<MonitorWorkArea>,
}

unsafe extern "system" fn nudge_maximized_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &*(lparam.0 as *const NudgeCtx);
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || !IsZoomed(hwnd).as_bool() {
        return BOOL(1);
    }
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    // Skip true borderless fullscreen windows (games/video players) — only nudge normal framed maximized apps
    if (style & (WS_CAPTION.0 | WS_THICKFRAME.0)) == 0 {
        return BOOL(1);
    }
    let mut cloaked: u32 = 0;
    let _ = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut _,
        std::mem::size_of::<u32>() as u32,
    );
    if cloaked != 0 {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == ctx.our_pid {
        return BOOL(1);
    }
    let mut win_rc = RECT::default();
    if GetWindowRect(hwnd, &mut win_rc).is_err() {
        return BOOL(1);
    }
    let mut vis_rc = win_rc;
    let _ = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        &mut vis_rc as *mut RECT as *mut _,
        std::mem::size_of::<RECT>() as u32,
    );
    let cx = (vis_rc.left + vis_rc.right) / 2;
    let cy = (vis_rc.top + vis_rc.bottom) / 2;
    if let Some(m) = ctx.monitors.iter().find(|m| {
        cx >= m.mon.x && cx < m.mon.x + m.mon.w && cy >= m.mon.y && cy < m.mon.y + m.mon.h
    }) {
        if vis_rc.top < m.work.top - 2 || vis_rc.bottom > m.work.bottom + 2 {
            // Preserve invisible Win10 DWM border overhang while snapping visible bounds cleanly inside rcWork
            let pad_l = (vis_rc.left - win_rc.left).clamp(0, 16);
            let pad_t = (vis_rc.top - win_rc.top).clamp(0, 16);
            let pad_r = (win_rc.right - vis_rc.right).clamp(0, 16);
            let pad_b = (win_rc.bottom - vis_rc.bottom).clamp(0, 16);
            let target_x = m.work.left - pad_l;
            let target_y = m.work.top - pad_t;
            let target_w = (m.work.right - m.work.left) + pad_l + pad_r;
            let target_h = (m.work.bottom - m.work.top) + pad_t + pad_b;
            let _ = SetWindowPos(
                hwnd,
                None,
                target_x,
                target_y,
                target_w,
                target_h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
    BOOL(1)
}

/// Full main-thread self-healing AppBar recovery: hides resurfaced taskbars, tears down any stale
/// AppBar registrations, freshly registers ABE_BOTTOM + ABE_TOP per monitor, and snaps any trapped
/// maximized windows cleanly back below the 28 DIP Top Menu Bar.
pub fn repair_dock_workareas(
    hide_taskbar: bool,
    enable_reserve: bool,
    reserve_top_bar: bool,
    monitors: &[MonitorRect],
    icon_size: u32,
    bottom_margin: i32,
) {
    if hide_taskbar {
        set_windows_taskbar_hidden(true);
    }
    restore_dock_workarea();
    if hide_taskbar {
        let _ = enforce_taskbar_hidden(true);
    }
    sync_dock_workareas(
        enable_reserve,
        reserve_top_bar,
        monitors,
        icon_size,
        bottom_margin,
    );
    if hide_taskbar {
        let _ = enforce_taskbar_hidden(true);
    }
    if enable_reserve {
        let live = enumerate_monitors_live();
        if !live.is_empty() {
            let ctx = NudgeCtx {
                our_pid: std::process::id(),
                monitors: live,
            };
            unsafe {
                let _ = EnumWindows(
                    Some(nudge_maximized_proc),
                    LPARAM(&ctx as *const NudgeCtx as isize),
                );
            }
        }
    }
}

fn remove_single_appbar(raw: isize) {
    if raw != 0 {
        unsafe {
            let hwnd = HWND(raw as *mut _);
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: hwnd,
                ..Default::default()
            };
            let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
            let _ = DestroyWindow(hwnd);
        }
    }
}

pub fn restore_dock_workarea() {
    if let Ok(mut handles) = APPBAR_HWNDS.lock() {
        for raw in handles.drain(..) {
            remove_single_appbar(raw);
        }
    }
    if let Ok(mut top_handles) = TOP_APPBAR_HWNDS.lock() {
        for raw in top_handles.drain(..) {
            remove_single_appbar(raw);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SuiteRamStats {
    pub native_pm_mb: f32,
    pub webview_pm_mb: f32,
    pub total_pm_mb: f32,
    pub total_ws_mb: f32,
    pub process_count: usize,
}

fn collect_glassdock_process_tree() -> (HashSet<u32>, HashSet<u32>) {
    let our_pid = std::process::id();
    let mut native_pids = HashSet::new();
    native_pids.insert(our_pid);
    let mut all_wv2: Vec<(u32, u32)> = Vec::new();
    let mut all_corners: Vec<(u32, u32)> = Vec::new();

    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    // Apps opened from Launchpad are also our descendants. Never trim/count them.
                    let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                    let exe = String::from_utf16_lossy(&entry.szExeFile[..end]);
                    if exe.eq_ignore_ascii_case("msedgewebview2.exe") {
                        all_wv2.push((entry.th32ProcessID, entry.th32ParentProcessID));
                    } else if exe.eq_ignore_ascii_case("GlassDockCorners.exe") {
                        all_corners.push((entry.th32ProcessID, entry.th32ParentProcessID));
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
    }

    for &(pid, ppid) in &all_corners {
        if ppid == our_pid {
            native_pids.insert(pid);
        }
    }

    // Fixed-point expansion to catch msedgewebview2 browser + renderer + utility children
    let mut wv2_pids = HashSet::new();
    loop {
        let before = wv2_pids.len();
        for &(pid, ppid) in &all_wv2 {
            if ppid == our_pid || wv2_pids.contains(&ppid) {
                wv2_pids.insert(pid);
            }
        }
        if wv2_pids.len() == before {
            break;
        }
    }
    (native_pids, wv2_pids)
}

/// Reads real-time Private & Working Set RAM (MB) for GlassDock + GlassDockCorners + WebView2 tree.
pub fn read_suite_ram_stats() -> SuiteRamStats {
    let (native_pids, wv2_pids) = collect_glassdock_process_tree();
    let mut native_pm = 0u64;
    let mut wv2_pm = 0u64;
    let mut total_ws = 0u64;
    let mut count = 0usize;

    let mut measure = |pid: u32, is_native: bool| unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
                cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                ..Default::default()
            };
            if K32GetProcessMemoryInfo(
                handle,
                &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS,
                std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            )
            .as_bool()
            {
                count += 1;
                total_ws += pmc.WorkingSetSize as u64;
                if is_native {
                    native_pm += pmc.PrivateUsage as u64;
                } else {
                    wv2_pm += pmc.PrivateUsage as u64;
                }
            }
            let _ = CloseHandle(handle);
        }
    };

    for pid in native_pids {
        measure(pid, true);
    }
    for pid in wv2_pids {
        measure(pid, false);
    }

    let to_mb = |b: u64| (((b as f64 / (1024.0 * 1024.0)) * 10.0).round() as f32) / 10.0;
    let native_pm_mb = to_mb(native_pm);
    let webview_pm_mb = to_mb(wv2_pm);
    SuiteRamStats {
        native_pm_mb,
        webview_pm_mb,
        total_pm_mb: to_mb(native_pm + wv2_pm),
        total_ws_mb: to_mb(total_ws),
        process_count: count,
    }
}

/// Compacts process heap and trims physical working set of GlassDock, GlassDockCorners,
/// and its entire WebView2 child process tree when idle.
pub fn trim_process_tree_memory() {
    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, Default::default());
        }
    }
    let (native_pids, wv2_pids) = collect_glassdock_process_tree();
    for pid in native_pids.into_iter().chain(wv2_pids) {
        unsafe {
            if let Ok(handle) = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            ) {
                let _ = K32EmptyWorkingSet(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}

/// Guaranteed cleanup on exit / panic so user is never left without taskbar, wrong workarea, or warm gamma.
pub fn cleanup_system_state() {
    restore_dock_workarea();
    if TASKBAR_HIDDEN.load(Ordering::SeqCst) {
        set_windows_taskbar_hidden(false);
    }
    quick_settings::restore_gamma_ramp();
}

pub fn open_downloads_folder() {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let dl = PathBuf::from(profile).join("Downloads");
        if dl.exists() {
            open_uri(&dl.to_string_lossy());
            return;
        }
    }
    open_uri("shell:Downloads");
}

pub fn open_uri(uri: &str) {
    unsafe {
        let w_verb = to_wide("open");
        let w_uri = to_wide(uri);
        let _ = ShellExecuteW(
            None,
            PCWSTR(w_verb.as_ptr()),
            PCWSTR(w_uri.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        );
    }
}

const STARTUP_TASK_NAME: &str = "GlassDockAutoStart";

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn enter() -> Option<Self> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr == S_OK || hr == S_FALSE {
                Some(Self { should_uninit: true })
            } else if hr == RPC_E_CHANGED_MODE {
                // Thread is already COM-initialized (e.g. STA) — safe to use without uninitializing.
                Some(Self { should_uninit: false })
            } else {
                None
            }
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn current_windows_user_id() -> Option<String> {
    let user = std::env::var("USERNAME").ok().filter(|s| !s.trim().is_empty())?;
    let domain = std::env::var("USERDOMAIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok().filter(|s| !s.trim().is_empty()));
    Some(match domain {
        Some(d) => format!("{}\\{}", d.trim(), user.trim()),
        None => user.trim().to_string(),
    })
}

fn normalize_exe_cmp(path: &str) -> String {
    path.trim().trim_matches('"').to_ascii_lowercase()
}

/// Registers a per-user zero-delay (`PT0S`), Normal-priority (`Priority = 4`) Task Scheduler
/// `AtLogOn` task (zero Admin/UAC required). This bypasses Windows Explorer's ~10-15s
/// `StartupDelayInMSec` and the serial `HKCU\Run` queue behind heavy third-party apps.
fn register_fast_logon_task(exe_path: &Path) -> bool {
    let Some(_com) = ComGuard::enter() else {
        return false;
    };
    let Some(user_id) = current_windows_user_id() else {
        return false;
    };
    let exe_str = exe_path.to_string_lossy().to_string();
    let work_dir = exe_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    unsafe {
        let Ok(svc): Result<ITaskService, _> =
            CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let empty = VARIANT::default();
        if svc.Connect(&empty, &empty, &empty, &empty).is_err() {
            return false;
        }
        let Ok(root) = svc.GetFolder(&BSTR::from("\\")) else {
            return false;
        };
        let Ok(td) = svc.NewTask(0) else {
            return false;
        };

        if let Ok(info) = td.RegistrationInfo() {
            let _ = info.SetAuthor(&BSTR::from("GlassDock"));
            let _ = info.SetDescription(&BSTR::from(
                "Zero-delay instant startup for GlassDock macOS Dock & Launcher",
            ));
        }

        if let Ok(principal) = td.Principal() {
            let _ = principal.SetUserId(&BSTR::from(&user_id));
            let _ = principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN);
            let _ = principal.SetRunLevel(TASK_RUNLEVEL_LUA);
        }

        let Ok(settings) = td.Settings() else {
            return false;
        };
        let _ = settings.SetEnabled(VARIANT_TRUE);
        let _ = settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE);
        let _ = settings.SetStopIfGoingOnBatteries(VARIANT_FALSE);
        let _ = settings.SetExecutionTimeLimit(&BSTR::from("PT0S"));
        let _ = settings.SetPriority(4); // Normal CPU + Normal I/O priority (default 7 is throttled!)
        let _ = settings.SetMultipleInstances(TASK_INSTANCES_IGNORE_NEW);
        let _ = settings.SetStartWhenAvailable(VARIANT_TRUE);
        let _ = settings.SetAllowHardTerminate(VARIANT_FALSE);
        let _ = settings.SetHidden(VARIANT_FALSE);

        let Ok(triggers) = td.Triggers() else {
            return false;
        };
        let Ok(trigger) = triggers.Create(TASK_TRIGGER_LOGON) else {
            return false;
        };
        let _ = trigger.SetEnabled(VARIANT_TRUE);
        let Ok(logon): Result<ILogonTrigger, _> = trigger.cast() else {
            return false;
        };
        let _ = logon.SetUserId(&BSTR::from(&user_id));
        let _ = logon.SetDelay(&BSTR::from("PT0S"));

        let Ok(actions) = td.Actions() else {
            return false;
        };
        let Ok(action) = actions.Create(TASK_ACTION_EXEC) else {
            return false;
        };
        let Ok(exec): Result<IExecAction, _> = action.cast() else {
            return false;
        };
        if exec.SetPath(&BSTR::from(&exe_str)).is_err() {
            return false;
        }
        if !work_dir.is_empty() {
            let _ = exec.SetWorkingDirectory(&BSTR::from(&work_dir));
        }

        root.RegisterTaskDefinition(
            &BSTR::from(STARTUP_TASK_NAME),
            &td,
            TASK_CREATE_OR_UPDATE.0,
            &empty,
            &empty,
            TASK_LOGON_INTERACTIVE_TOKEN,
            &empty,
        )
        .is_ok()
    }
}

fn delete_fast_logon_task() -> bool {
    let Some(_com) = ComGuard::enter() else {
        return false;
    };
    unsafe {
        let Ok(svc): Result<ITaskService, _> =
            CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let empty = VARIANT::default();
        if svc.Connect(&empty, &empty, &empty, &empty).is_err() {
            return false;
        }
        let Ok(root) = svc.GetFolder(&BSTR::from("\\")) else {
            return false;
        };
        let _ = root.DeleteTask(&BSTR::from(STARTUP_TASK_NAME), 0);
        true
    }
}

fn is_fast_logon_task_current(exe_path: &Path) -> bool {
    let Some(_com) = ComGuard::enter() else {
        return false;
    };
    let expected = normalize_exe_cmp(&exe_path.to_string_lossy());
    unsafe {
        let Ok(svc): Result<ITaskService, _> =
            CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let empty = VARIANT::default();
        if svc.Connect(&empty, &empty, &empty, &empty).is_err() {
            return false;
        }
        let Ok(root) = svc.GetFolder(&BSTR::from("\\")) else {
            return false;
        };
        let Ok(task) = root.GetTask(&BSTR::from(STARTUP_TASK_NAME)) else {
            return false;
        };
        if task.Enabled().map(|v| v != VARIANT_TRUE).unwrap_or(true) {
            return false;
        }
        let Ok(def) = task.Definition() else {
            return false;
        };
        let Ok(settings) = def.Settings() else {
            return false;
        };
        let mut prio: i32 = 7;
        let mut disallow_bat = VARIANT_BOOL::default();
        let mut limit = BSTR::new();
        if settings.Priority(&mut prio).is_err() || prio > 4 {
            return false;
        }
        if settings.DisallowStartIfOnBatteries(&mut disallow_bat).is_err()
            || disallow_bat != VARIANT_FALSE
        {
            return false;
        }
        if settings.ExecutionTimeLimit(&mut limit).is_err()
            || !limit.to_string().eq_ignore_ascii_case("PT0S")
        {
            return false;
        }
        let Ok(actions) = def.Actions() else {
            return false;
        };
        let Ok(act) = actions.get_Item(1) else {
            return false;
        };
        let Ok(exec): Result<IExecAction, _> = act.cast() else {
            return false;
        };
        let mut actual_path = BSTR::new();
        if exec.Path(&mut actual_path).is_err() {
            return false;
        }
        normalize_exe_cmp(&actual_path.to_string()) == expected
    }
}

fn has_legacy_run_entry() -> bool {
    unsafe {
        let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let val_name = to_wide("GlassDock");
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let exists =
            RegQueryValueExW(hkey, PCWSTR(val_name.as_ptr()), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

fn set_legacy_run_entry(enable: bool, exe_path: Option<&Path>) -> bool {
    unsafe {
        let subkey = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
        let val_name = to_wide("GlassDock");
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let ok = if enable {
            let Some(p) = exe_path else {
                let _ = RegCloseKey(hkey);
                return false;
            };
            let quoted = format!("\"{}\"", p.to_string_lossy());
            let wide_val = to_wide(&quoted);
            let bytes =
                std::slice::from_raw_parts(wide_val.as_ptr() as *const u8, wide_val.len() * 2);
            RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes)).is_ok()
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            true
        };
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn set_startup_with_windows(enable: bool) -> bool {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    if enable {
        if register_fast_logon_task(&exe) {
            // Remove legacy HKCU\Run entry so Windows doesn't spawn a redundant delayed process 25s later.
            let _ = set_legacy_run_entry(false, None);
            true
        } else {
            // Graceful fallback to HKCU\Run if Task Scheduler service is disabled/locked down.
            set_legacy_run_entry(true, Some(&exe))
        }
    } else {
        let _ = delete_fast_logon_task();
        let _ = set_legacy_run_entry(false, None);
        true
    }
}

/// Idempotent background startup upgrade: migrates existing `start_with_windows = true` installs
/// from slow `HKCU\Run` (15-30s Explorer boot delay) to zero-delay Task Scheduler `AtLogOn`,
/// and refreshes the task path if the user moved `GlassDock.exe`.
pub fn ensure_fast_startup_registration() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if !is_fast_logon_task_current(&exe) || has_legacy_run_entry() {
        let _ = set_startup_with_windows(true);
    }
}

pub fn get_wallpaper_path() -> Option<PathBuf> {
    unsafe {
        let mut buf = [0u16; 512];
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = String::from_utf16_lossy(&buf[..len]);
            if !s.is_empty() {
                let p = PathBuf::from(&s);
                if p.exists() {
                    return Some(p);
                }
            }
        }
        // Registry fallback
        let subkey = to_wide(r"Control Panel\Desktop");
        let val_name = to_wide("WallPaper");
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_ok() {
            let mut raw = [0u8; 1024];
            let mut size = raw.len() as u32;
            let ok = RegQueryValueExW(
                hkey,
                PCWSTR(val_name.as_ptr()),
                None,
                None,
                Some(raw.as_mut_ptr()),
                Some(&mut size),
            )
            .is_ok();
            let _ = RegCloseKey(hkey);
            if ok && size >= 2 {
                let u16s = std::slice::from_raw_parts(raw.as_ptr() as *const u16, (size / 2) as usize);
                let len = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
                let p = PathBuf::from(String::from_utf16_lossy(&u16s[..len]));
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    None
}

pub fn track_external_foreground(our_pid: u32) {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == our_pid {
            return;
        }
        let mut cls = [0u16; 64];
        let clen = windows::Win32::UI::WindowsAndMessaging::GetClassNameW(fg, &mut cls);
        if clen > 0 {
            let cname = String::from_utf16_lossy(&cls[..clen as usize]);
            if matches!(
                cname.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                LAST_EXTERNAL_HWND.store(0, Ordering::Relaxed);
                return;
            }
        }
        LAST_EXTERNAL_HWND.store(fg.0 as isize, Ordering::Relaxed);
    }
}

pub fn set_last_external_foreground(hwnd_raw: isize) {
    LAST_EXTERNAL_HWND.store(hwnd_raw, Ordering::Relaxed);
}

/// Returns the actual active external application window (falling back to LAST_EXTERNAL_HWND when GlassDock itself has focus).
pub fn effective_external_foreground() -> isize {
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid != 0 && pid != std::process::id() {
                return fg.0 as isize;
            }
        }
    }
    LAST_EXTERNAL_HWND.load(Ordering::Relaxed)
}

/// Dismissing Launchpad should not steal focus from a newly activated application.
pub fn restore_external_focus(overlay: isize) {
    unsafe {
        let prev = HWND(LAST_EXTERNAL_HWND.load(Ordering::Relaxed) as *mut _);
        if prev.0.is_null() || !IsWindowVisible(prev).as_bool() || IsIconic(prev).as_bool() {
            return;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(prev, Some(&mut pid));
        if pid != 0 && pid != std::process::id() && GetForegroundWindow().0 as isize == overlay {
            let _ = SetForegroundWindow(prev);
        }
    }
}

/// Restores foreground focus to the last external application whenever GlassDock itself currently holds focus.
pub fn restore_external_focus_if_ours() {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return;
        }
        let mut fg_pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        if fg_pid != std::process::id() {
            return;
        }
        let prev = HWND(LAST_EXTERNAL_HWND.load(Ordering::Relaxed) as *mut _);
        if prev.0.is_null() || !IsWindowVisible(prev).as_bool() || IsIconic(prev).as_bool() {
            return;
        }
        let mut prev_pid = 0u32;
        GetWindowThreadProcessId(prev, Some(&mut prev_pid));
        if prev_pid != 0 && prev_pid != std::process::id() {
            let _ = SetForegroundWindow(prev);
        }
    }
}

pub fn open_windows_action_center() {
    unsafe {
        let inputs = [
            make_key_input(VK_LWIN, false),
            make_key_input(VK_A, false),
            make_key_input(VK_A, true),
            make_key_input(VK_LWIN, true),
        ];
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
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

pub fn get_recycle_bin_info() -> RecycleBinInfo {
    unsafe {
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            ..Default::default()
        };
        if SHQueryRecycleBinW(PCWSTR::null(), &mut info).is_ok() {
            return RecycleBinInfo {
                count: info.i64NumItems,
                size_bytes: info.i64Size,
                is_empty: info.i64NumItems == 0,
            };
        }
    }
    RecycleBinInfo {
        count: 0,
        size_bytes: 0,
        is_empty: true,
    }
}

pub fn open_recycle_bin() {
    let _ = apps::launch_app("explorer.exe", "shell:RecycleBinFolder", "", None, false);
}

pub fn empty_recycle_bin() -> bool {
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), 0).is_ok() }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub fn get_system_stats() -> SystemStats {
    let mut cpu_percent = 0u32;
    unsafe {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
            let cur_i = ft_to_u64(idle);
            let cur_k = ft_to_u64(kernel);
            let cur_u = ft_to_u64(user);
            let pi = PREV_IDLE.swap(cur_i, Ordering::Relaxed);
            let pk = PREV_KERNEL.swap(cur_k, Ordering::Relaxed);
            let pu = PREV_USER.swap(cur_u, Ordering::Relaxed);
            if pk > 0 || pu > 0 {
                let di = cur_i.saturating_sub(pi);
                let dk = cur_k.saturating_sub(pk);
                let du = cur_u.saturating_sub(pu);
                let total = dk + du;
                if total > 0 {
                    cpu_percent = (((total.saturating_sub(di)) as f64 / total as f64) * 100.0)
                        .round()
                        .clamp(0.0, 100.0) as u32;
                }
            }
        }
    }

    let mut ram_percent = 0u32;
    let mut ram_used_gb = 0.0;
    let mut ram_total_gb = 0.0;
    unsafe {
        let mut mem = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut mem).is_ok() {
            ram_percent = mem.dwMemoryLoad;
            let total = mem.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0);
            let avail = mem.ullAvailPhys as f64 / (1024.0 * 1024.0 * 1024.0);
            ram_total_gb = (total * 10.0).round() / 10.0;
            ram_used_gb = ((total - avail) * 10.0).round() / 10.0;
        }
    }

    SystemStats {
        cpu_percent,
        ram_percent,
        ram_used_gb,
        ram_total_gb,
    }
}

struct OverlapCtx {
    our_pid: u32,
    mon_x: i32,
    mon_y: i32,
    mon_right: i32,
    mon_bottom: i32,
    top_bar_bottom: i32,
    dock_top: i32,
    window_behind_dock: bool,
    has_visible_app: bool,
    maximized_hwnd: isize,
}

fn rect_substantively_on_monitor(
    vis: RECT,
    mon_x: i32,
    mon_y: i32,
    mon_right: i32,
    mon_bottom: i32,
) -> bool {
    let w = vis.right - vis.left;
    let h = vis.bottom - vis.top;
    if w <= 120 || h <= 100 {
        return false;
    }
    let inter_w = vis.right.min(mon_right) - vis.left.max(mon_x);
    let inter_h = vis.bottom.min(mon_bottom) - vis.top.max(mon_y);
    inter_w >= 80 && inter_h >= 80
}

fn rect_fills_monitor_workarea(
    vis: RECT,
    zoomed: bool,
    mon_x: i32,
    mon_y: i32,
    mon_right: i32,
    mon_bottom: i32,
    top_bar_bottom: i32,
    dock_top: i32,
) -> bool {
    if !rect_substantively_on_monitor(vis, mon_x, mon_y, mon_right, mon_bottom) {
        return false;
    }
    let mon_w = (mon_right - mon_x).max(1);
    let work_h = (dock_top - top_bar_bottom).max(120);
    let inter_w = vis.right.min(mon_right) - vis.left.max(mon_x);
    let inter_h = vis.bottom.min(mon_bottom) - vis.top.max(mon_y);
    if zoomed {
        // Guard against a window zoomed on an adjacent monitor slightly overlapping
        return inter_w >= (mon_w * 3) / 4 && inter_h >= (work_h * 3) / 4;
    }
    // Also detect borderless/custom-chrome apps manually stretched across the full workarea
    vis.left <= mon_x + 8
        && vis.right >= mon_right - 8
        && vis.top <= top_bar_bottom + 8
        && vis.bottom >= dock_top - 8
}

unsafe extern "system" fn overlap_enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut OverlapCtx);
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return BOOL(1);
    }
    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }
    // Skip click-through non-activating overlays (e.g. corner overlays, OSDs, screen dimmers)
    if (ex_style & WS_EX_NOACTIVATE.0) != 0 && (ex_style & WS_EX_TRANSPARENT.0) != 0 {
        return BOOL(1);
    }
    let mut cloaked: u32 = 0;
    let _ = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut _,
        std::mem::size_of::<u32>() as u32,
    );
    if cloaked != 0 {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == ctx.our_pid {
        return BOOL(1);
    }
    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_ok() {
        let mut vis = rect;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut vis as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if rect_substantively_on_monitor(vis, ctx.mon_x, ctx.mon_y, ctx.mon_right, ctx.mon_bottom) {
            let mut cls = [0u16; 64];
            let clen = windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut cls);
            let cname = String::from_utf16_lossy(&cls[..clen.max(0) as usize]);
            if !matches!(
                cname.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "Shell_InputSwitchTopLevelWindow"
                    | "EdgeUiInputTopWndClass"
            ) {
                ctx.has_visible_app = true;
                if ctx.maximized_hwnd == 0
                    && rect_fills_monitor_workarea(
                        vis,
                        IsZoomed(hwnd).as_bool(),
                        ctx.mon_x,
                        ctx.mon_y,
                        ctx.mon_right,
                        ctx.mon_bottom,
                        ctx.top_bar_bottom,
                        ctx.dock_top,
                    )
                {
                    ctx.maximized_hwnd = hwnd.0 as isize;
                }
                if vis.top < ctx.mon_bottom && vis.bottom > ctx.dock_top {
                    ctx.window_behind_dock = true;
                }
                if ctx.has_visible_app && ctx.window_behind_dock && ctx.maximized_hwnd != 0 {
                    return BOOL(0); // all flags known — stop early
                }
            }
        }
    }
    BOOL(1)
}

pub fn check_desktop_state(
    our_hwnd: isize,
    mon: MonitorRect,
    reserved_px: i32,
    input_lang: String,
) -> DesktopState {
    let our_pid = std::process::id();
    let mut fullscreen_active = false;
    let mon_right = mon.x + mon.w;
    let mon_bottom = mon.y + mon.h;

    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() && (fg.0 as isize) != our_hwnd && IsWindowVisible(fg).as_bool() {
            let mut fg_pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            if fg_pid != our_pid {
                let mut cls = [0u16; 64];
                let clen = windows::Win32::UI::WindowsAndMessaging::GetClassNameW(fg, &mut cls);
                let cname = String::from_utf16_lossy(&cls[..clen.max(0) as usize]);
                if !matches!(
                    cname.as_str(),
                    "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
                ) {
                    let mut rect = RECT::default();
                    if GetWindowRect(fg, &mut rect).is_ok() {
                        if rect.left <= mon.x + 2
                            && rect.top <= mon.y + 2
                            && rect.right >= mon_right - 2
                            && rect.bottom >= mon_bottom - 2
                        {
                            fullscreen_active = true;
                        }
                    }
                }
            }
        }
    }

    let top_px = compute_reserved_top_px(mon.scale_factor);
    let mut ctx = OverlapCtx {
        our_pid,
        mon_x: mon.x,
        mon_y: mon.y,
        mon_right,
        mon_bottom,
        top_bar_bottom: mon.y + top_px,
        dock_top: mon_bottom - reserved_px + 2,
        window_behind_dock: false,
        has_visible_app: false,
        maximized_hwnd: 0,
    };
    unsafe {
        let _ = EnumWindows(Some(overlap_enum_proc), LPARAM(&mut ctx as *mut _ as isize));
    }

    DesktopState {
        fullscreen_active,
        window_behind_dock: ctx.window_behind_dock,
        has_visible_app: ctx.has_visible_app,
        maximized_hwnd: ctx.maximized_hwnd,
        input_lang,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_bottom_scales_with_dpi() {
        assert_eq!(compute_reserved_bottom_px(32, 4, 1.0), 48);
        assert_eq!(compute_reserved_bottom_px(32, 4, 1.25), 60);
        assert_eq!(compute_reserved_bottom_px(32, 4, 1.5), 72);
        assert_eq!(compute_reserved_bottom_px(28, 4, 1.0), 44);
        assert_eq!(compute_reserved_bottom_px(46, 8, 1.0), 66);
        assert_eq!(compute_reserved_bottom_px_for_style("muelle", 28, 4, 1.0), 43);
        assert_eq!(compute_reserved_bottom_px_for_style("muelle", 28, 4, 1.25), 54);
    }

    #[test]
    fn workarea_drift_detector_catches_lost_top_and_bottom_appbars() {
        let mon = MonitorRect {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
            scale_factor: 1.0,
        };
        let healthy = vec![MonitorWorkArea {
            mon,
            work: RECT { left: 0, top: 28, right: 1920, bottom: 1037 },
            is_primary: true,
        }];
        assert!(!workareas_need_repair(&healthy, true, true, 28, 4));

        // Bugged state: ABE_TOP lost (work.top == 0) while Shell_TrayWnd reappeared (bottom == 1040)
        let lost_top = vec![MonitorWorkArea {
            mon,
            work: RECT { left: 0, top: 0, right: 1920, bottom: 1040 },
            is_primary: true,
        }];
        assert!(workareas_need_repair(&lost_top, true, true, 28, 4));

        // Lost bottom reservation (work.bottom == 1080)
        let lost_bottom = vec![MonitorWorkArea {
            mon,
            work: RECT { left: 0, top: 28, right: 1920, bottom: 1080 },
            is_primary: true,
        }];
        assert!(workareas_need_repair(&lost_bottom, true, true, 28, 4));

        assert!(!workareas_need_repair(&lost_top, false, true, 28, 4));
    }

    #[test]
    fn monitor_topology_change_detector_works() {
        let m0 = MonitorRect { x: 0, y: 0, w: 1920, h: 1080, scale_factor: 1.0 };
        let m1 = MonitorRect { x: -1920, y: 0, w: 1536, h: 864, scale_factor: 1.25 };
        let live_same = vec![
            MonitorWorkArea { mon: m0, work: RECT::default(), is_primary: true },
            MonitorWorkArea { mon: m1, work: RECT::default(), is_primary: false },
        ];
        assert!(!monitors_topology_changed(&[m0, m1], &live_same));
        assert!(monitors_topology_changed(&[m0], &live_same));
        let mut live_dpi = live_same.clone();
        live_dpi[0].mon.scale_factor = 1.5;
        assert!(monitors_topology_changed(&[m0, m1], &live_dpi));
    }

    #[test]
    fn visible_app_monitor_intersection_ignores_cross_monitor_shadow_overhang() {
        // Maximized window on Monitor 2 (0..1920) with 8px shadow bleeding into Monitor 1 (-1920..0)
        let chrome = RECT { left: -8, top: 28, right: 1928, bottom: 1034 };
        assert!(rect_substantively_on_monitor(chrome, 0, 0, 1920, 1080));
        assert!(!rect_substantively_on_monitor(chrome, -1920, 0, 0, 864));

        // Normal app centered on Monitor 1
        let app_m1 = RECT { left: -1600, top: 100, right: -400, bottom: 700 };
        assert!(rect_substantively_on_monitor(app_m1, -1920, 0, 0, 864));
        assert!(!rect_substantively_on_monitor(app_m1, 0, 0, 1920, 1080));

        // Floating window must NOT trigger maximized-only backdrop blur
        let floating = RECT { left: 200, top: 120, right: 1200, bottom: 820 };
        assert!(!rect_fills_monitor_workarea(floating, false, 0, 0, 1920, 1080, 28, 1034));
        // Maximized window filling workarea DOES trigger blur on its monitor only
        assert!(rect_fills_monitor_workarea(chrome, true, 0, 0, 1920, 1080, 28, 1034));
        assert!(!rect_fills_monitor_workarea(chrome, true, -1920, 0, 0, 864, 35, 818));
    }

    #[test]
    fn exe_path_normalizer_handles_quotes_and_case() {
        assert_eq!(
            normalize_exe_cmp("\"C:\\Apps\\GlassDock.exe\""),
            normalize_exe_cmp("c:\\apps\\glassdock.exe")
        );
        assert!(current_windows_user_id().is_some());
    }
}

pub fn execute_power_action(action: &str) {
    match action {
        "lock" => unsafe {
            let _ = LockWorkStation();
        },
        "sleep" => {
            let _ = Command::new("rundll32.exe")
                .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        "signout" => unsafe {
            cleanup_system_state();
            let _ = ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_MAJOR_OTHER);
        },
        "restart" => {
            cleanup_system_state();
            let _ = Command::new("shutdown")
                .args(["/r", "/t", "0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        "shutdown" => {
            cleanup_system_state();
            let _ = Command::new("shutdown")
                .args(["/s", "/t", "0"])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        _ => {}
    }
}
