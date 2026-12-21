//! Windows notification icon attached to the eframe window on its UI thread.
//! The shell copies the icon. The callback owns no pointer to the Rust app.
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, ptr, sync::OnceLock};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU},
        HiDpi::*,
        Shell::*,
        WindowsAndMessaging::*,
    },
};

const ID: usize = 0x4742;
const CALLBACK: u32 = WM_APP + 0x474;
const SELECT_KEY: u32 = NIN_SELECT + 1;
const RETRY: usize = 0x47425254;
static RESTART: OnceLock<u32> = OnceLock::new();
thread_local! {
    static ABOUT:Cell<bool>=const{Cell::new(false)};
    static MENU_DPI:Cell<u32>=const{Cell::new(0)};
}

pub(crate) struct Icon(HWND);
impl Icon {
    pub fn attach(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        Self::install(handle.hwnd.get() as HWND)
    }
    fn install(hwnd: HWND) -> Option<Self> {
        // SAFETY: caller supplies its own live window on this thread.
        unsafe {
            RESTART.get_or_init(|| RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")));
            if SetWindowSubclass(hwnd, Some(callback), ID, 0) == 0 {
                return None;
            }
        }
        register(hwnd);
        Some(Self(hwnd))
    }
    pub fn take_about(&self) -> bool {
        ABOUT.replace(false)
    }
}
impl Drop for Icon {
    fn drop(&mut self) {
        // WM_NCDESTROY may have detached us already.
        unsafe {
            if RemoveWindowSubclass(self.0, Some(callback), ID) != 0 {
                remove(self.0);
            }
        }
    }
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ID as u32,
        ..Default::default()
    }
}
fn remove(hwnd: HWND) {
    unsafe {
        KillTimer(hwnd, RETRY);
        Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
    }
}

fn register(hwnd: HWND) {
    let mut d = data(hwnd);
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    d.uCallbackMessage = CALLBACK;
    for (target, ch) in d
        .szTip
        .iter_mut()
        .zip(concat!("GenBrot ", env!("CARGO_PKG_VERSION")).encode_utf16())
    {
        *target = ch;
    }
    // SAFETY: winresource installs the multi-resolution Silk icon as group 1.
    // LoadImage returns a private copy. Release it after the shell call.
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        let side = GetSystemMetricsForDpi(SM_CXSMICON, dpi);
        d.hIcon = LoadImageW(
            GetModuleHandleW(ptr::null()),
            ptr::without_provenance(1),
            IMAGE_ICON,
            side,
            side,
            LR_DEFAULTCOLOR,
        );
        let ok = !d.hIcon.is_null()
            && (Shell_NotifyIconW(NIM_ADD, &d) != 0 || Shell_NotifyIconW(NIM_MODIFY, &d) != 0);
        if !d.hIcon.is_null() {
            DestroyIcon(d.hIcon);
        }
        if ok {
            KillTimer(hwnd, RETRY);
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &d);
        } else {
            // Explorer can still be starting after sign-in or a restart.
            SetTimer(hwnd, RETRY, 4000, None);
        }
    }
}

unsafe extern "system" fn callback(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    // SAFETY: Windows invokes this subclass on the owning thread and supplies
    // the message-specific parameters. Forward all unrelated messages.
    unsafe {
        match msg {
            WM_NCDESTROY => {
                remove(hwnd);
                RemoveWindowSubclass(hwnd, Some(callback), ID);
            }
            WM_TIMER if w == RETRY => {
                register(hwnd);
                return 0;
            }
            m if m != 0 && RESTART.get() == Some(&m) => {
                register(hwnd);
                return 0;
            }
            CALLBACK => {
                let event = (l as u32) & 0xffff;
                let modern = (l as u32) >> 16 == ID as u32;
                if modern || w == ID {
                    match event {
                        NIN_SELECT | SELECT_KEY => command(hwnd, SHOW),
                        WM_LBUTTONUP if !modern => command(hwnd, SHOW),
                        WM_CONTEXTMENU | WM_RBUTTONUP
                            if (event == WM_CONTEXTMENU || !modern) && MENU_DPI.get() == 0 =>
                        {
                            popup(hwnd)
                        }
                        _ => {}
                    }
                    return 0;
                }
            }
            WM_MEASUREITEM | WM_DRAWITEM
                if w == 0 && l != 0 && MENU_DPI.get() != 0 && menu_item(msg, l) =>
            {
                return 1;
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

const SHOW: u32 = 101;
const MINIMISE: u32 = 102;
const ABOUT_APP: u32 = 103;
const EXIT: u32 = 104;
const ITEMS: [(u32, &str, u16); 4] = [
    (SHOW, "Show GenBrot", 0xE8A7),
    (MINIMISE, "Minimise", 0xE921),
    (ABOUT_APP, "About GenBrot", 0xE946),
    (EXIT, "Exit", 0xE711),
];

fn command(hwnd: HWND, id: u32) {
    // Use the normal close request so unsaved edits and active exports
    // always go through Studio::handle_close.
    unsafe {
        if id == MINIMISE {
            ShowWindowAsync(hwnd, SW_MINIMIZE);
            return;
        }
        if !matches!(id, SHOW | ABOUT_APP | EXIT) {
            return;
        }
        if id == ABOUT_APP {
            ABOUT.set(true);
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
        InvalidateRect(hwnd, ptr::null(), 0);
        if id == EXIT {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
}

fn popup(hwnd: HWND) {
    // SAFETY: TrackPopupMenuEx is synchronous. The brushes and menu stay
    // alive until it returns, including nested measure/draw messages.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        let mut icon = RECT::default();
        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: hwnd,
            uID: ID as u32,
            ..Default::default()
        };
        if Shell_NotifyIconGetRect(&identifier, &mut icon) >= 0
            && icon.right > icon.left
            && icon.bottom > icon.top
        {
            pt = POINT {
                x: (icon.left + icon.right) / 2,
                y: (icon.top + icon.bottom) / 2,
            };
        }
        let mut work = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut work);
        let dpi = GetDpiForWindow(WindowFromPoint(pt)).max(96);
        let taskbar = taskbar_rect(monitor);
        MENU_DPI.set(dpi);
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let custom = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&mut contrast as *mut HIGHCONTRASTW).cast(),
            0,
        ) != 0
            && contrast.dwFlags & HCF_HIGHCONTRASTON == 0;
        let brush = CreateSolidBrush(SURFACE);
        if custom {
            let info = MENUINFO {
                cbSize: size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND,
                hbrBack: brush,
                ..Default::default()
            };
            SetMenuInfo(menu, &info);
        }
        for (id, label, _) in ITEMS {
            if id == EXIT {
                AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
            }
            let mut wide: Vec<u16> = label.encode_utf16().chain([0]).collect();
            let item = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_ID | MIIM_STRING | MIIM_FTYPE,
                wID: id,
                fType: if custom { MFT_OWNERDRAW } else { MFT_STRING },
                dwTypeData: wide.as_mut_ptr(),
                ..Default::default()
            };
            InsertMenuItemW(menu, u32::MAX, 1, &item);
        }
        let (pt, flags) = tray_position(pt, &work, taskbar, icon, dpi);
        SetForegroundWindow(hwnd);
        let choice = TrackPopupMenuEx(
            menu,
            flags | TPM_WORKAREA | TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pt.x,
            pt.y,
            hwnd,
            ptr::null(),
        ) as u32;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        DeleteObject(brush);
        MENU_DPI.set(0);
        command(hwnd, choice);
    }
}
// The overflow flyout can put the icon several rows above the actual taskbar.
// Look up the shell bar on this monitor, including a revealed auto-hide bar.
fn taskbar_rect(monitor: HMONITOR) -> Option<RECT> {
    for class in [
        windows_sys::w!("Shell_TrayWnd"),
        windows_sys::w!("Shell_SecondaryTrayWnd"),
    ] {
        let mut hwnd = ptr::null_mut();
        // SAFETY: Windows supplies each HWND. The output rectangle lives through the call.
        unsafe {
            loop {
                hwnd = FindWindowExW(ptr::null_mut(), hwnd, class, ptr::null());
                if hwnd.is_null() {
                    break;
                }
                let mut rect = RECT::default();
                if IsWindowVisible(hwnd) != 0
                    && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) == monitor
                    && GetWindowRect(hwnd, &mut rect) != 0
                    && rect.right > rect.left
                    && rect.bottom > rect.top
                {
                    return Some(rect);
                }
            }
        }
    }
    None
}

fn tray_position(
    mut p: POINT,
    monitor: &MONITORINFO,
    bar: Option<RECT>,
    icon: RECT,
    dpi: u32,
) -> (POINT, u32) {
    // Keep this in physical pixels, independent of the scaled text and icons.
    const GAP: i32 = 8;
    let mut work = monitor.rcWork;
    let screen = monitor.rcMonitor;
    if let Some(bar) = bar {
        if bar.right - bar.left > bar.bottom - bar.top {
            if bar.top > (screen.top + screen.bottom) / 2 {
                work.bottom = work.bottom.min(bar.top);
                p.y = work.bottom;
            } else {
                work.top = work.top.max(bar.bottom);
                p.y = work.top;
            }
        } else if bar.left > (screen.left + screen.right) / 2 {
            work.right = work.right.min(bar.left);
            p.x = work.right;
        } else {
            work.left = work.left.max(bar.right);
            p.x = work.left;
        }
    } else if work.bottom < screen.bottom {
        p.y = work.bottom;
    } else if work.top > screen.top {
        p.y = work.top;
    } else if work.right < screen.right {
        p.x = work.right;
    } else if work.left > screen.left {
        p.x = work.left;
    } else if icon.right > icon.left && icon.bottom > icon.top {
        let near = 68 * dpi as i32 / 96;
        if icon.bottom >= screen.bottom - near {
            work.bottom = icon.top;
        } else if icon.top <= screen.top + near {
            work.top = icon.bottom;
        } else if icon.right >= screen.right - near {
            work.right = icon.left;
        } else if icon.left <= screen.left + near {
            work.left = icon.right;
        }
    }
    position(p, work, GAP)
}

fn position(mut p: POINT, work: RECT, gap: i32) -> (POINT, u32) {
    let mut flags = 0;
    if work.right > work.left && work.bottom > work.top {
        if p.x > (work.left + work.right) / 2 {
            flags |= TPM_RIGHTALIGN;
            p.x = p.x.min(work.right) - gap;
        } else {
            p.x = p.x.max(work.left) + gap;
        }
        if p.y > (work.top + work.bottom) / 2 {
            flags |= TPM_BOTTOMALIGN;
            p.y = p.y.min(work.bottom) - gap;
        } else {
            p.y = p.y.max(work.top) + gap;
        }
    }
    (p, flags)
}
fn px(n: i32) -> i32 {
    (n * MENU_DPI.get() as i32 + 48) / 96
}
const SURFACE: u32 = 0x29211c;
unsafe fn menu_item(msg: u32, l: LPARAM) -> bool {
    // SAFETY: only called for active native menu messages with non-null lParam.
    unsafe {
        if msg == WM_MEASUREITEM {
            let item = &mut *(l as *mut MEASUREITEMSTRUCT);
            if item.CtlType != ODT_MENU || !ITEMS.iter().any(|i| i.0 == item.itemID) {
                return false;
            }
            item.itemWidth = px(206) as u32;
            item.itemHeight = px(36) as u32;
            return true;
        }
        let item = &*(l as *const DRAWITEMSTRUCT);
        if item.CtlType != ODT_MENU {
            return false;
        }
        let Some(&(_, label, glyph)) = ITEMS.iter().find(|i| i.0 == item.itemID) else {
            return false;
        };
        let dc = item.hDC;
        let saved = SaveDC(dc);
        let brush = CreateSolidBrush(if item.itemState & ODS_SELECTED != 0 {
            0x473630
        } else {
            SURFACE
        });
        FillRect(dc, &item.rcItem, brush);
        DeleteObject(brush);
        SetBkMode(dc, TRANSPARENT as i32);
        let wide: Vec<u16> = label.encode_utf16().collect();
        for (face, size, x, colour, text) in [
            (
                windows_sys::w!("Segoe MDL2 Assets"),
                16,
                14,
                0xffaff0,
                &[glyph][..],
            ),
            (windows_sys::w!("Segoe UI"), 14, 44, 0xfbf8f6, &wide[..]),
        ] {
            let font = CreateFontW(
                -px(size),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                face,
            );
            let old = SelectObject(dc, font);
            let mut r = item.rcItem;
            r.left += px(x);
            SetTextColor(dc, colour);
            DrawTextW(
                dc,
                text.as_ptr(),
                text.len() as i32,
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            SelectObject(dc, old);
            DeleteObject(font);
        }
        RestoreDC(dc, saved);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn taskbar_gap_is_eight_physical_pixels_even_from_overflow() {
        let screen = RECT {
            left: -2560,
            top: -240,
            right: 0,
            bottom: 1200,
        };
        for dpi in [96, 120, 144, 192, 288] {
            let bar = RECT {
                top: screen.bottom - 48 * dpi / 96,
                ..screen
            };
            for bottom in [screen.bottom, bar.top] {
                let monitor = MONITORINFO {
                    rcMonitor: screen,
                    rcWork: RECT { bottom, ..screen },
                    ..Default::default()
                };
                for y in [bar.top + 10, bar.top - 340, bar.top - 750] {
                    let (p, flags) = tray_position(
                        POINT { x: -200, y },
                        &monitor,
                        Some(bar),
                        RECT::default(),
                        dpi as u32,
                    );
                    assert_eq!(bar.top - p.y, 8);
                    assert_ne!(flags & TPM_BOTTOMALIGN, 0);
                }
                if bottom == bar.top {
                    let (p, _) = tray_position(
                        POINT { x: -200, y: 500 },
                        &monitor,
                        None,
                        RECT::default(),
                        dpi as u32,
                    );
                    assert_eq!(bar.top - p.y, 8);
                }
            }
        }
    }

    #[test]
    fn monitor_edges_keep_menu_inside_work_area() {
        let work = RECT {
            left: -1920,
            top: -120,
            right: 0,
            bottom: 900,
        };
        for (x, y) in [(-1912, 950), (-2000, -100), (18, 600), (-100, -150)] {
            let (p, flags) = position(POINT { x, y }, work, 18);
            assert!((-1902..=-18).contains(&p.x));
            assert!((-102..=882).contains(&p.y));
            assert_eq!(flags & TPM_BOTTOMALIGN != 0, y > 390);
            assert_eq!(flags & TPM_RIGHTALIGN != 0, x > -960);
        }
    }

    #[test]
    #[ignore = "requires a Windows Explorer notification area"]
    fn explorer_registration_restart_and_removal() {
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                windows_sys::w!("GenBrot tray test"),
                0,
                0,
                0,
                1,
                1,
                ptr::null_mut(),
                ptr::null_mut(),
                GetModuleHandleW(ptr::null()),
                ptr::null(),
            );
            assert!(!hwnd.is_null());
            let tray = Icon::install(hwnd).unwrap();
            let identifier = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: hwnd,
                uID: ID as u32,
                ..Default::default()
            };
            let registered = || {
                let mut rect = RECT::default();
                let result = Shell_NotifyIconGetRect(&identifier, &mut rect);
                eprintln!(
                    "Tray query {result:x} ({} × {})",
                    rect.right - rect.left,
                    rect.bottom - rect.top
                );
                result >= 0
            };
            assert!(registered());
            remove(hwnd);
            assert!(!registered());
            SendMessageW(hwnd, *RESTART.get().unwrap(), 0, 0);
            assert!(registered());
            drop(tray);
            assert!(!registered());
            DestroyWindow(hwnd);
        }
    }
}
