// Embedded Pure-Rust Liquid Glass Dynamic Island for GlassDock
// Derived from Rustamic (Dynamic Rust) v1.8.2
// Copyright (C) 2026 AndrewNg (AndrewQng) <https://github.com/AndrewQng/DynamicRust>
// SPDX-License-Identifier: GPL-3.0-only

#![allow(dead_code)]

mod audio;
mod backdrop;
mod browser_bridge;
mod config;
mod control_center;
mod i18n;
mod lyrics;
mod media;
mod notifications;
mod perf;
mod renderer;
mod search;
mod spotify_auth;
mod system;
mod telemetry;
mod tray;
mod ui;
mod widgets;
mod win_app;
mod zodiac;

pub use renderer::{FONT_INTER, FONT_JAKARTA};

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_COMMAND};

/// Thread-safe handle to the embedded Dynamic Island native Direct2D/D3D11 thread running inside GlassDock.
pub struct IslandHandle {
    hwnd: Arc<AtomicIsize>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl IslandHandle {
    /// Spawns the native Liquid Glass Dynamic Island on a lightweight dedicated Win32 STA thread
    /// (`512 KB` stack, zero extra OS processes, zero duplicate tray icon).
    /// When `notch_mode` is true (Muelle style), initializes flush against the top edge as a MacBook Notch.
    pub fn spawn(notch_mode: bool) -> Self {
        let hwnd = Arc::new(AtomicIsize::new(0));
        let hwnd_slot = hwnd.clone();
        let join = std::thread::Builder::new()
            .name("glassdock-dynamic-island".to_string())
            .stack_size(512 * 1024)
            .spawn(move || {
                win_app::run_embedded(hwnd_slot, notch_mode);
            })
            .ok();
        Self {
            hwnd,
            join: Mutex::new(join),
        }
    }

    fn post_cmd(&self, cmd: u32) {
        let raw = self.hwnd.load(Ordering::Acquire);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(raw as *mut core::ffi::c_void),
                    WM_COMMAND,
                    WPARAM(cmd as usize),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn is_running(&self) -> bool {
        self.hwnd.load(Ordering::Acquire) != 0
    }

    pub fn toggle_visible(&self) {
        self.post_cmd(tray::CMD_TOGGLE_VISIBLE);
    }

    pub fn set_visible(&self, visible: bool) {
        self.post_cmd(if visible {
            tray::CMD_SHOW
        } else {
            tray::CMD_HIDE
        });
    }

    pub fn open_studio(&self) {
        self.post_cmd(tray::CMD_OPEN_STUDIO);
    }

    /// Temporarily hides the Island while GlassDock's fullscreen Launchpad is open so it never
    /// overlaps the top-center `Search apps` bar, restoring seamlessly on close.
    pub fn set_suppressed(&self, suppressed: bool) {
        self.post_cmd(if suppressed {
            tray::CMD_SUPPRESS_ON
        } else {
            tray::CMD_SUPPRESS_OFF
        });
    }

    /// Switches live between flush top-edge Notch (Muelle style) and floating Pill (Classic style).
    pub fn set_notch_style(&self, notch: bool) {
        self.post_cmd(if notch {
            tray::CMD_SHAPE_NOTCH
        } else {
            tray::CMD_SHAPE_PILL
        });
    }

    /// Synchronizes GlassDock's selected UI font style ("macos" | "jakarta" | "segoe") live into the Island.
    pub fn set_font_style(&self, style: &str) {
        let cmd = match style {
            "jakarta" => tray::CMD_FONT_JAKARTA,
            "segoe" => tray::CMD_FONT_SEGOE,
            _ => tray::CMD_FONT_MACOS,
        };
        self.post_cmd(cmd);
    }

    /// Raises the Island HWND strictly above sibling topmost windows (e.g., GlassDock's Top Menu Bar).
    pub fn raise_topmost(&self) {
        self.post_cmd(tray::CMD_RAISE_TOPMOST);
    }

    /// Triggers immediate Direct3D11/DXGI GPU cache trim + working-set reclamation inside the Island.
    pub fn trim_ram(&self) {
        self.post_cmd(tray::CMD_TRIM_RAM);
    }

    /// Cleanly destroys the Island window, unhooks WinEvent hooks, drops D3D11/D2D1/DirectComposition
    /// resources, and joins the worker thread (reclaiming 100% of Island RAM).
    pub fn shutdown(&self) {
        self.post_cmd(tray::CMD_QUIT);
        if let Ok(mut guard) = self.join.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
        self.hwnd.store(0, Ordering::Release);
    }
}

impl Drop for IslandHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}
