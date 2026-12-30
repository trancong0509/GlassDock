# GlassDock

> **Ultra-lightweight macOS-inspired Liquid Glass Desktop Shell for Windows 10 & 11** — written in pure Rust (~22–32 MB idle RAM, 0 WebView2 processes when idle).
>
> Giao diện desktop phong cách macOS (Top Menu Bar + Dynamic Island + Liquid Glass Dock + Launchpad + Bo góc cửa sổ) viết bằng Rust siêu nhẹ cho Windows 10/11.

[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20(x64)-0078D6?logo=windows)](#download--install)
[![Release](https://img.shields.io/github/v/release/trancong0509/GlassDock?color=2ea44f&label=Download)](https://github.com/trancong0509/GlassDock/releases/latest)
[![Language](https://img.shields.io/badge/Written%20in-Rust-DEA584?logo=rust)](#build-from-source)
[![License](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)

---

## Download & Install / Tải về & Cài đặt

1. Tải bản mới nhất tại **[GitHub Releases](https://github.com/trancong0509/GlassDock/releases/latest)** ([tải trực tiếp `GlassDock-v1.0.1-win64.zip`](https://github.com/trancong0509/GlassDock/releases/download/v1.0.1/GlassDock-v1.0.1-win64.zip)).
2. Giải nén **`GlassDock-v1.0.1-win64.zip`** ra bất kỳ thư mục nào (giữ `GlassDock.exe`, `GlassDockCorners.exe`, và `WebView2Loader.dll` cùng thư mục).
3. Chạy **`GlassDock.exe`** — không cần cài đặt (portable 100%).
   - *Lưu ý SmartScreen*: Do file chưa ký chứng chỉ thương mại (code-signing), nếu Windows Defender SmartScreen hiện cảnh báo, chọn **More info → Run anyway**.
   - *Thoát an toàn*: Chuột phải vào biểu tượng **GlassDock** ở System Tray (hoặc chuột phải thanh Dock → **Quit GlassDock**) — ứng dụng sẽ tự khôi phục lại Taskbar mặc định của Windows, vùng làm việc (`WorkArea`) và độ ấm màn hình (Night Light).

### Yêu cầu hệ thống / Requirements
- Windows 10 (1903+) hoặc Windows 11 (64-bit).
- Microsoft Edge WebView2 Runtime (đã có sẵn trên Windows 10/11 hiện đại; chỉ khởi chạy lười khi mở Configs/Flyouts và tự giải phóng về `0 MB` sau 25 giây nhàn rỗi).

---

## Key Features / Tính năng nổi bật

- **Native Rust Liquid Glass Dock & Top Menu Bar (~22–32 MB RAM)**
  - Thanh **Top Menu Bar 28 DIP** ở cạnh trên và **Muelle Floating Dock** ở cạnh dưới được vẽ hoàn toàn bằng Rust Native SDF + DirectWrite (không dùng Electron, không giữ WebView2 chạy nền).
  - **Live GPU Acrylic Dock & 4-Corner Backdrop**: Khi phóng to tối đa ứng dụng (Maximized), nền 2 bên thanh Dock dưới và cả 4 góc bo tròn của cửa sổ tự động được làm mờ liền mạch bằng GPU DWM Acrylic (không lộ 4 góc sáng); khi mở cửa sổ nổi hoặc ở màn hình trống (Desktop), lớp mờ tự ẩn hoàn toàn để giữ hình nền gốc sắc nét.
  - **Live DWM Multi-Window Preview**: Rê chuột lên biểu tượng ứng dụng đang chạy ở Dock để xem trực tiếp thumbnail từng cửa sổ/tab theo thời gian thực, click để chuyển nhanh hoặc bấm `×` / chuột giữa để đóng từng cửa sổ.
  - **Khởi động tức thì sau khi bật máy (Zero-Delay Boot)**: Tự khởi động qua Windows Task Scheduler `AtLogOn` (trễ `0s`, ưu tiên `Normal`, chạy cả khi dùng pin, không cần quyền Admin/UAC), kết hợp cache đĩa cho ảnh nền mờ sẵn & danh sách ứng dụng (`apps-cache.json`) và đọc độ sáng bằng Win32 IOCTL `\\.\LCD` thuần (0 PowerShell lúc boot).

- **Integrated Dynamic Island Notch (`Alt + D`)**
  - Tích hợp trực tiếp [AndrewQng/DynamicRust](https://github.com/AndrewQng/DynamicRust) thành một crate nội bộ chạy chung tiến trình — hiển thị đồng hồ, pin, trình phát nhạc + lời bài hát (hỗ trợ tiếng Việt UTF-8 đầy đủ), bộ điều khiển và Dynamic Island Studio mà không tạo thêm tiến trình thừa.

- **Pure Native Rust Fullscreen Launchpad (`Alt + Space`)**
  - Vẽ trực tiếp bằng Rust Win32 (0 tiến trình WebView2, mở tức thì ngay từ lần ấn đầu tiên, tự giải phóng RAM ngay khi đóng) trên nền **hình nền desktop làm mờ chuẩn macOS** tự cập nhật khi bạn đổi wallpaper.
  - Tự động lập chỉ mục toàn bộ ứng dụng Desktop & Microsoft Store với icon tinh chỉnh sạch khung, tìm kiếm tức thì (hỗ trợ gõ tiếng Việt/Unikey), phân loại thẻ kính mờ (All Apps, Creative, Development, Internet, Games, Utilities), sắp xếp, thêm app tùy chỉnh và menu nguồn.

- **macOS Rounded Window Corners (`GlassDockCorners.exe`)**
  - Bo góc mượt cho cả cửa sổ thường lẫn cửa sổ phóng to tối đa (Maximized) trên Windows 10/11.

- **macOS Typography & System Widgets**
  - Kiểu chữ **macOS San Francisco** (`SF Pro` tự nhận diện + nhúng sẵn `Inter v4.1 Variable` hỗ trợ tiếng Việt & CJK đầy đủ, hoặc chuyển sang `Plus Jakarta Sans` / `Segoe UI`).
  - **System Tray gốc trên Top Bar**: Hiện trực tiếp Unikey, Bluetooth, v.v. ngay thanh trên (hỗ trợ click trái/phải/đúp không làm mất focus ứng dụng đang gõ).
  - **Bộ chuyển IME Nhật / Việt / Anh**: Hỗ trợ đầy đủ 5 chế độ IME tiếng Nhật (Hiragana, Full/Half Katakana, Alphanumeric).
  - **Lịch Dương + Âm Lịch Việt Nam (UTC+7)**: Can-Chi, đếm ngược Tết Nguyên Đán.
  - **Hỗ trợ đa màn hình & tự phục hồi**: Watchdog tự bảo vệ AppBar/Taskbar khi Explorer khởi động lại (`TaskbarCreated`), sau sleep/wake, đổi độ phân giải hoặc cắm/rút màn hình.
  - **Quick Settings & Audio Switcher**: Wi-Fi, Bluetooth, Airplane, Battery Saver, Night Light (gamma phần cứng), Hotspot, độ sáng màn hình (LCD IOCTL + DDC/CI), âm lượng (cuộn chuột trực tiếp trên biểu tượng loa) và chuyển thiết bị phát âm thanh 1-click.
  - **Thời tiết trực tiếp**: Tự động định vị qua Open-Meteo hiển thị ngay trên thanh Dock kèm dự báo 6 giờ.

---

## Keyboard Shortcuts & Controls / Phím tắt & Thao tác

| Thao tác / Phím tắt | Chức năng |
|---|---|
| `Alt + Space` | Mở / đóng **Launchpad** toàn màn hình (tùy chỉnh được trong Configs) |
| `Alt + D` | Hiện / ẩn **Dynamic Island** (tùy chỉnh được trong Configs) |
| Click trái biểu tượng Dock | Mở ứng dụng / chuyển tới cửa sổ / thu nhỏ nếu đang focus |
| Rê chuột biểu tượng đang chạy | Xem trước trực tiếp tất cả cửa sổ đang mở của ứng dụng (Live DWM Preview) |
| Chuột phải biểu tượng Dock | Menu ngữ cảnh (Mở, Chạy quyền Admin, Ghim/Bỏ ghim, Đóng, Force Kill, Mở thư mục cài) |
| Cuộn chuột trên icon Loa (Top Bar) | Tăng / giảm âm lượng nhanh |
| Chuột phải badge Ngôn ngữ / IME | Đổi nhanh bố cục bàn phím / mở bảng chọn chế độ IME Nhật |
| Chuột phải thanh Dock trống / Tray | Mở Configs, Dynamic Island Studio, Trim RAM, Hiện/Ẩn Taskbar Windows, hoặc Thoát |

---

## Build From Source / Tự biên dịch từ mã nguồn

Yêu cầu: [Rust toolchain](https://rustup.rs/) (MSVC x86_64 trên Windows).

```powershell
# Biên dịch bản Release vào .\dist\
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Mode release

# Biên dịch + đóng gói bản chia sẻ .\release\GlassDock-v1.0.1-win64.zip + SHA256SUMS.txt
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Mode package

# Chạy toàn bộ unit test
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Mode test
```

---

## License & Attribution

GlassDock is distributed under the **GNU General Public License v3.0 (`GPL-3.0-only`)**. See [LICENSE](LICENSE) for full details.

The embedded Dynamic Island module (`crates/dynamic-island`) is derived from **[Rustamic (Dynamic Rust)](https://github.com/AndrewQng/DynamicRust)** by **AndrewNg (AndrewQng)**, licensed under GPL-3.0-only. See [NOTICE](NOTICE) for full copyright notices and the complete list of modifications.
