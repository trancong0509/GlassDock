use crate::config::{apps_cache_path, icon_cache_dir, AppConfig, PinnedApp};
use image::{ImageBuffer, Rgba};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IBindCtx, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::{
    FOLDERID_AppsFolder, IEnumIDList, IShellFolder, IShellItem, IShellItemImageFactory,
    IShellLinkW, SHBindToObject, SHCreateItemFromParsingName,
    SHGetKnownFolderIDList, ShellExecuteW, ShellLink, SHCONTF_NONFOLDERS, SHGDN_FORPARSING,
    SHGDN_NORMAL, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::Shell::Common::{ITEMIDLIST, STRRET};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumChildWindows, EnumWindows, GetAncestor, GetClassNameW,
    GetLastActivePopup, GetLayeredWindowAttributes, GetWindow, GetWindowLongW, GetWindowPlacement,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, PostMessageW, SendMessageTimeoutW, SetForegroundWindow,
    ShowWindowAsync, SwitchToThisWindow, ASFW_ANY, GA_ROOTOWNER, GWL_EXSTYLE, GW_OWNER,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, SC_CLOSE, SC_MINIMIZE, SC_RESTORE,
    SMTO_ABORTIFHUNG, SW_MINIMIZE, SW_RESTORE, SW_SHOW, WINDOWPLACEMENT, WM_CLOSE, WM_SYSCOMMAND,
    WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub path: String,
    pub args: String,
    pub working_dir: String,
    pub aumid: Option<String>,
    pub icon_key: String,
    pub category: String,
    pub usage: u64,
    pub is_custom: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunningWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub exe_path: String,
    pub exe_name: String,
    pub aumid: Option<String>,
    pub icon_key: String,
    pub is_active: bool,
    pub is_minimized: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DockWindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub is_active: bool,
    pub is_minimized: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DockItemView {
    pub id: String,
    pub name: String,
    pub path: String,
    pub args: String,
    pub working_dir: String,
    pub aumid: Option<String>,
    pub icon_key: String,
    pub pinned: bool,
    pub running: bool,
    pub active: bool,
    pub hwnds: Vec<isize>,
    pub windows: Vec<DockWindowInfo>,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn hash_key(input: &str) -> String {
    let mut h = DefaultHasher::new();
    input.to_lowercase().hash(&mut h);
    format!("{:016x}", h.finish())
}

pub fn auto_categorize(name: &str, path: &str) -> &'static str {
    let s = format!("{} {}", name, path).to_lowercase();
    if [
        "blender", "photoshop", "illustrator", "premiere", "after effects", "lightroom",
        "davinci", "figma", "canva", "gimp", "inkscape", "krita", "obs", "capcut", "filmora",
        "audacity", "fl studio", "ableton", "cinema 4d", "maya", "houdini", "zbrush",
        "substance", "unreal", "unity", "godot", "cavalry", "pureref", "aseprite", "clip studio",
        "paint", "photos", "camera", "snipping", "media player", "vlc", "spotify", "music",
        "itunes", "shadowtube", "keynote", "pages", "realtek audio", "purified voice",
    ]
    .iter()
    .any(|k| s.contains(k))
    {
        return "creative";
    }
    if [
        "visual studio", "code", "cursor", "windsurf", "antigravity", "terminal", "powershell",
        "cmd", "git", "github", "docker", "python", "idle", "node", "rust", "intellij", "pycharm",
        "webstorm", "clion", "android studio", "postman", "insomnia", "wsl", "ubuntu",
        "dbeaver", "pgadmin", "mysql", "sqlite", "putty", "psftp", "pageant", "wireshark",
        "ltspice", "matlab", "kicad", "arduino", "altium", "proteus", "keil", "stm32",
        "quartus", "vivado", "sublime", "notepad++", "neovim", "vim", "cmder", "alacritty",
        "raspberry pi", "claude", "chatgpt", "skydive",
    ]
    .iter()
    .any(|k| s.contains(k))
    {
        return "development";
    }
    if [
        "chrome", "edge", "firefox", "brave", "opera", "vivaldi", "arc", "coccoc", "cốc cốc",
        "tor browser", "safari", "waterfox", "zen browser", "internet explorer",
        "zalo", "whatsapp", "telegram", "messenger", "discord", "slack", "teams", "zoom",
        "skype", "mail", "outlook", "icloud", "find my", "tailscale", "cloudflare", "warp",
        "vpn", "download manager", "idman", "ip scanner", "quick assist", "remote desktop",
        "anydesk", "teamviewer", "parsec",
    ]
    .iter()
    .any(|k| s.contains(k))
    {
        return "internet";
    }
    if [
        "steam", "epic games", "ea ", "ea app", "xbox", "game bar", "riot", "valorant",
        "league of legends", "genshin", "honkai", "minecraft", "roblox", "ubisoft", "battle.net",
        "gog", "mumu", "bluestacks", "ldplayer", "nvidia", "amd software", "geforce", "razer",
        "logitech g", "game", "solitaire", "retroarch", "ppsspp", "dolphin", "yuzu", "ryujinx",
        "overwolf", "metatft", "outplayed",
    ]
    .iter()
    .any(|k| s.contains(k))
    {
        return "games";
    }
    "utilities"
}

fn should_skip_shortcut_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("uninstall")
        || lower.contains("remove ")
        || lower.contains("readme")
        || lower.contains("read me")
        || lower.contains("help")
        || lower.contains("manual")
        || lower.contains("documentation")
        || lower.contains("license")
        || lower.contains("website")
        || lower.contains("visit ")
        || lower.contains("release notes")
        || lower.contains("changelog")
        || lower.contains("faqs")
        || lower.contains("faq ")
        || lower.starts_with("about ")
        || lower.starts_with("install ")
        || lower.starts_with("edit ")
        || lower.starts_with("unins")
        || lower.contains("reset preferences")
        || lower.ends_with(" skinned")
}

fn should_skip_aumid(aumid: &str) -> bool {
    let lower = aumid.to_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || [".rtf", ".txt", ".pdf", ".chm", ".htm", ".html", ".url", ".doc", ".docx", ".md", ".ini", ".msi"]
            .iter()
            .any(|ext| lower.ends_with(ext))
}

/// Converts a Win32 HBITMAP (32bpp BGRA) into a crisp RGBA PNG saved to `dest_path`.
fn save_hbitmap_to_png(hbmp: HBITMAP, dest_path: &Path) -> bool {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(
            hbmp,
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut _),
        ) == 0
        {
            return false;
        }
        let width = bm.bmWidth;
        let height = bm.bmHeight.abs();
        if width <= 0 || height <= 0 || width > 1024 || height > 1024 {
            return false;
        }

        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return false;
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let lines = GetDIBits(
            hdc,
            hbmp,
            0,
            height as u32,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);
        if lines == 0 {
            return false;
        }

        // Check if alpha channel is entirely zero (legacy opaque bitmap)
        let has_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);

        // Convert BGRA (potentially premultiplied) -> RGBA
        let mut rgba = vec![0u8; pixels.len()];
        for (src, dst) in pixels.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
            let b = src[0];
            let g = src[1];
            let r = src[2];
            let a = if has_alpha { src[3] } else { 255 };
            if has_alpha && a > 0 && a < 255 {
                // Un-premultiply if RGB <= A to avoid dark halos
                if r <= a && g <= a && b <= a {
                    let af = a as f32 / 255.0;
                    dst[0] = ((r as f32 / af).min(255.0)) as u8;
                    dst[1] = ((g as f32 / af).min(255.0)) as u8;
                    dst[2] = ((b as f32 / af).min(255.0)) as u8;
                } else {
                    dst[0] = r;
                    dst[1] = g;
                    dst[2] = b;
                }
                dst[3] = a;
            } else if a == 0 {
                dst[0] = 0;
                dst[1] = 0;
                dst[2] = 0;
                dst[3] = 0;
            } else {
                dst[0] = r;
                dst[1] = g;
                dst[2] = b;
                dst[3] = a;
            }
        }

        if let Some(img) = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(width as u32, height as u32, rgba) {
            let normalized = crate::win::icon_studio::normalize_icon_image(img);
            // Atomic write (temp file -> rename) so concurrent icon threads and WebView2 never read partial PNGs
            static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let tmp_path = dest_path.with_extension(format!("{}.tmp.png", seq));
            if normalized.save(&tmp_path).is_ok() {
                if std::fs::rename(&tmp_path, dest_path).is_ok() || dest_path.exists() {
                    let _ = std::fs::remove_file(&tmp_path);
                    return true;
                }
                let _ = std::fs::remove_file(&tmp_path);
            }
        }
        false
    }
}

/// Extract crisp 128x128 shell icon for an IShellItem into the icon cache.
fn extract_shell_item_icon(item: &IShellItem, key: &str) -> bool {
    let dest = icon_cache_dir().join(format!("{}.png", key));
    if dest.exists() {
        return true;
    }
    unsafe {
        if let Ok(factory) = item.cast::<IShellItemImageFactory>() {
            let flags = SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK;
            if let Ok(hbmp) = factory.GetImage(SIZE { cx: 128, cy: 128 }, flags) {
                let ok = save_hbitmap_to_png(hbmp, &dest);
                let _ = DeleteObject(hbmp);
                if ok {
                    return true;
                }
            }
            if let Ok(hbmp) = factory.GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_BIGGERSIZEOK) {
                let ok = save_hbitmap_to_png(hbmp, &dest);
                let _ = DeleteObject(hbmp);
                if ok {
                    return true;
                }
            }
        }
    }
    false
}

/// Extract crisp icon for any file path (.exe, .lnk, .ico, etc.)
pub fn ensure_icon_for_path(path: &str) -> String {
    let key = hash_key(path);
    let dest = icon_cache_dir().join(format!("{}.png", key));
    if dest.exists() {
        return key;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wide = to_wide(path);
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) {
            let _ = extract_shell_item_icon(&item, &key);
        }
    }
    key
}

/// Extract crisp icon for an AppsFolder AUMID
pub fn ensure_icon_for_aumid(aumid: &str) -> String {
    let key = hash_key(&format!("aumid:{}", aumid));
    let dest = icon_cache_dir().join(format!("{}.png", key));
    if dest.exists() {
        return key;
    }
    let parsing = format!("shell:AppsFolder\\{}", aumid);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wide = to_wide(&parsing);
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) {
            let _ = extract_shell_item_icon(&item, &key);
        }
    }
    key
}

fn resolve_lnk(lnk_path: &Path) -> Option<(String, String, String)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        let wide = to_wide(&lnk_path.to_string_lossy());
        persist.Load(PCWSTR(wide.as_ptr()), STGM_READ).ok()?;

        let mut target_buf = [0u16; 1024];
        let _ = link.GetPath(&mut target_buf, std::ptr::null_mut(), 0);
        let target = wide_slice_to_string(&target_buf);

        let mut args_buf = [0u16; 1024];
        let _ = link.GetArguments(&mut args_buf);
        let args = wide_slice_to_string(&args_buf);

        let mut wd_buf = [0u16; 1024];
        let _ = link.GetWorkingDirectory(&mut wd_buf);
        let wd = wide_slice_to_string(&wd_buf);

        if target.is_empty() {
            None
        } else {
            Some((target, args, wd))
        }
    }
}

fn wide_slice_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn strret_to_string(folder: &IShellFolder, pidl: *const ITEMIDLIST, flags: windows::Win32::UI::Shell::SHGDNF) -> Option<String> {
    unsafe {
        let mut strret = STRRET::default();
        folder.GetDisplayNameOf(pidl, flags, &mut strret).ok()?;
        let mut pwstr = PWSTR::null();
        if windows::Win32::UI::Shell::StrRetToStrW(&mut strret, Some(pidl), &mut pwstr).is_ok()
            && !pwstr.is_null()
        {
            let s = pwstr.to_string().ok();
            CoTaskMemFree(Some(pwstr.0 as *const _));
            return s;
        }
        None
    }
}

fn collect_start_menu_lnks(dir: &Path, map: &mut HashMap<String, (String, String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_start_menu_lnks(&p, map);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                if should_skip_shortcut_name(stem) {
                    continue;
                }
                if let Some((target, args, wd)) = resolve_lnk(&p) {
                    if target.to_lowercase().ends_with(".exe") && Path::new(&target).exists() {
                        map.entry(stem.to_lowercase())
                            .or_insert((target, args, wd));
                    }
                }
            }
        }
    }
}

/// Discover all real installed Windows apps via FOLDERID_AppsFolder + Start Menu + custom apps.
pub fn scan_installed_apps(cfg: &AppConfig) -> Vec<InstalledApp> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    // Build lookup from Start Menu .lnk shortcuts so desktop apps get their exact .exe paths too
    let mut lnk_targets: HashMap<String, (String, String, String)> = HashMap::new();
    if let Ok(pd) = std::env::var("ProgramData") {
        let dir = PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs");
        collect_start_menu_lnks(&dir, &mut lnk_targets);
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        let dir = PathBuf::from(ad).join(r"Microsoft\Windows\Start Menu\Programs");
        collect_start_menu_lnks(&dir, &mut lnk_targets);
    }

    let hidden_set: HashSet<String> = cfg.hidden_apps.iter().cloned().collect();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut apps: Vec<InstalledApp> = Vec::new();

    // 1. Enumerate FOLDERID_AppsFolder (all installed Win32 + UWP + Store apps with native high-res icons)
    unsafe {
        if let Ok(folder_pidl) = SHGetKnownFolderIDList(&FOLDERID_AppsFolder, 0, None) {
            if let Ok(folder) = SHBindToObject::<_, _, IShellFolder>(None::<&IShellFolder>, folder_pidl, None::<&IBindCtx>) {
                let mut enum_id: Option<IEnumIDList> = None;
                let flags = SHCONTF_NONFOLDERS.0 as u32;
                if folder.EnumObjects(HWND::default(), flags, &mut enum_id).is_ok() {
                    if let Some(enumerator) = enum_id {
                        let mut child_pidl: [*mut ITEMIDLIST; 1] = [std::ptr::null_mut()];
                        let mut fetched = 0u32;
                        while enumerator.Next(&mut child_pidl, Some(&mut fetched)).is_ok() && fetched == 1 {
                            let pidl = child_pidl[0];
                            if !pidl.is_null() {
                                if let (Some(name), Some(aumid)) = (
                                    strret_to_string(&folder, pidl, SHGDN_NORMAL),
                                    strret_to_string(&folder, pidl, SHGDN_FORPARSING),
                                ) {
                                    let trimmed = name.trim().to_string();
                                    let name_key = trimmed.to_lowercase();
                                    if !trimmed.is_empty()
                                        && !should_skip_shortcut_name(&trimmed)
                                        && !should_skip_aumid(&aumid)
                                        && !seen_names.contains(&name_key)
                                    {
                                        let id = hash_key(&format!("app:{}", aumid));
                                        if !hidden_set.contains(&id) {
                                            seen_names.insert(name_key.clone());

                                            // Combine folder_pidl + child_pidl via parsing name for icon extraction
                                            let icon_key = hash_key(&format!("aumid:{}", aumid));
                                            let icon_file = icon_cache_dir().join(format!("{}.png", icon_key));
                                            if !icon_file.exists() {
                                                let parsing = format!("shell:AppsFolder\\{}", aumid);
                                                let wide = to_wide(&parsing);
                                                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                                                    PCWSTR(wide.as_ptr()),
                                                    None,
                                                ) {
                                                    let _ = extract_shell_item_icon(&item, &icon_key);
                                                }
                                            }

                                            let (resolved_path, args, wd) = lnk_targets
                                                .get(&name_key)
                                                .cloned()
                                                .unwrap_or_else(|| (String::new(), String::new(), String::new()));

                                            let category = cfg
                                                .app_categories
                                                .get(&id)
                                                .cloned()
                                                .unwrap_or_else(|| auto_categorize(&trimmed, &resolved_path).to_string());
                                            let usage = cfg.app_usage.get(&id).copied().unwrap_or(0);

                                            apps.push(InstalledApp {
                                                id,
                                                name: trimmed,
                                                path: resolved_path,
                                                args,
                                                working_dir: wd,
                                                aumid: Some(aumid),
                                                icon_key,
                                                category,
                                                usage,
                                                is_custom: false,
                                            });
                                        }
                                    }
                                }
                                CoTaskMemFree(Some(pidl as *const _));
                            }
                        }
                    }
                }
            }
            CoTaskMemFree(Some(folder_pidl as *const _));
        }
    }

    // 2. Add any user-added custom apps
    for c in &cfg.custom_apps {
        if hidden_set.contains(&c.id) {
            continue;
        }
        let icon_key = ensure_icon_for_path(&c.path);
        let category = cfg
            .app_categories
            .get(&c.id)
            .cloned()
            .filter(|x| !x.is_empty())
            .or_else(|| if c.category.is_empty() { None } else { Some(c.category.clone()) })
            .unwrap_or_else(|| auto_categorize(&c.name, &c.path).to_string());
        let usage = cfg.app_usage.get(&c.id).copied().unwrap_or(0);
        apps.push(InstalledApp {
            id: c.id.clone(),
            name: c.name.clone(),
            path: c.path.clone(),
            args: c.args.clone(),
            working_dir: c.working_dir.clone(),
            aumid: None,
            icon_key,
            category,
            usage,
            is_custom: true,
        });
    }

    // Ensure File Explorer is always available cleanly
    if !seen_names.contains("file explorer") {
        let exp_path = r"C:\Windows\explorer.exe".to_string();
        let icon_key = ensure_icon_for_path(&exp_path);
        let id = hash_key("builtin:explorer");
        if !hidden_set.contains(&id) {
            apps.push(InstalledApp {
                id: id.clone(),
                name: "File Explorer".into(),
                path: exp_path,
                args: String::new(),
                working_dir: String::new(),
                aumid: None,
                icon_key,
                category: cfg
                    .app_categories
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| "utilities".into()),
                usage: cfg.app_usage.get(&id).copied().unwrap_or(0),
                is_custom: false,
            });
        }
    }

    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

/// Applies current user config overlays (hidden apps, categories, usage counts, custom apps)
/// onto a cached app list so cold-boot Launchpad is 100% accurate before the live scan finishes.
fn apply_config_to_cached_apps(mut apps: Vec<InstalledApp>, cfg: &AppConfig) -> Vec<InstalledApp> {
    let hidden_set: HashSet<&str> = cfg.hidden_apps.iter().map(String::as_str).collect();
    apps.retain(|a| !hidden_set.contains(a.id.as_str()));
    let mut existing_ids: HashSet<String> = HashSet::with_capacity(apps.len());
    for a in &mut apps {
        existing_ids.insert(a.id.clone());
        if let Some(cat) = cfg.app_categories.get(&a.id) {
            if !cat.is_empty() {
                a.category = cat.clone();
            }
        }
        a.usage = cfg.app_usage.get(&a.id).copied().unwrap_or(0);
    }
    for c in &cfg.custom_apps {
        if hidden_set.contains(c.id.as_str()) || existing_ids.contains(&c.id) {
            continue;
        }
        let category = cfg
            .app_categories
            .get(&c.id)
            .cloned()
            .filter(|x| !x.is_empty())
            .or_else(|| {
                if c.category.is_empty() {
                    None
                } else {
                    Some(c.category.clone())
                }
            })
            .unwrap_or_else(|| auto_categorize(&c.name, &c.path).to_string());
        apps.push(InstalledApp {
            id: c.id.clone(),
            name: c.name.clone(),
            path: c.path.clone(),
            args: c.args.clone(),
            working_dir: c.working_dir.clone(),
            aumid: None,
            icon_key: hash_key(&c.path),
            category,
            usage: cfg.app_usage.get(&c.id).copied().unwrap_or(0),
            is_custom: true,
        });
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

/// Fast (<2ms) disk cache load for Launchpad apps so first-boot Launchpad & Dock icons appear
/// immediately without waiting for slow cold-boot `FOLDERID_AppsFolder` COM enumeration.
pub fn load_cached_installed_apps(cfg: &AppConfig) -> Vec<InstalledApp> {
    let path = apps_cache_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(apps) = serde_json::from_str::<Vec<InstalledApp>>(&raw) else {
        return Vec::new();
    };
    apply_config_to_cached_apps(apps, cfg)
}

/// Atomic disk persistence of scanned installed apps for instant next-boot hydration.
pub fn save_cached_installed_apps(apps: &[InstalledApp]) {
    let path = apps_cache_path();
    let tmp = path.with_extension("json.tmp");
    if let Ok(json) = serde_json::to_string(apps) {
        if std::fs::write(&tmp, json).is_ok() {
            if std::fs::rename(&tmp, &path).is_err() {
                let _ = std::fs::remove_file(&path);
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

/// Picks smart real default pinned apps on first launch based on what's actually installed.
pub fn build_default_pins(installed: &[InstalledApp]) -> Vec<PinnedApp> {
    let preferred_order = [
        "file explorer",
        "google chrome",
        "microsoft edge",
        "firefox",
        "visual studio code",
        "cursor",
        "terminal",
        "windows terminal",
        "zalo",
        "telegram",
        "discord",
        "slack",
        "messenger",
        "blender",
        "figma",
        "spotify",
        "notion",
        "calculator",
        "notepad",
        "settings",
    ];

    let mut pins = Vec::new();
    let mut picked = HashSet::new();

    for target in preferred_order {
        if pins.len() >= 9 {
            break;
        }
        if let Some(app) = installed
            .iter()
            .find(|a| a.name.to_lowercase() == target || a.name.to_lowercase().contains(target))
        {
            if picked.insert(app.id.clone()) {
                pins.push(PinnedApp {
                    id: app.id.clone(),
                    name: app.name.clone(),
                    path: app.path.clone(),
                    args: app.args.clone(),
                    working_dir: app.working_dir.clone(),
                    icon_key: Some(app.icon_key.clone()),
                    aumid: app.aumid.clone(),
                });
            }
        }
    }

    // Fill up to 6 pins if fewer matched
    for app in installed {
        if pins.len() >= 6 {
            break;
        }
        if picked.insert(app.id.clone()) {
            pins.push(PinnedApp {
                id: app.id.clone(),
                name: app.name.clone(),
                path: app.path.clone(),
                args: app.args.clone(),
                working_dir: app.working_dir.clone(),
                icon_key: Some(app.icon_key.clone()),
                aumid: app.aumid.clone(),
            });
        }
    }

    pins
}

fn get_process_exe_path(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size).is_ok();
        let _ = CloseHandle(handle);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

fn get_process_aumid(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut len = 0u32;
        let _ = GetApplicationUserModelId(handle, &mut len, PWSTR::null());
        let res = if len > 1 && len < 512 {
            let mut buf = vec![0u16; len as usize];
            if GetApplicationUserModelId(handle, &mut len, PWSTR(buf.as_mut_ptr())).0 == 0 {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                let s = String::from_utf16_lossy(&buf[..end]);
                if s.is_empty() { None } else { Some(s) }
            } else {
                None
            }
        } else {
            None
        };
        let _ = CloseHandle(handle);
        res
    }
}

struct UwpChildCtx {
    frame_pid: u32,
    child_pid: u32,
}

unsafe extern "system" fn find_uwp_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut UwpChildCtx);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != 0 && pid != ctx.frame_pid {
        ctx.child_pid = pid;
        return BOOL(0);
    }
    BOOL(1)
}

/// Finds the real inner UWP process PID inside an `ApplicationFrameHost.exe` frame window.
fn find_uwp_child_pid(frame_hwnd: HWND, frame_pid: u32) -> Option<u32> {
    let mut ctx = UwpChildCtx {
        frame_pid,
        child_pid: 0,
    };
    unsafe {
        let _ = EnumChildWindows(frame_hwnd, Some(find_uwp_child_proc), LPARAM(&mut ctx as *mut _ as isize));
    }
    (ctx.child_pid != 0).then_some(ctx.child_pid)
}

/// Pure predicate matching Windows Shell Taskbar window eligibility (filters out hidden
/// taskbar-hook stubs like OpenAI's `Skydive` 160x28 `WS_EX_NOACTIVATE` anchor, tool windows,
/// owned modal popups, and zero-opacity ghosts).
fn is_taskbar_eligible_window(
    ex_style: u32,
    has_owner: bool,
    minimized: bool,
    cur_w: i32,
    cur_h: i32,
    norm_w: i32,
    norm_h: i32,
    class_name: &str,
) -> bool {
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return false;
    }
    if (ex_style & WS_EX_NOACTIVATE.0) != 0 {
        return false;
    }
    let has_appwindow = (ex_style & WS_EX_APPWINDOW.0) != 0;
    if has_owner && !has_appwindow {
        return false;
    }
    if class_name.starts_with("OpenAI.Skydive.Taskbar.")
        || matches!(
            class_name,
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
        )
    {
        return false;
    }
    if minimized {
        // Real minimized apps retain a real normal window rect; hidden tray/taskbar stubs use 0x0 or 160x28.
        if norm_w < 80 || norm_h < 45 {
            return false;
        }
    } else if cur_w < 40 || cur_h < 40 {
        return false;
    }
    true
}

struct EnumCtx {
    our_pid: u32,
    fg_hwnd: isize,
    fg_root_owner: isize,
    windows: Vec<RunningWindow>,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumCtx);

    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }

    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if (ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)) != 0 {
        return BOOL(1);
    }

    // Skip cloaked UWP/virtual-desktop windows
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

    // Skip completely invisible 0-alpha layered ghost windows
    if (ex_style & WS_EX_LAYERED.0) != 0 {
        let mut alpha = 255u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && (flags.0 & LWA_ALPHA.0) != 0
            && alpha == 0
        {
            return BOOL(1);
        }
    }

    let title_len = GetWindowTextLengthW(hwnd);
    if title_len <= 0 {
        return BOOL(1);
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == ctx.our_pid {
        return BOOL(1);
    }

    let has_visible_owner = GetWindow(hwnd, GW_OWNER)
        .ok()
        .filter(|o| !o.0.is_null() && IsWindowVisible(*o).as_bool())
        .map(|o| {
            let mut orc = RECT::default();
            let _ = GetWindowRect(o, &mut orc);
            (orc.right - orc.left) >= 40 && (orc.bottom - orc.top) >= 40
        })
        .unwrap_or(false);

    let mut cls_buf = [0u16; 128];
    let cls_len = GetClassNameW(hwnd, &mut cls_buf);
    let class_name = String::from_utf16_lossy(&cls_buf[..cls_len.max(0) as usize]);

    let minimized = IsIconic(hwnd).as_bool();
    let mut rect = RECT::default();
    let _ = GetWindowRect(hwnd, &mut rect);
    let mut wp = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    let (norm_w, norm_h) = if GetWindowPlacement(hwnd, &mut wp).is_ok() {
        (
            wp.rcNormalPosition.right - wp.rcNormalPosition.left,
            wp.rcNormalPosition.bottom - wp.rcNormalPosition.top,
        )
    } else {
        (rect.right - rect.left, rect.bottom - rect.top)
    };

    if !is_taskbar_eligible_window(
        ex_style,
        has_visible_owner,
        minimized,
        rect.right - rect.left,
        rect.bottom - rect.top,
        norm_w,
        norm_h,
        &class_name,
    ) {
        return BOOL(1);
    }

    let mut title_buf = vec![0u16; (title_len + 1) as usize];
    let read = GetWindowTextW(hwnd, &mut title_buf);
    if read <= 0 {
        return BOOL(1);
    }
    let title = String::from_utf16_lossy(&title_buf[..read as usize]);
    if matches!(
        title.as_str(),
        "Program Manager"
            | "Windows Input Experience"
            | "Microsoft Text Input Application"
            | "Start"
            | "Default IME"
    ) {
        return BOOL(1);
    }

    let Some(mut exe_path) = get_process_exe_path(pid) else {
        return BOOL(1);
    };
    let lower_exe = exe_path.to_lowercase();
    if lower_exe.ends_with("textinputhost.exe")
        || lower_exe.ends_with("shellexperiencehost.exe")
        || lower_exe.ends_with("searchhost.exe")
        || lower_exe.ends_with("searchapp.exe")
        || lower_exe.ends_with("startmenuexperiencehost.exe")
        || lower_exe.ends_with("lockapp.exe")
    {
        return BOOL(1);
    }

    let is_uwp_frame = lower_exe.ends_with("applicationframehost.exe");
    let aumid = if is_uwp_frame {
        // Resolve the real inner UWP CoreWindow process (also filters out empty closing/suspended frames)
        if let Some(child_pid) = find_uwp_child_pid(hwnd, pid) {
            if let Some(child_exe) = get_process_exe_path(child_pid) {
                exe_path = child_exe;
            }
            get_process_aumid(child_pid)
        } else if !minimized {
            return BOOL(1);
        } else {
            None
        }
    } else {
        get_process_aumid(pid)
    };

    let exe_name = Path::new(&exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&title)
        .to_string();

    // Prefer native AppsFolder AUMID icon for UWP/MSIX apps so WindowsApps never show a generic stub icon
    let icon_key = if let Some(ref a) = aumid {
        let ak = ensure_icon_for_aumid(a);
        if icon_cache_dir().join(format!("{}.png", ak)).exists() {
            ak
        } else {
            ensure_icon_for_path(&exe_path)
        }
    } else {
        ensure_icon_for_path(&exe_path)
    };

    let h_raw = hwnd.0 as isize;
    ctx.windows.push(RunningWindow {
        hwnd: h_raw,
        pid,
        title,
        exe_path,
        exe_name,
        aumid,
        icon_key,
        is_active: h_raw == ctx.fg_hwnd || h_raw == ctx.fg_root_owner,
        is_minimized: minimized,
    });

    BOOL(1)
}

pub fn enumerate_running_windows() -> Vec<RunningWindow> {
    let fg = crate::win::effective_external_foreground();
    let fg_root_owner = if fg != 0 {
        unsafe { GetAncestor(HWND(fg as *mut _), GA_ROOTOWNER).0 as isize }
    } else {
        0
    };
    let mut ctx = EnumCtx {
        our_pid: std::process::id(),
        fg_hwnd: fg,
        fg_root_owner,
        windows: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_windows_proc), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.windows
}

fn normalize_exe_stem(path_or_name: &str) -> String {
    Path::new(path_or_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(path_or_name)
        .to_lowercase()
}

pub fn build_dock_items(
    cfg: &AppConfig,
    running: &[RunningWindow],
    installed: &[InstalledApp],
) -> Vec<DockItemView> {
    let mut items: Vec<DockItemView> = Vec::new();
    let mut matched_hwnds: HashSet<isize> = HashSet::new();

    for pin in &cfg.pinned_apps {
        let pin_exe = normalize_exe_stem(&pin.path);
        let pin_name_l = pin.name.to_lowercase();
        let pin_aumid_l = pin.aumid.as_deref().unwrap_or("").to_lowercase();
        let mut hwnds = Vec::new();
        let mut windows = Vec::new();
        let mut active = false;

        for w in running {
            let w_exe = normalize_exe_stem(&w.exe_path);
            let w_title_l = w.title.to_lowercase();
            let aumid_match = !pin_aumid_l.is_empty()
                && w.aumid
                    .as_deref()
                    .map(|a| a.eq_ignore_ascii_case(&pin_aumid_l))
                    .unwrap_or(false);
            let exe_match = !pin_exe.is_empty() && pin_exe == w_exe;
            let name_match = (pin_name_l == "file explorer" && w_exe == "explorer")
                || (!pin_name_l.is_empty()
                    && (w_title_l == pin_name_l
                        || (w_exe == "applicationframehost" && w_title_l.contains(&pin_name_l))
                        || (pin_exe.is_empty() && w_exe.contains(&pin_name_l.replace(' ', "")))));

            if aumid_match || exe_match || name_match {
                hwnds.push(w.hwnd);
                windows.push(DockWindowInfo {
                    hwnd: w.hwnd,
                    title: if w.title.trim().is_empty() {
                        pin.name.clone()
                    } else {
                        w.title.clone()
                    },
                    is_active: w.is_active,
                    is_minimized: w.is_minimized,
                });
                matched_hwnds.insert(w.hwnd);
                if w.is_active {
                    active = true;
                }
            }
        }

        let icon_key = pin
            .icon_key
            .clone()
            .filter(|k| !k.is_empty())
            .unwrap_or_else(|| {
                if let Some(ref aumid) = pin.aumid {
                    ensure_icon_for_aumid(aumid)
                } else {
                    ensure_icon_for_path(&pin.path)
                }
            });

        items.push(DockItemView {
            id: pin.id.clone(),
            name: pin.name.clone(),
            path: pin.path.clone(),
            args: pin.args.clone(),
            working_dir: pin.working_dir.clone(),
            aumid: pin.aumid.clone(),
            icon_key,
            pinned: true,
            running: !hwnds.is_empty(),
            active,
            hwnds,
            windows,
        });
    }

    // Group unpinned running windows by AUMID (for UWP/MSIX) or exe_path (for classic Win32)
    let mut grouped: Vec<(String, DockItemView)> = Vec::new();
    for w in running {
        if matched_hwnds.contains(&w.hwnd) {
            continue;
        }
        let group_key = if let Some(ref a) = w.aumid {
            format!("aumid:{}", a.to_lowercase())
        } else if w.exe_name.eq_ignore_ascii_case("ApplicationFrameHost") {
            format!("uwp:{}", w.title.to_lowercase())
        } else {
            w.exe_path.to_lowercase()
        };
        if let Some((_, existing)) = grouped.iter_mut().find(|(k, _)| *k == group_key) {
            existing.hwnds.push(w.hwnd);
            existing.windows.push(DockWindowInfo {
                hwnd: w.hwnd,
                title: if w.title.trim().is_empty() {
                    existing.name.clone()
                } else {
                    w.title.clone()
                },
                is_active: w.is_active,
                is_minimized: w.is_minimized,
            });
            if w.is_active {
                existing.active = true;
            }
        } else {
            let matched_installed = w.aumid.as_deref().and_then(|wa| {
                installed
                    .iter()
                    .find(|a| a.aumid.as_deref().map(|ia| ia.eq_ignore_ascii_case(wa)).unwrap_or(false))
            }).or_else(|| {
                if w.exe_name.eq_ignore_ascii_case("ApplicationFrameHost") {
                    let tl = w.title.to_lowercase();
                    installed.iter().find(|a| {
                        let an = a.name.to_lowercase();
                        an == tl || tl.contains(&an) || an.contains(&tl)
                    })
                } else {
                    None
                }
            });

            let display_name = if let Some(inst) = matched_installed {
                inst.name.clone()
            } else if w.exe_name.eq_ignore_ascii_case("ApplicationFrameHost") {
                w.title.clone()
            } else {
                let mut c = w.exe_name.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().to_string() + c.as_str(),
                    None => w.title.clone(),
                }
            };
            let icon_key = matched_installed
                .map(|a| a.icon_key.clone())
                .filter(|k| icon_cache_dir().join(format!("{}.png", k)).exists())
                .unwrap_or_else(|| w.icon_key.clone());

            grouped.push((
                group_key.clone(),
                DockItemView {
                    id: hash_key(&format!("run:{}", group_key)),
                    name: display_name.clone(),
                    path: w.exe_path.clone(),
                    args: String::new(),
                    working_dir: String::new(),
                    aumid: w.aumid.clone().or_else(|| matched_installed.and_then(|a| a.aumid.clone())),
                    icon_key,
                    pinned: false,
                    running: true,
                    active: w.is_active,
                    hwnds: vec![w.hwnd],
                    windows: vec![DockWindowInfo {
                        hwnd: w.hwnd,
                        title: if w.title.trim().is_empty() {
                            display_name.clone()
                        } else {
                            w.title.clone()
                        },
                        is_active: w.is_active,
                        is_minimized: w.is_minimized,
                    }],
                },
            ));
        }
    }

    for (_, item) in grouped {
        items.push(item);
    }

    items
}

pub fn launch_app(path: &str, args: &str, working_dir: &str, aumid: Option<&str>, run_as_admin: bool) -> bool {
    let verb = if run_as_admin { "runas" } else { "open" };
    let w_verb = to_wide(verb);

    unsafe {
        if let Some(a) = aumid {
            if !a.is_empty() && !run_as_admin {
                let target = format!("shell:AppsFolder\\{}", a);
                let w_exp = to_wide("explorer.exe");
                let w_arg = to_wide(&target);
                let res = ShellExecuteW(
                    None,
                    PCWSTR(w_verb.as_ptr()),
                    PCWSTR(w_exp.as_ptr()),
                    PCWSTR(w_arg.as_ptr()),
                    PCWSTR::null(),
                    SW_SHOW,
                );
                if (res.0 as isize) > 32 {
                    return true;
                }
            }
        }

        if path.is_empty() {
            return false;
        }
        let w_file = to_wide(path);
        let w_args = to_wide(args);
        let w_dir = to_wide(working_dir);
        let res = ShellExecuteW(
            None,
            PCWSTR(w_verb.as_ptr()),
            PCWSTR(w_file.as_ptr()),
            if args.is_empty() { PCWSTR::null() } else { PCWSTR(w_args.as_ptr()) },
            if working_dir.is_empty() { PCWSTR::null() } else { PCWSTR(w_dir.as_ptr()) },
            SW_SHOW,
        );
        (res.0 as isize) > 32
    }
}

unsafe fn is_window_open_visible(hwnd: HWND) -> bool {
    if hwnd.0.is_null() || !IsWindow(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
        return false;
    }
    let mut cloaked: u32 = 0;
    let _ = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut _,
        std::mem::size_of::<u32>() as u32,
    );
    cloaked == 0
}

unsafe fn smart_minimize_window(hwnd: HWND) {
    if !is_window_open_visible(hwnd) || IsIconic(hwnd).as_bool() {
        return;
    }
    // Path 1: Instant async minimize for all Medium-integrity apps (Win32, Electron, Tcl/Tk, Apple iTunes, UWP).
    // Fails instantaneously (~0.01ms, ERROR_ACCESS_DENIED) on Elevated/Admin windows without blocking.
    if ShowWindowAsync(hwnd, SW_MINIMIZE).as_bool() {
        std::thread::sleep(std::time::Duration::from_millis(120));
        if IsIconic(hwnd).as_bool() || !is_window_open_visible(hwnd) {
            return;
        }
    }
    // Path 2: Official UIPI-safe WM_SYSCOMMAND(SC_MINIMIZE) for Elevated/Admin apps (Task Manager, Services, MMC, ODBC).
    let mut res = 0usize;
    let ok = SendMessageTimeoutW(
        hwnd,
        WM_SYSCOMMAND,
        WPARAM(SC_MINIMIZE as usize),
        LPARAM(0),
        SMTO_ABORTIFHUNG,
        900,
        Some(&mut res),
    )
    .0 != 0;
    if !ok && is_window_open_visible(hwnd) && !IsIconic(hwnd).as_bool() {
        let _ = PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
    }
}

unsafe fn smart_restore_window(hwnd: HWND) {
    if !IsIconic(hwnd).as_bool() {
        return;
    }
    if ShowWindowAsync(hwnd, SW_RESTORE).as_bool() {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if !IsIconic(hwnd).as_bool() {
            return;
        }
    }
    let mut res = 0usize;
    let ok = SendMessageTimeoutW(
        hwnd,
        WM_SYSCOMMAND,
        WPARAM(SC_RESTORE as usize),
        LPARAM(0),
        SMTO_ABORTIFHUNG,
        600,
        Some(&mut res),
    )
    .0 != 0;
    if !ok && IsIconic(hwnd).as_bool() {
        let _ = PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0));
    }
}

/// Toggles an app's window(s) cleanly using hybrid `ShowWindowAsync` + UIPI-safe `WM_SYSCOMMAND`
/// + `SwitchToThisWindow` + modal popup resolution. Works reliably across normal Win32, Electron,
/// Qt6, Tcl/Tk, Apple iTunes, UWP `ApplicationFrameHost`, multi-window apps, AND elevated/Admin windows.
/// Returns `true` if a live window was handled, or `false` if all HWNDs were stale (caller should launch).
pub fn focus_or_toggle_window(hwnd_raw: isize, all_hwnds: &[isize]) -> bool {
    let mut valid_hwnds: Vec<isize> = all_hwnds
        .iter()
        .copied()
        .filter(|&h| h != 0 && unsafe { is_window_open_visible(HWND(h as *mut _)) })
        .collect();
    if valid_hwnds.is_empty() && hwnd_raw != 0 && unsafe { is_window_open_visible(HWND(hwnd_raw as *mut _)) } {
        valid_hwnds.push(hwnd_raw);
    }
    if valid_hwnds.is_empty() {
        return false;
    }

    let effective_fg = crate::win::effective_external_foreground();
    let fg_root = if effective_fg != 0 {
        unsafe { GetAncestor(HWND(effective_fg as *mut _), GA_ROOTOWNER).0 as isize }
    } else {
        0
    };
    let active_match = valid_hwnds
        .iter()
        .copied()
        .find(|&h| h == effective_fg || (fg_root != 0 && h == fg_root));

    unsafe {
        if let Some(active_raw) = active_match {
            let active_hwnd = HWND(active_raw as *mut _);
            if is_window_open_visible(active_hwnd) && !IsIconic(active_hwnd).as_bool() {
                // Minimize the active window and any companion non-minimized windows of this app
                smart_minimize_window(active_hwnd);
                for &other_raw in &valid_hwnds {
                    if other_raw != active_raw {
                        smart_minimize_window(HWND(other_raw as *mut _));
                    }
                }
                crate::win::set_last_external_foreground(0);
                return true;
            }
        }

        // Restore any minimized windows of this app cleanly, then focus the primary window (or its active modal popup)
        let mut restored_any = false;
        for &h_raw in &valid_hwnds {
            let h = HWND(h_raw as *mut _);
            if IsIconic(h).as_bool() {
                smart_restore_window(h);
                restored_any = true;
            }
        }
        let target_raw = if restored_any {
            valid_hwnds[0]
        } else {
            valid_hwnds
                .iter()
                .copied()
                .find(|&h| !IsIconic(HWND(h as *mut _)).as_bool())
                .unwrap_or(valid_hwnds[0])
        };
        let hwnd = HWND(target_raw as *mut _);
        let lap = GetLastActivePopup(hwnd);
        let focus_hwnd = if !lap.0.is_null() && IsWindow(lap).as_bool() && IsWindowVisible(lap).as_bool() {
            lap
        } else {
            hwnd
        };

        let _ = AllowSetForegroundWindow(ASFW_ANY);
        SwitchToThisWindow(focus_hwnd, true);
        let _ = SetForegroundWindow(focus_hwnd);
        crate::win::set_last_external_foreground(focus_hwnd.0 as isize);
        true
    }
}

/// Restores and brings one specific window (`hwnd_raw`) directly to the foreground (never toggles/minimizes).
/// Used when clicking an individual window thumbnail card in the Dock hover preview strip.
pub fn focus_specific_window(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        if !is_window_open_visible(hwnd) {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            smart_restore_window(hwnd);
        }
        let lap = GetLastActivePopup(hwnd);
        let focus_hwnd =
            if !lap.0.is_null() && IsWindow(lap).as_bool() && IsWindowVisible(lap).as_bool() {
                lap
            } else {
                hwnd
            };
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        SwitchToThisWindow(focus_hwnd, true);
        let _ = SetForegroundWindow(focus_hwnd);
        crate::win::set_last_external_foreground(focus_hwnd.0 as isize);
        true
    }
}

/// Gracefully closes one or more application windows using the official Windows Taskbar protocol:
/// 1. Closes any blocking owned modal popup (`GetLastActivePopup`) first,
/// 2. Sends `WM_SYSCOMMAND(SC_CLOSE)` (works across UIPI on elevated tools like Task Manager, Services,
///    Event Viewer, Resource Monitor, ODBC, as well as Qt6 apps like Telegram and suspended UWP),
/// 3. Falls back to `WM_CLOSE` if still open without a save prompt, OR focuses any newly opened
///    "Save changes?" dialog so the user immediately sees it instead of thinking Close failed.
pub fn close_windows(hwnds: &[isize]) {
    unsafe {
        let mut live: Vec<HWND> = hwnds
            .iter()
            .copied()
            .filter(|&h| h != 0 && IsWindow(HWND(h as *mut _)).as_bool())
            .map(|h| HWND(h as *mut _))
            .collect();
        if live.is_empty() {
            return;
        }

        // Step 1: Dismiss any blocking owned modal popup first (even if hidden while owner minimized)
        for &hwnd in &live {
            let lap = GetLastActivePopup(hwnd);
            if !lap.0.is_null() && lap != hwnd && IsWindow(lap).as_bool() {
                let _ = PostMessageW(lap, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
                let _ = PostMessageW(lap, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(120));

        // Step 2: Primary official Taskbar close (WM_SYSCOMMAND SC_CLOSE)
        for &hwnd in &live {
            if IsWindow(hwnd).as_bool() {
                let _ = PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
            }
        }

        // Step 3: Wait briefly and check if any window still needs WM_CLOSE fallback or has a Save dialog
        for _ in 0..4 {
            std::thread::sleep(std::time::Duration::from_millis(120));
            live.retain(|&h| is_window_open_visible(h));
            if live.is_empty() {
                return;
            }
        }

        for &hwnd in &live {
            let lap = GetLastActivePopup(hwnd);
            if !lap.0.is_null() && lap != hwnd && IsWindowVisible(lap).as_bool() {
                if IsIconic(hwnd).as_bool() {
                    smart_restore_window(hwnd);
                }
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                SwitchToThisWindow(lap, true);
                let _ = SetForegroundWindow(lap);
            } else if !IsWindowEnabled(hwnd).as_bool() {
                if IsIconic(hwnd).as_bool() {
                    smart_restore_window(hwnd);
                }
                SwitchToThisWindow(hwnd, true);
            } else {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }

        for _ in 0..6 {
            std::thread::sleep(std::time::Duration::from_millis(160));
            live.retain(|&h| is_window_open_visible(h));
            if live.is_empty() {
                return;
            }
        }
    }
}

/// macOS-style Force Quit for hung or stubborn apps (like frozen iTunes or unresponsive games).
/// Safely resolves UWP inner child PIDs inside `ApplicationFrameHost.exe` and never terminates
/// `explorer.exe`, `ApplicationFrameHost.exe`, or GlassDock itself.
pub fn force_quit_windows(hwnds: &[isize]) {
    let our_pid = std::process::id();
    let mut target_pids: HashSet<u32> = HashSet::new();

    unsafe {
        for &h_raw in hwnds {
            if h_raw == 0 {
                continue;
            }
            let hwnd = HWND(h_raw as *mut _);
            if !IsWindow(hwnd).as_bool() {
                continue;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == our_pid {
                continue;
            }
            let exe_lower = get_process_exe_path(pid).unwrap_or_default().to_lowercase();
            if exe_lower.ends_with("explorer.exe") {
                // Never kill Windows Explorer shell — just close the folder window!
                let _ = PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
                continue;
            }
            if exe_lower.ends_with("applicationframehost.exe") {
                if let Some(child_pid) = find_uwp_child_pid(hwnd, pid) {
                    if child_pid != our_pid {
                        target_pids.insert(child_pid);
                    }
                }
                let _ = PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
                continue;
            }
            target_pids.insert(pid);
        }

        for pid in target_pids {
            if let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                let _ = TerminateProcess(handle, 1);
                let _ = CloseHandle(handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categorizes_common_apps_accurately() {
        assert_eq!(auto_categorize("Google Chrome", ""), "internet");
        assert_eq!(auto_categorize("Blender 5.3", ""), "creative");
        assert_eq!(auto_categorize("Visual Studio Code", ""), "development");
        assert_eq!(auto_categorize("Zalo", ""), "internet");
        assert_eq!(auto_categorize("Steam", ""), "games");
        assert_eq!(auto_categorize("Calculator", ""), "utilities");
        assert_eq!(auto_categorize("Random App XYZ", ""), "utilities");
    }

    #[test]
    fn filters_skydive_stub_and_modal_popups_but_keeps_real_minimized_apps() {
        // Skydive taskbar anchor: WS_EX_NOACTIVATE | WS_EX_APPWINDOW, minimized, 160x28 normal rect
        assert!(!is_taskbar_eligible_window(
            0x08040100,
            false,
            true,
            160,
            28,
            160,
            28,
            "OpenAI.Skydive.Taskbar.EA4E7533-A736-4DAD-B4E3-14E0E258E0B0"
        ));
        // Real Skydive interactive window (WinUI, normal size, no WS_EX_NOACTIVATE)
        assert!(is_taskbar_eligible_window(
            0x00000100,
            false,
            false,
            900,
            640,
            900,
            640,
            "WinUIDesktopWin32WindowClass"
        ));
        // Real minimized Zalo window (1170x798 normal rect)
        assert!(is_taskbar_eligible_window(
            0x00080100,
            false,
            true,
            160,
            28,
            1170,
            798,
            "Chrome_WidgetWin_1"
        ));
        // Owned modal dialog without WS_EX_APPWINDOW (e.g. iTunes EULA / Save As)
        assert!(!is_taskbar_eligible_window(
            0x00000101,
            true,
            false,
            480,
            320,
            480,
            320,
            "#32770"
        ));
    }

    #[test]
    #[ignore]
    fn live_verify_open_toggle_close_all_pc_apps() {
        // 1. Confirm Skydive ghost stub is NOT in GlassDock's running windows list!
        let initial = enumerate_running_windows();
        let ghost_skydive: Vec<_> = initial
            .iter()
            .filter(|w| w.exe_name.eq_ignore_ascii_case("Skydive") && w.is_minimized)
            .collect();
        println!("INITIAL_RUNNING_WINDOWS={} GHOST_SKYDIVE={}", initial.len(), ghost_skydive.len());
        assert_eq!(ghost_skydive.len(), 0, "Ghost Skydive taskbar stub must never appear on Dock!");

        let test_apps: &[(&str, &str, u64)] = &[
            // Classic Win32
            ("Calculator", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\win32calc.exe", 4000),
            ("Notepad", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\notepad.exe", 4000),
            ("Paint", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\mspaint.exe", 4000),
            ("WordPad", r"{6D809377-6AF0-444B-8957-A3773F02200E}\Windows NT\Accessories\wordpad.exe", 4000),
            ("Character Map", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\charmap.exe", 4000),
            ("SumatraPDF", r"C:\Users\Cong Tran\AppData\Local\SumatraPDF\SumatraPDF.exe", 4500),
            ("WinRAR", r"{6D809377-6AF0-444B-8957-A3773F02200E}\WinRAR\WinRAR.exe", 4500),
            ("PuTTY", "SimonTatham.PuTTY", 4500),
            ("PuTTYgen", r"{6D809377-6AF0-444B-8957-A3773F02200E}\PuTTY\puttygen.exe", 4500),
            ("VLC", r"{6D809377-6AF0-444B-8957-A3773F02200E}\VideoLAN\VLC\vlc.exe", 5500),
            ("Foxit PDF", r"{6D809377-6AF0-444B-8957-A3773F02200E}\Foxit Software\Foxit PDF Reader\FoxitPDFReader.exe", 6500),
            ("Advanced IP Scanner", r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\Advanced IP Scanner\advanced_ip_scanner.exe", 5500),
            ("System Information", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\msinfo32.exe", 5000),
            ("Windows Fax", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WFS.exe", 5500),
            ("Quick Assist", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\quickassist.exe", 6000),
            // Console / Dev
            ("Command Prompt", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cmd.exe", 4000),
            ("PowerShell", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe", 4500),
            ("PowerShell ISE", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\PowerShell_ISE.exe", 6000),
            ("Git Bash", "Microsoft.AutoGenerated.{0FDD9C6B-656B-0F1F-AB08-B1CDBB7067B3}", 5000),
            ("Git CMD", "Microsoft.AutoGenerated.{29591C0F-7C09-B655-C0EB-8544FCA7D1DE}", 5000),
            ("Git GUI", r"{6D809377-6AF0-444B-8957-A3773F02200E}\Git\cmd\git-gui.exe", 5500),
            ("Python 3.15", r"C:\Users\Cong Tran\AppData\Local\Programs\Python\Python315\python.exe", 4500),
            ("IDLE", "Microsoft.AutoGenerated.{1DDDF1ED-2371-EA80-9AF9-FEA31244B1BA}", 5500),
            // Shell / Explorer
            ("File Explorer", "Microsoft.Windows.Explorer", 4500),
            ("Control Panel", "Microsoft.Windows.ControlPanel", 4500),
            ("This PC", "Microsoft.Windows.Computer", 4500),
            ("Admin Tools", "Microsoft.Windows.AdministrativeTools", 4500),
            ("Remote Desktop", "Microsoft.Windows.RemoteDesktop", 4500),
            ("Windows Media Player", "Microsoft.Windows.MediaPlayer32", 5500),
            // Elevated / MMC / System (previously ALL failed with UIPI err=5!)
            ("Services", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\services.msc", 5500),
            ("Task Manager", "Microsoft.AutoGenerated.{923DD477-5846-686B-A659-0FCCD73851A8}", 5500),
            ("Event Viewer", "Microsoft.AutoGenerated.{BB044BFD-25B7-2FAA-22A8-6371A93E0456}", 6000),
            ("Task Scheduler", "Microsoft.AutoGenerated.{C1C6F8AC-40A3-0F5C-146F-65A9DC70BBB4}", 6000),
            ("Computer Management", "Microsoft.AutoGenerated.{8ABD94FB-E7D6-84A6-A997-C918EDDE0AE5}", 6000),
            ("Resource Monitor", "Microsoft.AutoGenerated.{C804BBA7-FA5F-CBF7-8B55-2096E5F972CB}", 6000),
            ("Component Services", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\comexp.msc", 6000),
            ("Print Management", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\printmanagement.msc", 6000),
            ("Windows Firewall", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WF.msc", 6000),
            ("Performance Monitor", "Microsoft.AutoGenerated.{8AA47365-B2B3-1961-69EB-F866E376B12F}", 6000),
            ("Local Security Policy", "Microsoft.AutoGenerated.{BD3F924E-55FB-A1BA-9DE6-B50F9F2460AC}", 6000),
            ("ODBC 64-bit", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\odbcad32.exe", 5000),
            ("System Configuration", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\msconfig.exe", 5500),
            // UWP / ApplicationFrameHost & MSIX (previously risked generic icons & UIPI!)
            ("Settings", "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", 6000),
            ("Photos", "Microsoft.Windows.Photos_8wekyb3d8bbwe!App", 6500),
            ("Windows Security", "Microsoft.Windows.SecHealthUI_cw5n1h2txyewy!SecHealthUI", 6000),
            ("Realtek Audio", "RealtekSemiconductorCorp.RealtekAudioControl_dt26b99r8h8gj!App", 6000),
            ("Windows Backup", "MicrosoftWindows.Client.CBS_cw5n1h2txyewy!WindowsBackup", 6000),
            ("Acer Purified Voice", "IntelligoTechnologyInc.AcerPurifiedVoiceConsole_zzw691tb7va64!App", 6500),
            ("XBOX", "Microsoft.GamingApp_8wekyb3d8bbwe!Microsoft.Xbox.App", 8500),
            ("ChatGPT", "OpenAI.Codex_2p2nqsd0c76g0!App", 7500),
            ("Claude", "Claude_pzs8sxrjxfjjc!Claude", 7500),
            ("Skydive", "OpenAI.Codex_2p2nqsd0c76g0!Skydive", 6000),
            // Office / Electron / Qt6 / Browser / PWA / Modal Dialog App
            ("Word", "Microsoft.Office.WINWORD.EXE.15", 7500),
            ("Excel", "Microsoft.Office.EXCEL.EXE.15", 7500),
            ("PowerPoint", "Microsoft.Office.POWERPNT.EXE.15", 7500),
            ("Microsoft Edge", "MSEdge", 6500),
            ("VS Code", "Microsoft.VisualStudioCode", 7500),
            ("Spotify", r"C:\Users\Cong Tran\AppData\Roaming\Spotify\Spotify.exe", 7500),
            ("Telegram", "Telegram.TelegramDesktop", 9500),
            ("Discord", "com.squirrel.Discord.Discord", 9500),
            ("NVIDIA App", "com.nvidia.nvapp", 8500),
            ("ShadowTube PWA", "Chrome._crx_lijkdhdagagnpckpmhmpmlkbgo", 6000),
            ("iTunes (Modal Test)", "Apple.iTunes", 9000),
        ];

        let mut passed = 0usize;
        let mut failures: Vec<String> = Vec::new();

        for &(name, aumid, wait_ms) in test_apps {
            let before: HashSet<isize> = enumerate_running_windows().into_iter().map(|w| w.hwnd).collect();
            let launched = launch_app("", "", "", Some(aumid), false);
            if !launched {
                let msg = format!("FAIL | {} | launch_app returned false", name);
                println!("{}", msg);
                failures.push(msg);
                continue;
            }

            let mut new_wins: Vec<RunningWindow> = Vec::new();
            let mut waited = 0u64;
            while waited < wait_ms {
                std::thread::sleep(std::time::Duration::from_millis(250));
                waited += 250;
                new_wins = enumerate_running_windows()
                    .into_iter()
                    .filter(|w| !before.contains(&w.hwnd))
                    .collect();
                if !new_wins.is_empty() {
                    std::thread::sleep(std::time::Duration::from_millis(900));
                    new_wins = enumerate_running_windows()
                        .into_iter()
                        .filter(|w| !before.contains(&w.hwnd))
                        .collect();
                    break;
                }
            }

            if new_wins.is_empty() {
                let msg = format!("FAIL | {} | no window appeared within {}ms", name, wait_ms);
                println!("{}", msg);
                failures.push(msg);
                continue;
            }

            let hwnds: Vec<isize> = new_wins.iter().map(|w| w.hwnd).collect();
            let target = hwnds[0];
            let icon_ok = icon_cache_dir().join(format!("{}.png", new_wins[0].icon_key)).exists();

            // Simulate user clicking the app first so it's foreground, then clicking Dock icon to MINIMIZE
            crate::win::set_last_external_foreground(target);
            let _ = focus_or_toggle_window(target, &hwnds);
            std::thread::sleep(std::time::Duration::from_millis(350));
            let min_ok = unsafe {
                IsIconic(HWND(target as *mut _)).as_bool() || !is_window_open_visible(HWND(target as *mut _))
            };

            // Simulate clicking Dock icon AGAIN to RESTORE & FOCUS
            let _ = focus_or_toggle_window(target, &hwnds);
            std::thread::sleep(std::time::Duration::from_millis(450));
            let rest_ok = unsafe {
                is_window_open_visible(HWND(target as *mut _)) && !IsIconic(HWND(target as *mut _)).as_bool()
            };

            // Simulate right-click -> Close Window / Close All Windows
            close_windows(&hwnds);
            let mut closed_ok = false;
            for _ in 0..12 {
                let still_open = hwnds
                    .iter()
                    .any(|&h| unsafe { is_window_open_visible(HWND(h as *mut _)) });
                if !still_open {
                    closed_ok = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }

            let line = format!(
                "{} | {} | exe={} aumid={:?} icon={} | min={} rest={} close={}",
                if min_ok && rest_ok && closed_ok && icon_ok { "PASS" } else { "FAIL" },
                name,
                new_wins[0].exe_name,
                new_wins[0].aumid,
                icon_ok,
                min_ok,
                rest_ok,
                closed_ok
            );
            println!("{}", line);
            if min_ok && rest_ok && closed_ok && icon_ok {
                passed += 1;
            } else {
                failures.push(line);
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }

        println!("\nSUMMARY: {}/{} PASSED, {} FAILED", passed, test_apps.len(), failures.len());
        for f in &failures {
            println!("  -> {}", f);
        }
        assert!(failures.is_empty(), "{} app(s) failed live verification!", failures.len());
    }

    #[test]
    #[ignore]
    fn live_verify_fixed_edge_cases() {
        // 1. Confirm Skydive ghost taskbar stub is 100% filtered out!
        let initial = enumerate_running_windows();
        assert!(
            !initial.iter().any(|w| w.exe_name.eq_ignore_ascii_case("Skydive")),
            "Ghost Skydive taskbar stub must never appear on Dock!"
        );

        let cases: &[(&str, &str, u64, bool)] = &[
            ("WinRAR", r"{6D809377-6AF0-444B-8957-A3773F02200E}\WinRAR\WinRAR.exe", 4500, false),
            ("Git GUI", r"{6D809377-6AF0-444B-8957-A3773F02200E}\Git\cmd\git-gui.exe", 5500, false),
            ("Task Manager", "Microsoft.AutoGenerated.{923DD477-5846-686B-A659-0FCCD73851A8}", 5500, false),
            ("ODBC 64-bit", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\odbcad32.exe", 5500, false),
            ("Services", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\services.msc", 5500, false),
            ("Telegram", "Telegram.TelegramDesktop", 9500, false),
            ("NVIDIA App", "com.nvidia.nvapp", 8500, false),
            ("Discord", "com.squirrel.Discord.Discord", 11000, false),
            ("iTunes (Force Quit fallback)", "Apple.iTunes", 8500, true),
        ];

        let mut failures: Vec<String> = Vec::new();
        for &(name, aumid, wait_ms, allow_force_quit) in cases {
            let before: HashSet<isize> = enumerate_running_windows().into_iter().map(|w| w.hwnd).collect();
            assert!(launch_app("", "", "", Some(aumid), false), "launch failed for {}", name);

            let mut new_wins: Vec<RunningWindow> = Vec::new();
            let mut waited = 0u64;
            while waited < wait_ms {
                std::thread::sleep(std::time::Duration::from_millis(250));
                waited += 250;
                new_wins = enumerate_running_windows()
                    .into_iter()
                    .filter(|w| !before.contains(&w.hwnd))
                    .collect();
                if !new_wins.is_empty() {
                    // For Squirrel/Electron apps like Discord, wait for splash -> main window swap
                    let settle = if name == "Discord" { 3500 } else if name == "Task Manager" { 1400 } else { 1100 };
                    std::thread::sleep(std::time::Duration::from_millis(settle));
                    new_wins = enumerate_running_windows()
                        .into_iter()
                        .filter(|w| !before.contains(&w.hwnd))
                        .collect();
                    if !new_wins.is_empty() {
                        break;
                    }
                }
            }
            if new_wins.is_empty() {
                let m = format!("FAIL | {} | no window appeared", name);
                println!("{}", m);
                failures.push(m);
                continue;
            }

            let hwnds: Vec<isize> = new_wins.iter().map(|w| w.hwnd).collect();
            let target = hwnds[0];
            let icon_ok = icon_cache_dir().join(format!("{}.png", new_wins[0].icon_key)).exists();

            // Bring window to foreground first (simulating the user actively working in the app)
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                SwitchToThisWindow(HWND(target as *mut _), true);
                let _ = SetForegroundWindow(HWND(target as *mut _));
            }
            std::thread::sleep(std::time::Duration::from_millis(200));

            // Toggle OFF (Minimize active app via 1st Dock click)
            crate::win::set_last_external_foreground(target);
            let _ = focus_or_toggle_window(target, &hwnds);
            std::thread::sleep(std::time::Duration::from_millis(450));
            let min_ok = hwnds.iter().all(|&h| unsafe {
                IsIconic(HWND(h as *mut _)).as_bool() || !is_window_open_visible(HWND(h as *mut _))
            });

            // Toggle ON (Restore & Focus via 2nd Dock click)
            let _ = focus_or_toggle_window(target, &hwnds);
            std::thread::sleep(std::time::Duration::from_millis(450));
            let rest_ok = hwnds.iter().any(|&h| unsafe {
                is_window_open_visible(HWND(h as *mut _)) && !IsIconic(HWND(h as *mut _)).as_bool()
            });

            // Close cleanly (and verify Force Quit works for Apple iTunes which ignores WM_CLOSE/Alt+F4)
            close_windows(&hwnds);
            let mut closed_ok = false;
            for _ in 0..10 {
                if !hwnds.iter().any(|&h| unsafe { is_window_open_visible(HWND(h as *mut _)) }) {
                    closed_ok = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            if !closed_ok && allow_force_quit {
                force_quit_windows(&hwnds);
                for _ in 0..10 {
                    if !hwnds.iter().any(|&h| unsafe { is_window_open_visible(HWND(h as *mut _)) }) {
                        closed_ok = true;
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            }

            let ok = icon_ok && min_ok && rest_ok && closed_ok;
            let line = format!(
                "{} | {} | wins={} exe={} icon={} | min={} rest={} close={}",
                if ok { "PASS" } else { "FAIL" },
                name,
                hwnds.len(),
                new_wins[0].exe_name,
                icon_ok,
                min_ok,
                rest_ok,
                closed_ok
            );
            println!("{}", line);
            if !ok {
                failures.push(line);
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        assert!(failures.is_empty(), "Edge cases failed: {:?}", failures);
    }

    #[test]
    fn cached_apps_overlay_applies_hidden_categories_usage_and_custom() {
        let mut cfg = AppConfig::default();
        cfg.hidden_apps.push("id_hidden".into());
        cfg.app_categories.insert("id_keep".into(), "development".into());
        cfg.app_usage.insert("id_keep".into(), 9);
        cfg.custom_apps.push(crate::config::CustomApp {
            id: "id_custom".into(),
            name: "Alpha Tool".into(),
            path: r"C:\Tools\alpha.exe".into(),
            args: String::new(),
            working_dir: String::new(),
            category: "utilities".into(),
        });

        let cached = vec![
            InstalledApp {
                id: "id_keep".into(),
                name: "Zeta App".into(),
                path: r"C:\zeta.exe".into(),
                args: String::new(),
                working_dir: String::new(),
                aumid: None,
                icon_key: "k1".into(),
                category: "utilities".into(),
                usage: 0,
                is_custom: false,
            },
            InstalledApp {
                id: "id_hidden".into(),
                name: "Hidden App".into(),
                path: r"C:\hidden.exe".into(),
                args: String::new(),
                working_dir: String::new(),
                aumid: None,
                icon_key: "k2".into(),
                category: "utilities".into(),
                usage: 0,
                is_custom: false,
            },
        ];

        let json = serde_json::to_string(&cached).unwrap();
        let parsed: Vec<InstalledApp> = serde_json::from_str(&json).unwrap();
        let merged = apply_config_to_cached_apps(parsed, &cfg);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].id, "id_custom");
        assert_eq!(merged[1].id, "id_keep");
        assert_eq!(merged[1].category, "development");
        assert_eq!(merged[1].usage, 9);
    }
}
