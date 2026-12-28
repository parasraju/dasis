use std::{
    ffi::OsString,
    mem::{size_of, zeroed},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::null_mut,
};

use native_windows_gui as nwg;
use winapi::{
    shared::{
        minwindef::TRUE,
        windef::{HBRUSH, HDC, HWND, POINT, RECT},
    },
    um::{
        commdlg::{
            CommDlgExtendedError, GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER,
            OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
        wingdi::{
            CreatePatternBrush, CreateRoundRectRgn, DC_BRUSH, DC_PEN, DeleteObject, GetStockObject,
            HOLLOW_BRUSH, RestoreDC, RoundRect, SaveDC, SelectClipRgn, SelectObject, SetBkMode,
            SetBrushOrgEx, SetDCBrushColor, SetDCPenColor, SetTextColor, TRANSPARENT,
        },
        winuser::{
            BS_OWNERDRAW, ClientToScreen, DRAWITEMSTRUCT, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE,
            DT_VCENTER, DrawTextW, FillRect, GWL_STYLE, GetClientRect, GetWindowLongW,
            GetWindowTextW, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, SPI_GETCLIENTAREAANIMATION,
            ScreenToClient, SendMessageW, SetWindowLongW, SystemParametersInfoW, WM_CTLCOLORSTATIC,
            WM_DRAWITEM, WM_ERASEBKGND, WM_GETFONT,
        },
    },
};

const SURFACE: [u8; 3] = [243, 235, 252];
pub fn style_button(button: &nwg::Button) {
    if let Some(hwnd) = button.handle.hwnd() {
        unsafe {
            SetWindowLongW(
                hwnd,
                GWL_STYLE,
                GetWindowLongW(hwnd, GWL_STYLE) | BS_OWNERDRAW as i32,
            )
        };
    }
}

pub fn select_files(owner: &nwg::Window) -> Result<Vec<PathBuf>, u32> {
    let mut buffer = vec![0u16; 32_768];
    let title: Vec<u16> = "Choose files to share\0".encode_utf16().collect();
    let filter: Vec<u16> = "All files\0*.*\0\0".encode_utf16().collect();
    // The dialog only uses these pointers for the duration of the modal call.
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner.handle.hwnd().unwrap_or(null_mut()),
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: title.as_ptr(),
        Flags: OFN_EXPLORER
            | OFN_ALLOWMULTISELECT
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR,
        ..unsafe { zeroed() }
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        return if code == 0 { Ok(Vec::new()) } else { Err(code) };
    }

    let mut parts = buffer
        .split(|unit| *unit == 0)
        .take_while(|part| !part.is_empty());
    let Some(first) = parts.next() else {
        return Ok(Vec::new());
    };
    let directory_or_file = PathBuf::from(OsString::from_wide(first));
    let files: Vec<_> = parts
        .map(|part| directory_or_file.join(OsString::from_wide(part)))
        .collect();
    Ok(if files.is_empty() {
        vec![directory_or_file]
    } else {
        files
    })
}

pub fn motion_allowed() -> bool {
    let mut enabled = 0i32;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut enabled as *mut i32).cast(),
            0,
        ) != 0
            && enabled != 0
    }
}

pub fn client_size(window: &nwg::Window) -> (u32, u32) {
    let mut area = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if let Some(hwnd) = window.handle.hwnd() {
        unsafe { GetClientRect(hwnd, &mut area) };
    }
    (area.right as u32, area.bottom as u32)
}

struct Background(HBRUSH);

impl Drop for Background {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0.cast()) };
    }
}

impl Background {
    unsafe fn brush(&self, dc: HDC, parent: HWND, child: HWND) -> HBRUSH {
        unsafe {
            if self.0.is_null() {
                SetDCBrushColor(dc, color(SURFACE));
                return GetStockObject(DC_BRUSH as i32).cast();
            }
            let mut origin = POINT { x: 0, y: 0 };
            if child != parent {
                ClientToScreen(child, &mut origin);
                ScreenToClient(parent, &mut origin);
            }
            SetBrushOrgEx(dc, -origin.x, -origin.y, null_mut());
            self.0
        }
    }
}

pub fn paint_window(
    window: &nwg::Window,
    wallpaper: Option<&nwg::Bitmap>,
    drop_zone: &nwg::Button,
    primary: [HWND; 2],
) -> Result<nwg::RawEventHandler, nwg::NwgError> {
    let background = Background(wallpaper.map_or(null_mut(), |bitmap| unsafe {
        CreatePatternBrush(bitmap.handle.cast())
    }));
    let drop_zone = drop_zone.handle.hwnd().unwrap_or_default();
    nwg::bind_raw_event_handler(
        &window.handle,
        0x1_DA51,
        move |hwnd, message, wparam, lparam| {
            // Windows supplies valid device contexts and item data for these messages.
            unsafe {
                match message {
                    WM_ERASEBKGND => {
                        let mut area: RECT = zeroed();
                        GetClientRect(hwnd, &mut area);
                        let dc = wparam as HDC;
                        FillRect(dc, &area, background.brush(dc, hwnd, hwnd));
                        Some(TRUE as isize)
                    }
                    WM_CTLCOLORSTATIC if lparam != 0 => {
                        let dc = wparam as HDC;
                        SetBkMode(dc, TRANSPARENT as i32);
                        SetTextColor(dc, color([41, 35, 63]));
                        Some(background.brush(dc, hwnd, lparam as HWND) as isize)
                    }
                    WM_DRAWITEM if lparam != 0 => {
                        let item = &*(lparam as *const DRAWITEMSTRUCT);
                        let dc = item.hDC;
                        let brush = background.brush(dc, hwnd, item.hwndItem);
                        FillRect(dc, &item.rcItem, brush);
                        draw_button(
                            item,
                            primary.contains(&item.hwndItem),
                            item.hwndItem == drop_zone,
                        );
                        Some(TRUE as isize)
                    }
                    _ => None,
                }
            }
        },
    )
}

unsafe fn draw_button(item: &DRAWITEMSTRUCT, primary: bool, drop_zone: bool) {
    let dc = item.hDC;
    let mut area = item.rcItem;
    let mut label = [0u16; 64];
    let len = unsafe { GetWindowTextW(item.hwndItem, label.as_mut_ptr(), label.len() as i32) };
    let stopping = String::from_utf16_lossy(&label[..len as usize]).starts_with("Stop ");
    let disabled = item.itemState & ODS_DISABLED != 0;
    let (top, middle, bottom, outline) = if disabled {
        (
            [250, 247, 252],
            [240, 234, 246],
            [247, 242, 251],
            [216, 205, 230],
        )
    } else if drop_zone {
        (
            [254, 251, 255],
            [246, 239, 255],
            [250, 244, 255],
            [202, 184, 226],
        )
    } else if stopping {
        (
            [255, 247, 234],
            [255, 200, 142],
            [255, 233, 209],
            [213, 145, 80],
        )
    } else if primary {
        (
            [240, 248, 255],
            [152, 195, 255],
            [219, 240, 255],
            [93, 132, 198],
        )
    } else {
        (
            [255, 255, 255],
            [225, 223, 230],
            [251, 250, 252],
            [168, 162, 177],
        )
    };
    let text = if disabled {
        [116, 105, 130]
    } else {
        [35, 34, 52]
    };
    let height = (area.bottom - area.top).max(2);
    let radius = if drop_zone { 32 } else { height - 1 };
    let pressed = if item.itemState & ODS_SELECTED != 0 {
        14
    } else {
        0
    };
    unsafe {
        let brush = GetStockObject(DC_BRUSH as i32);
        let saved = SaveDC(dc);
        let region =
            CreateRoundRectRgn(area.left, area.top, area.right, area.bottom, radius, radius);
        if saved != 0 && !region.is_null() {
            SelectClipRgn(dc, region);
            for row in 0..height {
                let midpoint = height / 2;
                let (from, to, part, length) = if row <= midpoint {
                    (top, middle, row, midpoint)
                } else {
                    (middle, bottom, row - midpoint, height - midpoint)
                };
                let shade = std::array::from_fn(|i| {
                    ((from[i] * (length - part) + to[i] * part) / length - pressed).max(0) as u8
                });
                SetDCBrushColor(dc, color(shade));
                let y = area.top + row;
                FillRect(
                    dc,
                    &RECT {
                        left: area.left,
                        top: y,
                        right: area.right,
                        bottom: y + 1,
                    },
                    brush.cast(),
                );
            }
        }
        if saved != 0 {
            RestoreDC(dc, saved);
        }
        DeleteObject(region.cast());
        let old_brush = SelectObject(dc, GetStockObject(HOLLOW_BRUSH as i32));
        let old_pen = SelectObject(dc, GetStockObject(DC_PEN as i32));
        SetDCPenColor(dc, color(outline));
        RoundRect(
            dc,
            area.left,
            area.top,
            area.right,
            area.bottom,
            radius,
            radius,
        );

        let font = SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as _;
        let old_font = SelectObject(dc, font);
        let old_mode = SetBkMode(dc, TRANSPARENT as i32);
        let old_color = SetTextColor(dc, color(text));
        DrawTextW(
            dc,
            label.as_ptr(),
            len,
            &mut area,
            DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX,
        );
        SetTextColor(dc, old_color);
        SetBkMode(dc, old_mode);
        SelectObject(dc, old_font);
        if item.itemState & ODS_FOCUS != 0 {
            SetDCPenColor(dc, color([66, 67, 124]));
            RoundRect(
                dc,
                area.left + 3,
                area.top + 3,
                area.right - 3,
                area.bottom - 3,
                radius - 6,
                radius - 6,
            );
        }
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
    }
}

fn color([red, green, blue]: [u8; 3]) -> u32 {
    u32::from_le_bytes([red, green, blue, 0])
}

const QR_TIMER_ID: u32 = 0xDA52;

pub fn qr_timer_handle(window: &nwg::Window) -> Option<nwg::ControlHandle> {
    window
        .handle
        .hwnd()
        .map(|hwnd| nwg::ControlHandle::Timer(hwnd, QR_TIMER_ID))
}

pub fn start_qr_timer(window: &nwg::Window) -> bool {
    window.handle.hwnd().is_some_and(|hwnd| unsafe {
        winapi::um::winuser::SetTimer(hwnd, QR_TIMER_ID as usize, 16, None) != 0
    })
}

pub fn stop_qr_timer(window: &nwg::Window) {
    if let Some(hwnd) = window.handle.hwnd() {
        unsafe { winapi::um::winuser::KillTimer(hwnd, QR_TIMER_ID as usize) };
    }
}
