use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub dock: DockConfig,
    pub weather: WeatherConfig,
    pub pinned_apps: Vec<PinnedApp>,
    pub custom_apps: Vec<CustomApp>,
    pub hidden_apps: Vec<String>,
    pub app_categories: HashMap<String, String>,
    pub app_usage: HashMap<String, u64>,
    pub categories: Vec<CategoryDef>,
    pub pinned_tray_apps: Vec<String>,
    pub initialized_default_pins: bool,
    pub compact_muelle_v1: bool,
    pub compact_muelle_v2: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DockConfig {
    pub icon_size: u32,
    pub magnification: f64,
    pub bottom_margin: i32,
    pub window_corner_radius: u32,
    pub auto_hide: bool,
    pub hide_windows_taskbar: bool,
    pub glass_mode: String, // "auto" | "wallpaper" | "dark"
    pub dock_style: String, // "muelle" | "classic"
    pub font_style: String, // "macos" | "jakarta" | "segoe"
    pub blur_strength: u32,
    pub glass_opacity: f64,
    pub accent_color: String,
    pub show_weather: bool,
    pub show_media: bool,
    pub show_recycle_bin: bool,
    pub clock_24h: bool,
    pub hotkey: String,
    pub island_hotkey: String,
    pub start_with_windows: bool,
    pub language: String, // "en" | "vi"
    pub launchpad_sort: String, // "name_asc" | "name_desc" | "most_used" | "category"
    pub dynamic_island_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherConfig {
    pub city: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub unit: String, // "C" | "F"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinnedApp {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub working_dir: String,
    #[serde(default)]
    pub icon_key: Option<String>,
    #[serde(default)]
    pub aumid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomApp {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub working_dir: String,
    #[serde(default)]
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryDef {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub builtin: bool,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            icon_size: 28,
            magnification: 1.38,
            bottom_margin: 4,
            window_corner_radius: 12,
            auto_hide: false,
            hide_windows_taskbar: true,
            glass_mode: "auto".to_string(),
            dock_style: "muelle".to_string(),
            font_style: "macos".to_string(),
            blur_strength: 28,
            glass_opacity: 0.42,
            accent_color: "#4CC2FF".to_string(),
            show_weather: true,
            show_media: true,
            show_recycle_bin: true,
            clock_24h: true,
            hotkey: "Alt+Space".to_string(),
            island_hotkey: "Alt+D".to_string(),
            start_with_windows: false,
            language: "en".to_string(),
            launchpad_sort: "name_asc".to_string(),
            dynamic_island_enabled: true,
        }
    }
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            city: String::new(),
            latitude: None,
            longitude: None,
            unit: "C".to_string(),
        }
    }
}

pub fn default_categories() -> Vec<CategoryDef> {
    vec![
        CategoryDef { id: "all".into(), name: "All Apps".into(), color: "#CBD5E1".into(), builtin: true },
        CategoryDef { id: "creative".into(), name: "Creative".into(), color: "#A855F7".into(), builtin: true },
        CategoryDef { id: "development".into(), name: "Development".into(), color: "#3B82F6".into(), builtin: true },
        CategoryDef { id: "internet".into(), name: "Internet".into(), color: "#0EA5E9".into(), builtin: true },
        CategoryDef { id: "games".into(), name: "Games".into(), color: "#10B981".into(), builtin: true },
        CategoryDef { id: "utilities".into(), name: "Utilities".into(), color: "#F59E0B".into(), builtin: true },
    ]
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            dock: DockConfig::default(),
            weather: WeatherConfig::default(),
            pinned_apps: Vec::new(),
            custom_apps: Vec::new(),
            hidden_apps: Vec::new(),
            app_categories: HashMap::new(),
            app_usage: HashMap::new(),
            categories: default_categories(),
            pinned_tray_apps: Vec::new(),
            initialized_default_pins: false,
            compact_muelle_v1: true,
            compact_muelle_v2: true,
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join("GlassDock");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn icon_cache_dir() -> PathBuf {
    static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();
    CACHE_DIR
        .get_or_init(|| {
            let dir = data_dir().join("icon-cache");
            let _ = fs::create_dir_all(&dir);
            // Thread-safe one-time upgrade migration so raw Win32/Metro cached PNGs regenerate via icon_studio
            let stamp = dir.join(".studio_v3");
            if !stamp.exists() {
                if let Ok(entries) = fs::read_dir(&dir) {
                    for e in entries.flatten() {
                        let p = e.path();
                        if p.extension()
                            .and_then(|s| s.to_str())
                            .map(|s| s.eq_ignore_ascii_case("png"))
                            .unwrap_or(false)
                        {
                            let _ = fs::remove_file(p);
                        }
                    }
                }
                let _ = fs::write(&stamp, b"v3");
            }
            dir
        })
        .clone()
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

pub fn weather_cache_path() -> PathBuf {
    data_dir().join("weather-cache.json")
}

pub fn apps_cache_path() -> PathBuf {
    data_dir().join("apps-cache.json")
}

pub fn wallpaper_cache_paths() -> (PathBuf, PathBuf, PathBuf) {
    let dir = data_dir();
    (
        dir.join("wallpaper-cache.sig"),
        dir.join("wallpaper-glass.jpg"),
        dir.join("wallpaper-lp.jpg"),
    )
}

impl AppConfig {
    pub fn load() -> Self {
        let path = config_path();
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&content) {
                // Seamlessly migrate legacy builtin categories (Work/Browsers/Misc) -> reference 6-card layout
                // while preserving any custom user-created categories!
                let has_legacy_builtins = cfg.categories.iter().any(|c| {
                    c.builtin && matches!(c.id.as_str(), "work" | "browsers" | "misc")
                });
                if cfg.categories.is_empty() || has_legacy_builtins {
                    let custom: Vec<CategoryDef> = cfg
                        .categories
                        .into_iter()
                        .filter(|c| !c.builtin)
                        .collect();
                    cfg.categories = default_categories();
                    cfg.categories.extend(custom);
                    for val in cfg.app_categories.values_mut() {
                        match val.as_str() {
                            "browsers" => *val = "internet".into(),
                            "work" | "misc" => *val = "utilities".into(),
                            _ => {}
                        }
                    }
                    let _ = cfg.save();
                }
                if !content.contains("\"dock_style\"") {
                    // One-time upgrade to Muelle Liquid Glass Dock + Top Menu Bar style
                    cfg.dock.dock_style = "muelle".into();
                }
                if !cfg.compact_muelle_v2 {
                    // One-time upgrade to ultra-compact sleek Muelle dock proportions (more screen space!)
                    cfg.compact_muelle_v1 = true;
                    cfg.compact_muelle_v2 = true;
                    if cfg.dock.icon_size > 29 {
                        cfg.dock.icon_size = 28;
                    }
                    if cfg.dock.bottom_margin > 5 {
                        cfg.dock.bottom_margin = 4;
                    }
                    if cfg.dock.magnification > 1.40 {
                        cfg.dock.magnification = 1.38;
                    }
                    let _ = cfg.save();
                }
                cfg.sanitize();
                return cfg;
            }
        }
        Self::default()
    }

    pub fn sanitize(&mut self) {
        self.dock.icon_size = self.dock.icon_size.clamp(24, 68);
        self.dock.magnification = self.dock.magnification.clamp(1.0, 1.9);
        self.dock.bottom_margin = self.dock.bottom_margin.clamp(3, 48);
        self.dock.window_corner_radius = self.dock.window_corner_radius.min(20);
        self.dock.blur_strength = self.dock.blur_strength.clamp(8, 48);
        self.dock.glass_opacity = self.dock.glass_opacity.clamp(0.18, 0.85);
        if !matches!(self.dock.glass_mode.as_str(), "auto" | "wallpaper" | "dark") {
            self.dock.glass_mode = "auto".into();
        }
        if !matches!(self.dock.dock_style.as_str(), "muelle" | "classic") {
            self.dock.dock_style = "muelle".into();
        }
        if !matches!(self.dock.font_style.as_str(), "macos" | "jakarta" | "segoe") {
            self.dock.font_style = "macos".into();
        }
        if !matches!(self.weather.unit.as_str(), "C" | "F") {
            self.weather.unit = "C".into();
        }
        if !self.categories.iter().any(|c| c.id == "all") {
            self.categories.insert(
                0,
                CategoryDef {
                    id: "all".into(),
                    name: "All Apps".into(),
                    color: "#CBD5E1".into(),
                    builtin: true,
                },
            );
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = config_path();
        let tmp = path.with_extension("json.tmp");
        let data = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&tmp, data).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).or_else(|_| {
            let _ = fs::remove_file(&path);
            fs::rename(&tmp, &path)
        }).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.dock.font_style, "macos");
        cfg.dock.icon_size = 999;
        cfg.dock.magnification = 0.2;
        cfg.dock.font_style = "invalid_font".into();
        cfg.sanitize();
        assert_eq!(cfg.dock.icon_size, 68);
        assert_eq!(cfg.dock.magnification, 1.0);
        assert_eq!(cfg.dock.font_style, "macos");
        assert!(cfg.categories.len() >= 6);
    }
}
