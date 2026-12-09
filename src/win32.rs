use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

#[cfg(target_os = "windows")]
pub struct SingleInstanceGuard {
    mutex: windows_sys::Win32::Foundation::HANDLE,
    show_event: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(target_os = "windows")]
impl SingleInstanceGuard {
    pub fn acquire_or_exit() -> Self {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::{
            CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, SetEvent,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, BringWindowToTop, FindWindowW, SW_SHOW,
            SetForegroundWindow, ShowWindow,
        };

        let mutex_name: Vec<u16> = "Local\\LamTools_Unique_Instance_Lock_v1\0"
            .encode_utf16()
            .collect();
        let event_name: Vec<u16> = "Local\\LamTools_ShowEvent_JoseIce\0"
            .encode_utf16()
            .collect();
        let msg_name: Vec<u16> = "WM_LAMTOOLS_SHOW\0".encode_utf16().collect();
        let title_w: Vec<u16> = "LamTools\0".encode_utf16().collect();

        unsafe {
            let mutex = CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr());
            let err = GetLastError();

            if err == ERROR_ALREADY_EXISTS {
                let wm_show = windows_sys::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(
                    msg_name.as_ptr(),
                );
                if wm_show != 0 {
                    let _ = windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                        windows_sys::Win32::UI::WindowsAndMessaging::HWND_BROADCAST,
                        wm_show,
                        0,
                        0,
                    );
                }

                let ev = OpenEventW(EVENT_MODIFY_STATE, 0, event_name.as_ptr());
                if !ev.is_null() {
                    let _ = SetEvent(ev);
                    let _ = CloseHandle(ev);
                }

                let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
                if !hwnd.is_null() {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    ShowWindow(hwnd, SW_SHOW);
                    BringWindowToTop(hwnd);
                    SetForegroundWindow(hwnd);
                }

                if !mutex.is_null() {
                    let _ = CloseHandle(mutex);
                }
                std::process::exit(0);
            }

            let show_event = CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr());
            Self { mutex, show_event }
        }
    }

    pub fn poll_show_requested(&self) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;

        if self.show_event.is_null() {
            return false;
        }
        unsafe { WaitForSingleObject(self.show_event, 0) == WAIT_OBJECT_0 }
    }
}

#[cfg(target_os = "windows")]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        unsafe {
            if !self.show_event.is_null() {
                let _ = CloseHandle(self.show_event);
            }
            if !self.mutex.is_null() {
                let _ = CloseHandle(self.mutex);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub struct SingleInstanceGuard;

#[cfg(not(target_os = "windows"))]
impl SingleInstanceGuard {
    pub fn acquire_or_exit() -> Self {
        Self
    }
    pub fn poll_show_requested(&self) -> bool {
        false
    }
}

pub struct CapturedMonitor {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub pixels: slint::SharedPixelBuffer<slint::Rgba8Pixel>,
}

#[derive(Clone, Copy, Debug)]
pub struct WindowBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

static SNAPSHOT_TX: OnceLock<std::sync::mpsc::SyncSender<()>> = OnceLock::new();
static IS_PRINTSCREEN_DOWN: AtomicBool = AtomicBool::new(false);

/// Desactiva el atajo nativo de Recortes de Windows 11 para Impr Pant
/// (HKCU\Control Panel\Keyboard\PrintScreenKeyForSnippingEnabled = 0) y notifica al sistema.
#[cfg(target_os = "windows")]
pub fn disable_windows_snipping_printscreen() {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
        RegCloseKey, RegCreateKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };

    let subkey: Vec<u16> = "Control Panel\\Keyboard\0".encode_utf16().collect();
    let value_name: Vec<u16> = "PrintScreenKeyForSnippingEnabled\0".encode_utf16().collect();
    let area: Vec<u16> = "Control Panel\\Keyboard\0".encode_utf16().collect();

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_QUERY_VALUE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        ) != 0
        {
            return;
        }

        // Evitar escrituras/broadcast innecesarios si ya está en 0
        let mut current: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = 0u32;
        let read_ok = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut kind,
            &mut current as *mut u32 as *mut u8,
            &mut size,
        ) == 0;

        let mut changed = false;
        if !(read_ok && kind == REG_DWORD && current == 0) {
            let zero: u32 = 0;
            changed = RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_DWORD,
                &zero as *const u32 as *const u8,
                std::mem::size_of::<u32>() as u32,
            ) == 0;
        }
        RegCloseKey(hkey);

        if changed {
            let mut result: usize = 0;
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                area.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                200,
                &mut result,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn disable_windows_snipping_printscreen() {}
static ESCAPE_CALLBACK: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();
static OVERLAY_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn set_overlay_active(active: bool) {
    OVERLAY_ACTIVE.store(active, Ordering::SeqCst);
}

#[cfg(target_os = "windows")]
pub fn is_windows_light_theme() -> bool {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let value_name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let mut data: u32 = 0;
        let mut data_size: u32 = std::mem::size_of::<u32>() as u32;
        let mut kind: u32 = 0;
        let status = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut kind,
            &mut data as *mut u32 as *mut u8,
            &mut data_size,
        );
        RegCloseKey(hkey);
        status == 0 && kind == REG_DWORD && data != 0
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_windows_light_theme() -> bool {
    false
}

#[cfg(target_os = "windows")]
pub fn capture_screen_rect(
    gx: i32,
    gy: i32,
    gw: u32,
    gh: u32,
) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
    };

    if gw < 2 || gh < 2 {
        return None;
    }

    unsafe {
        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }

        let mem_dc = CreateCompatibleDC(screen_dc);
        let bitmap = CreateCompatibleBitmap(screen_dc, gw as i32, gh as i32);
        let old_obj = SelectObject(mem_dc, bitmap);

        let blt_ok = BitBlt(
            mem_dc,
            0,
            0,
            gw as i32,
            gh as i32,
            screen_dc,
            gx,
            gy,
            SRCCOPY,
        );

        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(gw, gh);
        if blt_ok != 0 {
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: gw as i32,
                biHeight: -(gh as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };

            let dest = pixels.make_mut_slice();
            GetDIBits(
                mem_dc,
                bitmap,
                0,
                gh,
                dest.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );

            for px in dest.iter_mut() {
                let b = px.r;
                px.r = px.b;
                px.b = b;
                px.a = 255;
            }
        }

        SelectObject(mem_dc, old_obj);
        DeleteObject(bitmap);
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);

        Some(pixels)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn capture_screen_rect(
    _gx: i32,
    _gy: i32,
    _gw: u32,
    _gh: u32,
) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    None
}

#[cfg(target_os = "windows")]
pub fn send_mouse_wheel_down(cx: i32, cy: i32) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;

    unsafe {
        SetCursorPos(cx, cy);
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: (-120i32 * 3) as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn send_mouse_wheel_down(_cx: i32, _cy: i32) {}

#[cfg(target_os = "windows")]
pub fn get_cursor_pos() -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) != 0 {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn get_cursor_pos() -> Option<(i32, i32)> {
    None
}

#[cfg(target_os = "windows")]
pub fn center_window_on_cursor_monitor(window: &slint::Window) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    unsafe {
        let mut cursor = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut cursor) == 0 {
            return;
        }

        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null() {
            return;
        }

        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }

        let work = info.rcWork;
        let work_width = work.right - work.left;
        let work_height = work.bottom - work.top;

        let win_size = window.size();
        let win_width = win_size.width as i32;
        let win_height = win_size.height as i32;

        let x = work.left + (work_width - win_width) / 2;
        let y = work.top + (work_height - win_height) / 2;

        window.set_position(slint::PhysicalPosition::new(x, y));
    }
}

#[cfg(not(target_os = "windows"))]
pub fn center_window_on_cursor_monitor(_window: &slint::Window) {}

#[cfg(target_os = "windows")]
pub fn capture_monitor_at_cursor() -> Option<CapturedMonitor> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
        MONITOR_DEFAULTTOPRIMARY, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

    unsafe {
        let mut cursor = POINT { x: 0, y: 0 };
        let mon_flag = if GetCursorPos(&mut cursor) != 0 {
            MONITOR_DEFAULTTONEAREST
        } else {
            MONITOR_DEFAULTTOPRIMARY
        };

        let monitor = MonitorFromPoint(cursor, mon_flag);
        if monitor.is_null() {
            return None;
        }

        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }

        let rect = info.rcMonitor;
        let width = (rect.right - rect.left).max(1) as u32;
        let height = (rect.bottom - rect.top).max(1) as u32;

        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return None;
        }

        let mem_dc = CreateCompatibleDC(screen_dc);
        let bitmap = CreateCompatibleBitmap(screen_dc, width as i32, height as i32);
        if mem_dc.is_null() || bitmap.is_null() {
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            if !mem_dc.is_null() {
                DeleteDC(mem_dc);
            }
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return None;
        }
        let old_obj = SelectObject(mem_dc, bitmap);

        let blt_ok = BitBlt(
            mem_dc,
            0,
            0,
            width as i32,
            height as i32,
            screen_dc,
            rect.left,
            rect.top,
            SRCCOPY,
        );

        let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(width, height);
        if blt_ok != 0 {
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };

            let dest = pixels.make_mut_slice();
            GetDIBits(
                mem_dc,
                bitmap,
                0,
                height,
                dest.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );

            for px in dest.iter_mut() {
                let b = px.r;
                px.r = px.b;
                px.b = b;
                px.a = 255;
            }
        }

        SelectObject(mem_dc, old_obj);
        DeleteObject(bitmap);
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);

        Some(CapturedMonitor {
            left: rect.left,
            top: rect.top,
            width,
            height,
            cursor_x: cursor.x,
            cursor_y: cursor.y,
            pixels,
        })
    }
}

#[cfg(not(target_os = "windows"))]
pub fn capture_monitor_at_cursor() -> Option<CapturedMonitor> {
    None
}

#[cfg(target_os = "windows")]
pub fn enumerate_visible_windows(
    mon_left: i32,
    mon_top: i32,
    mon_w: u32,
    mon_h: u32,
) -> Vec<WindowBounds> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GA_ROOT, GetAncestor, GetWindowLongW, GetWindowRect, GWL_EXSTYLE, IsIconic,
        IsWindowVisible, WS_EX_TOOLWINDOW,
    };

    struct EnumCtx {
        mon_left: i32,
        mon_top: i32,
        mon_right: i32,
        mon_bottom: i32,
        results: Vec<WindowBounds>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam as *mut EnumCtx) };

        if unsafe { IsWindowVisible(hwnd) } == 0 || unsafe { IsIconic(hwnd) } != 0 {
            return 1;
        }

        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        if !root.is_null() && root != hwnd {
            return 1;
        }

        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if (ex_style & WS_EX_TOOLWINDOW) != 0 {
            return 1;
        }

        let mut cloaked: u32 = 0;
        let _ = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                &mut cloaked as *mut u32 as *mut _,
                std::mem::size_of::<u32>() as u32,
            )
        };
        if cloaked != 0 {
            return 1;
        }

        let mut rect: RECT = unsafe { std::mem::zeroed() };
        let hr = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                &mut rect as *mut RECT as *mut _,
                std::mem::size_of::<RECT>() as u32,
            )
        };
        if hr != 0 && unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            return 1;
        }

        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w < 16 || h < 16 {
            return 1;
        }

        // Recortar al monitor activo
        let left = rect.left.max(ctx.mon_left);
        let top = rect.top.max(ctx.mon_top);
        let right = rect.right.min(ctx.mon_right);
        let bottom = rect.bottom.min(ctx.mon_bottom);

        if right - left >= 16 && bottom - top >= 16 {
            ctx.results.push(WindowBounds {
                left,
                top,
                right,
                bottom,
            });
        }

        1
    }

    let mut ctx = EnumCtx {
        mon_left,
        mon_top,
        mon_right: mon_left + mon_w as i32,
        mon_bottom: mon_top + mon_h as i32,
        results: Vec::new(),
    };

    unsafe {
        EnumWindows(Some(enum_proc), &mut ctx as *mut EnumCtx as LPARAM);
    }

    ctx.results
}

#[cfg(not(target_os = "windows"))]
pub fn enumerate_visible_windows(
    _mon_left: i32,
    _mon_top: i32,
    _mon_w: u32,
    _mon_h: u32,
) -> Vec<WindowBounds> {
    Vec::new()
}

#[cfg(target_os = "windows")]
pub fn copy_text_to_clipboard(text: &str) {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    const CF_UNICODETEXT: u32 = 13;
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = utf16.len() * 2;

    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return;
        }
        EmptyClipboard();

        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if !hmem.is_null() {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
                GlobalUnlock(hmem);
                SetClipboardData(CF_UNICODETEXT, hmem);
            }
        }

        CloseClipboard();
    }
}

#[cfg(not(target_os = "windows"))]
pub fn copy_text_to_clipboard(_text: &str) {}

#[cfg(target_os = "windows")]
pub fn copy_rgba_to_clipboard(pixels: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) {
    use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    const CF_DIB: u32 = 8;

    let width = pixels.width();
    let height = pixels.height();
    if width == 0 || height == 0 {
        return;
    }

    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let pixel_bytes = (width * height * 4) as usize;

    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return;
        }
        EmptyClipboard();

        let hmem = GlobalAlloc(GMEM_MOVEABLE, header_size + pixel_bytes);
        if !hmem.is_null() {
            let base = GlobalLock(hmem) as *mut u8;
            if !base.is_null() {
                let header = BITMAPINFOHEADER {
                    biSize: header_size as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: pixel_bytes as u32,
                    ..std::mem::zeroed()
                };
                std::ptr::write(base as *mut BITMAPINFOHEADER, header);

                let src = pixels.as_slice();
                let mut dst = base.add(header_size);
                for p in src {
                    *dst = p.b;
                    *dst.add(1) = p.g;
                    *dst.add(2) = p.r;
                    *dst.add(3) = p.a;
                    dst = dst.add(4);
                }

                GlobalUnlock(hmem);
                SetClipboardData(CF_DIB, hmem);
            }
        }

        CloseClipboard();
    }
}

#[cfg(not(target_os = "windows"))]
pub fn copy_rgba_to_clipboard(_pixels: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) {}

#[cfg(target_os = "windows")]
pub fn pick_save_image_path(mon_left: i32, mon_top: i32, mon_w: u32, mon_h: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW,
        WS_EX_TOOLWINDOW, WS_POPUP,
    };

    let default_name = unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        format!(
            "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}.png",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        )
    };

    let filter: Vec<u16> = "PNG (*.png)\0*.png\0JPEG (*.jpg;*.jpeg)\0*.jpg;*.jpeg\0\0"
        .encode_utf16()
        .collect();
    let def_ext: Vec<u16> = "png\0".encode_utf16().collect();
    let mut file_buf = vec![0u16; 512];
    for (i, ch) in default_name.encode_utf16().enumerate() {
        if i < file_buf.len() - 1 {
            file_buf[i] = ch;
        }
    }

    let class_name: Vec<u16> = "LamToolsSaveAnchor\0".encode_utf16().collect();
    let anchor_x = mon_left + (mon_w as i32) / 2;
    let anchor_y = mon_top + (mon_h as i32) / 2;

    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            lpszClassName: class_name.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let owner = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            anchor_x,
            anchor_y,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );

        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = file_buf.as_mut_ptr();
        ofn.nMaxFile = file_buf.len() as u32;
        ofn.lpstrDefExt = def_ext.as_ptr();
        ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;

        let ok = GetSaveFileNameW(&mut ofn);
        if !owner.is_null() {
            DestroyWindow(owner);
        }

        if ok != 0 {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            Some(String::from_utf16_lossy(&file_buf[..end]))
        } else {
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn pick_save_image_path(
    _mon_left: i32,
    _mon_top: i32,
    _mon_w: u32,
    _mon_h: u32,
) -> Option<String> {
    None
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn low_level_keyboard_proc(
    n_code: i32,
    w_param: windows_sys::Win32::Foundation::WPARAM,
    l_param: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_SNAPSHOT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, KBDLLHOOKSTRUCT, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    if n_code >= 0 {
        let msg = w_param as u32;
        let kb = unsafe { &*(l_param as *const KBDLLHOOKSTRUCT) };

        // VK_SNAPSHOT (44): absorción total, nunca se llama a CallNextHookEx
        if kb.vkCode == VK_SNAPSHOT as u32 {
            if msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN {
                if !IS_PRINTSCREEN_DOWN.swap(true, Ordering::SeqCst) {
                    if let Some(tx) = SNAPSHOT_TX.get() {
                        let _ = tx.try_send(());
                    }
                }
                return 1;
            }
            if msg == WM_KEYUP || msg == WM_SYSKEYUP {
                IS_PRINTSCREEN_DOWN.store(false, Ordering::SeqCst);
                return 1;
            }
            return 1;
        }

        if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN)
            && kb.vkCode == VK_ESCAPE as u32
            && OVERLAY_ACTIVE.load(Ordering::SeqCst)
        {
            if let Some(cb) = ESCAPE_CALLBACK.get() {
                cb();
            }
            return 1;
        }
    }

    unsafe { CallNextHookEx(std::ptr::null_mut(), n_code, w_param, l_param) }
}

#[cfg(target_os = "windows")]
pub fn start_print_screen_listener<F, E>(on_trigger: F, on_escape: E)
where
    F: Fn() + Send + Sync + 'static,
    E: Fn() + Send + Sync + 'static,
{
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, SetWindowsHookExW, TranslateMessage,
        UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_HOTKEY,
    };

    // Atajo secundario Ctrl+Shift+L (VK_SNAPSHOT ya NO usa RegisterHotKey)
    const HOTKEY_FALLBACK: i32 = 2;

    let (tx, rx) = std::sync::mpsc::sync_channel::<()>(16);
    let _ = SNAPSHOT_TX.set(tx.clone());
    let _ = ESCAPE_CALLBACK.set(Arc::new(on_escape));

    // Hilo receptor ligero con debounce de 150ms
    let cb: Arc<dyn Fn() + Send + Sync> = Arc::new(on_trigger);
    let _ = std::thread::Builder::new()
        .name("lamtools-kb-debounce".to_string())
        .spawn(move || {
            let mut last_fire = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_millis(500))
                .unwrap_or_else(std::time::Instant::now);
            while rx.recv().is_ok() {
                while rx.try_recv().is_ok() {}
                if last_fire.elapsed() >= std::time::Duration::from_millis(150) {
                    last_fire = std::time::Instant::now();
                    cb();
                }
            }
        });

    // Hilo nativo permanente: únicamente WH_KEYBOARD_LL + bucle Win32 puro (nunca se reinicia)
    let _ = std::thread::Builder::new()
        .name("lamtools-kb-hook".to_string())
        .spawn(move || unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let _ = RegisterHotKey(
                std::ptr::null_mut(),
                HOTKEY_FALLBACK,
                MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                b'L' as u32,
            );

            let hook = SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(low_level_keyboard_proc),
                GetModuleHandleW(std::ptr::null()),
                0,
            );

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_HOTKEY {
                    let _ = tx.try_send(());
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if !hook.is_null() {
                UnhookWindowsHookEx(hook);
            }
        });
}

#[cfg(not(target_os = "windows"))]
pub fn start_print_screen_listener<F, E>(_on_trigger: F, _on_escape: E)
where
    F: Fn() + Send + Sync + 'static,
    E: Fn() + Send + Sync + 'static,
{
}

#[cfg(target_os = "windows")]
pub fn run_windows_ocr(pixels: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> Result<String, String> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|e| format!("No se pudo iniciar Windows.Media.Ocr: {e}"))?;

    let w = pixels.width() as i32;
    let h = pixels.height() as i32;
    if w < 1 || h < 1 {
        return Ok(String::new());
    }

    let raw: Vec<u8> = pixels
        .as_slice()
        .iter()
        .flat_map(|p| [p.r, p.g, p.b, p.a])
        .collect();

    let writer = DataWriter::new().map_err(|e| e.to_string())?;
    writer.WriteBytes(&raw).map_err(|e| e.to_string())?;
    let buffer = writer.DetachBuffer().map_err(|e| e.to_string())?;

    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Rgba8, w, h)
        .map_err(|e| e.to_string())?;

    let op = engine.RecognizeAsync(&bitmap).map_err(|e| e.to_string())?;
    let result = op.join().map_err(|e| e.to_string())?;

    let lines = result.Lines().map_err(|e| e.to_string())?;
    let mut out = String::new();
    let count = lines.Size().map_err(|e| e.to_string())?;
    for i in 0..count {
        if let Ok(line) = lines.GetAt(i) {
            if let Ok(txt) = line.Text() {
                if !out.is_empty() {
                    out.push_str("\r\n");
                }
                out.push_str(&txt.to_string_lossy());
            }
        }
    }

    if out.is_empty() {
        out = result
            .Text()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
    }

    Ok(out)
}

#[cfg(not(target_os = "windows"))]
pub fn run_windows_ocr(_pixels: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> Result<String, String> {
    Ok(String::new())
}

#[cfg(target_os = "windows")]
pub fn open_windows_emoji_panel() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_LWIN,
        VK_OEM_PERIOD,
    };

    unsafe {
        let inputs = [
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        wScan: 0,
                        dwFlags: 0,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_OEM_PERIOD,
                        wScan: 0,
                        dwFlags: 0,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_OEM_PERIOD,
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_LWIN,
                        wScan: 0,
                        dwFlags: KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        ];
        SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn open_windows_emoji_panel() {}

#[cfg(target_os = "windows")]
pub fn send_scroll_step(cx: i32, cy: i32, vertical_delta: i32, horizontal_delta: i32) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos;

    unsafe {
        SetCursorPos(cx, cy);
        if vertical_delta != 0 {
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: vertical_delta as u32,
                        dwFlags: MOUSEEVENTF_WHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        }
        if horizontal_delta != 0 {
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: horizontal_delta as u32,
                        dwFlags: MOUSEEVENTF_HWHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn send_scroll_step(_cx: i32, _cy: i32, _vertical_delta: i32, _horizontal_delta: i32) {}

#[cfg(target_os = "windows")]
pub fn draw_win32_text(
    buf: &mut [slint::Rgba8Pixel],
    buf_w: i32,
    buf_h: i32,
    x: i32,
    y: i32,
    text: &str,
    color: [u8; 4],
    bg_color: Option<[u8; 4]>,
    drop_shadow: bool,
    font_px: i32,
    font_family: &str,
) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, CreateFontW,
        DIB_RGB_COLORS, DT_CALCRECT, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_TOP, DeleteDC,
        DeleteObject, DrawTextW, FW_SEMIBOLD, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };

    if text.is_empty() || buf_w <= 0 || buf_h <= 0 {
        return;
    }

    let fh = font_px.clamp(12, 96);
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let has_emoji = text.chars().any(|c| (c as u32) > 0x2000);
    let family = if has_emoji {
        "Segoe UI Emoji"
    } else if font_family.is_empty() {
        "Segoe UI"
    } else {
        font_family
    };
    let font_name: Vec<u16> = family.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        let hdc = CreateCompatibleDC(std::ptr::null_mut());
        if hdc.is_null() {
            return;
        }

        let font = CreateFontW(
            -fh,
            0, // 0 garantiza proporción 1:1 para texto y emojis
            0,
            0,
            FW_SEMIBOLD as i32,
            0,
            0,
            0,
            1,
            0,
            0,
            4, // ANTIALIASED_QUALITY
            0,
            font_name.as_ptr(),
        );
        let old_font = SelectObject(hdc, font);

        // Medir el tamaño exacto requerido con DT_CALCRECT
        let mut calc_rc = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        DrawTextW(
            hdc,
            utf16.as_ptr(),
            utf16.len() as i32,
            &mut calc_rc,
            DT_CALCRECT | DT_LEFT | DT_TOP | DT_NOPREFIX | DT_SINGLELINE,
        );

        let pad_x = 8;
        let pad_y = 6;
        let tmp_w = (calc_rc.right - calc_rc.left + pad_x * 2).clamp(24, buf_w);
        let tmp_h = (calc_rc.bottom - calc_rc.top + pad_y * 2).clamp(24, buf_h);

        // Dibujar caja de fondo sólido si está activada
        if let Some(bg) = bg_color {
            let bx0 = x.max(0);
            let by0 = y.max(0);
            let bx1 = (x + tmp_w).min(buf_w);
            let by1 = (y + tmp_h).min(buf_h);
            for py in by0..by1 {
                for px in bx0..bx1 {
                    let dst = &mut buf[(py * buf_w + px) as usize];
                    dst.r = bg[0];
                    dst.g = bg[1];
                    dst.b = bg[2];
                    dst.a = 255;
                }
            }
        }

        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: tmp_w,
            biHeight: -tmp_h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };

        let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, std::ptr::null_mut(), 0);
        if dib.is_null() || bits_ptr.is_null() {
            SelectObject(hdc, old_font);
            DeleteObject(font);
            DeleteDC(hdc);
            return;
        }

        let old_bmp = SelectObject(hdc, dib);
        std::ptr::write_bytes(bits_ptr as *mut u8, 0, (tmp_w * tmp_h * 4) as usize);
        SetBkMode(hdc, TRANSPARENT as i32);
        let win_color = ((color[2] as u32) << 16) | ((color[1] as u32) << 8) | (color[0] as u32);
        let draw_color = if win_color == 0 { 0x010101 } else { win_color };
        SetTextColor(hdc, draw_color);

        let mut rc = RECT {
            left: pad_x,
            top: pad_y,
            right: tmp_w,
            bottom: tmp_h,
        };
        DrawTextW(
            hdc,
            utf16.as_ptr(),
            utf16.len() as i32,
            &mut rc,
            DT_LEFT | DT_TOP | DT_NOPREFIX | DT_SINGLELINE,
        );

        let src = std::slice::from_raw_parts(bits_ptr as *const u8, (tmp_w * tmp_h * 4) as usize);

        // Sombra paralela (Drop Shadow) si está activada
        if drop_shadow {
            for py in 0..tmp_h {
                let dy = y + py + 2;
                if dy < 0 || dy >= buf_h {
                    continue;
                }
                for px in 0..tmp_w {
                    let dx = x + px + 2;
                    if dx < 0 || dx >= buf_w {
                        continue;
                    }
                    let s_idx = ((py * tmp_w + px) * 4) as usize;
                    if src[s_idx] > 10 || src[s_idx + 1] > 10 || src[s_idx + 2] > 10 {
                        let dst = &mut buf[(dy * buf_w + dx) as usize];
                        dst.r = (dst.r as f32 * 0.25) as u8;
                        dst.g = (dst.g as f32 * 0.25) as u8;
                        dst.b = (dst.b as f32 * 0.25) as u8;
                        dst.a = 255;
                    }
                }
            }
        }

        // Texto / Emojis principales
        for py in 0..tmp_h {
            let dy = y + py;
            if dy < 0 || dy >= buf_h {
                continue;
            }
            for px in 0..tmp_w {
                let dx = x + px;
                if dx < 0 || dx >= buf_w {
                    continue;
                }
                let s_idx = ((py * tmp_w + px) * 4) as usize;
                let b = src[s_idx];
                let g = src[s_idx + 1];
                let r = src[s_idx + 2];
                if r > 0 || g > 0 || b > 0 {
                    let dst = &mut buf[(dy * buf_w + dx) as usize];
                    dst.r = if win_color == 0 && r < 8 && g < 8 && b < 8 { 0 } else { r };
                    dst.g = if win_color == 0 && r < 8 && g < 8 && b < 8 { 0 } else { g };
                    dst.b = if win_color == 0 && r < 8 && g < 8 && b < 8 { 0 } else { b };
                    dst.a = 255;
                }
            }
        }

        SelectObject(hdc, old_font);
        DeleteObject(font);
        SelectObject(hdc, old_bmp);
        DeleteObject(dib);
        DeleteDC(hdc);
    }
}

#[cfg(target_os = "windows")]
pub fn force_window_foreground(window_title: &str) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetActiveWindow, SetFocus};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, BringWindowToTop, FindWindowW, SW_SHOW,
        SetForegroundWindow, ShowWindow,
    };

    let title_w: Vec<u16> = window_title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if !hwnd.is_null() {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            ShowWindow(hwnd, SW_SHOW);
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
            SetActiveWindow(hwnd);
            SetFocus(hwnd);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn force_window_foreground(_window_title: &str) {}

#[cfg(target_os = "windows")]
pub fn apply_window_icon_wm_seticon(window_title: &str, rgba: &[u8], w: u32, h: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIcon, FindWindowW, ICON_BIG, ICON_SMALL, SendMessageW, WM_SETICON,
    };

    let title_w: Vec<u16> = window_title.encode_utf16().chain(std::iter::once(0)).collect();
    let mut bgra = vec![0u8; rgba.len()];
    for i in 0..(rgba.len() / 4) {
        bgra[i * 4] = rgba[i * 4 + 2];
        bgra[i * 4 + 1] = rgba[i * 4 + 1];
        bgra[i * 4 + 2] = rgba[i * 4];
        bgra[i * 4 + 3] = rgba[i * 4 + 3];
    }
    let mask = vec![0u8; ((w * h) as usize / 8).max(1)];

    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let hicon = CreateIcon(
            std::ptr::null_mut(),
            w as i32,
            h as i32,
            1,
            32,
            mask.as_ptr(),
            bgra.as_ptr(),
        );
        if !hicon.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, hicon as isize);
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, hicon as isize);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn draw_win32_text(
    _buf: &mut [slint::Rgba8Pixel],
    _buf_w: i32,
    _buf_h: i32,
    _x: i32,
    _y: i32,
    _text: &str,
    _color: [u8; 4],
    _bg_color: Option<[u8; 4]>,
    _drop_shadow: bool,
    _font_px: i32,
    _font_family: &str,
) {
}

#[cfg(not(target_os = "windows"))]
pub fn apply_window_icon_wm_seticon(_window_title: &str, _rgba: &[u8], _w: u32, _h: u32) {}

#[cfg(target_os = "windows")]
pub struct ScrollBorderOverlay {
    hwnds: Vec<isize>,
}

#[cfg(target_os = "windows")]
impl ScrollBorderOverlay {
    pub fn show(gx: i32, gy: i32, gw: i32, gh: i32) -> Self {
        use windows_sys::Win32::Graphics::Gdi::CreateSolidBrush;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow,
            WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
            WS_POPUP,
        };

        let class_name: Vec<u16> = "LamToolsScrollBorder\0".encode_utf16().collect();
        let t = 3;
        let rects = [
            (gx - t, gy - t, gw + t * 2, t),       // Top
            (gx - t, gy + gh, gw + t * 2, t),      // Bottom
            (gx - t, gy, t, gh),                   // Left
            (gx + gw, gy, t, gh),                  // Right
        ];

        let mut hwnds = Vec::with_capacity(4);
        unsafe {
            let brush = CreateSolidBrush(0x00B6599B); // BGR para #9B59B6 Lila
            let wc = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                lpszClassName: class_name.as_ptr(),
                hbrBackground: brush,
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);

            for (rx, ry, rw, rh) in rects {
                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
                    class_name.as_ptr(),
                    std::ptr::null(),
                    WS_POPUP,
                    rx,
                    ry,
                    rw.max(1),
                    rh.max(1),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                );
                if !hwnd.is_null() {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    hwnds.push(hwnd as isize);
                }
            }
        }
        Self { hwnds }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ScrollBorderOverlay {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;

        unsafe {
            for h in self.hwnds.drain(..) {
                DestroyWindow(h as HWND);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub struct ScrollBorderOverlay;

#[cfg(not(target_os = "windows"))]
impl ScrollBorderOverlay {
    pub fn show(_gx: i32, _gy: i32, _gw: i32, _gh: i32) -> Self {
        Self
    }
}
