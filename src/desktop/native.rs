use std::{
    cell::Cell,
    ffi::OsString,
    mem::{size_of, zeroed},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::null_mut,
    rc::Rc,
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
            CreateCompatibleDC, CreatePatternBrush, CreatePen, DC_BRUSH, DC_PEN, DeleteDC,
            DeleteObject, GetStockObject, HOLLOW_BRUSH, PS_SOLID, Polyline, RestoreDC, RoundRect,
            SaveDC, SelectObject, SetBkColor, SetBkMode, SetBrushOrgEx, SetDCBrushColor,
            SetDCPenColor, SetTextColor, TRANSPARENT,
        },
        winuser::{
            BS_OWNERDRAW, ClientToScreen, DRAWITEMSTRUCT, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE,
            DT_VCENTER, DrawIconEx, DrawTextW, FillRect, GWL_STYLE, GetClientRect, GetWindowLongW,
            GetWindowTextW, InvalidateRect, KillTimer, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED,
            SPI_GETCLIENTAREAANIMATION, ScreenToClient, SendMessageW, SetTimer, SetWindowLongW,
            SystemParametersInfoW, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, WM_CTLCOLOREDIT,
            WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_ENABLE, WM_ERASEBKGND,
            WM_GETFONT, WM_MOUSELEAVE, WM_MOUSEMOVE, WM_SHOWWINDOW, WM_TIMER,
        },
    },
};

const SURFACE: [u8; 3] = [25, 29, 28];
fn style_button(button: &nwg::Button) {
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

// Composite the folder onto the sky once, so labels and rounded control
// corners can all sample the same background at the current display scale.
fn surface(window: &nwg::Window, wallpaper: &nwg::Bitmap, panel: &nwg::Icon) -> Background {
    const DI_NORMAL: u32 = 3;
    let (width, height) = client_size(window);
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let old = SelectObject(dc, wallpaper.handle.cast());
        DrawIconEx(
            dc,
            0,
            0,
            panel.handle.cast(),
            width as i32,
            height as i32,
            0,
            null_mut(),
            DI_NORMAL,
        );
        SelectObject(dc, old);
        DeleteDC(dc);
        Background(CreatePatternBrush(wallpaper.handle.cast()))
    }
}

const HOVER_TIMER: usize = 0xDA53;
const FRAMES: u8 = 9;

fn animate(
    button: &nwg::Button,
    level: Rc<Cell<u8>>,
) -> Result<nwg::RawEventHandler, nwg::NwgError> {
    let inside = Cell::new(false);
    nwg::bind_raw_event_handler(&button.handle, 0x1_DA53, move |hwnd, msg, w, _| {
        unsafe {
            match msg {
                WM_MOUSEMOVE if !inside.get() => {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut track) == 0 {
                        return None;
                    }
                    inside.set(true);
                }
                winapi::um::winuser::WM_KILLFOCUS | WM_MOUSELEAVE | WM_SHOWWINDOW | WM_ENABLE
                    if inside.get() =>
                {
                    inside.set(false)
                }
                WM_TIMER if w == HOVER_TIMER => {
                    let next = if inside.get() {
                        (level.get() + 1).min(FRAMES)
                    } else {
                        level.get().saturating_sub(1)
                    };
                    level.set(next);
                    if next == 0 || next == FRAMES {
                        KillTimer(hwnd, HOVER_TIMER);
                    }
                    InvalidateRect(hwnd, null_mut(), 0);
                    return Some(0);
                }
                _ => return None,
            }
            if !motion_allowed() || SetTimer(hwnd, HOVER_TIMER, 16, None) == 0 {
                KillTimer(hwnd, HOVER_TIMER);
                level.set(if inside.get() { FRAMES } else { 0 });
                InvalidateRect(hwnd, null_mut(), 0);
            }
        }
        None
    })
}

pub(super) fn paint_window(
    ui: &super::Desktop,
    wallpaper: &nwg::Bitmap,
    panel: &nwg::Icon,
) -> Result<Vec<nwg::RawEventHandler>, nwg::NwgError> {
    let background = surface(&ui.window, wallpaper, panel);
    let count = ui.count.handle.hwnd();
    let link = ui.link.handle.hwnd();
    let muted = [ui.status.handle.hwnd(), ui.network_label.handle.hwnd()];
    let drop_zone = ui.empty.handle.hwnd();
    let add = ui.add.handle.hwnd();
    let toggle = ui.toggle.handle.hwnd().unwrap();
    let copy = ui.copy.handle.hwnd();
    let mut handlers = vec![super::fields::install(ui)?];
    let mut buttons = Vec::new();
    for button in [
        &ui.add,
        &ui.remove,
        &ui.priority,
        &ui.uploads,
        &ui.inbox,
        &ui.toggle,
        &ui.refresh,
        &ui.copy,
        &ui.empty,
    ] {
        style_button(button);
        let level = Rc::new(Cell::new(0));
        handlers.push(animate(button, level.clone())?);
        buttons.push((button.handle.hwnd(), level));
    }
    handlers.push(nwg::bind_raw_event_handler(
        &ui.window.handle,
        0x1_DA51,
        move |hwnd, message, wparam, lparam| {
            let child = lparam as HWND;
            let dc = wparam as HDC;
            // Windows supplies valid device contexts and item data for these messages.
            unsafe {
                match message {
                    WM_ERASEBKGND => {
                        let mut area: RECT = zeroed();
                        GetClientRect(hwnd, &mut area);
                        FillRect(dc, &area, background.brush(dc, hwnd, hwnd));
                        Some(TRUE as isize)
                    }
                    WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC if lparam != 0 => {
                        if message != WM_CTLCOLORSTATIC || Some(child) == link {
                            SetTextColor(dc, color([249; 3]));
                            SetBkColor(dc, color(super::fields::FIELD));
                            SetDCBrushColor(dc, color(super::fields::FIELD));
                            return Some(GetStockObject(DC_BRUSH as i32) as isize);
                        }
                        SetBkMode(dc, TRANSPARENT as i32);
                        SetTextColor(
                            dc,
                            color(if Some(child) == count {
                                INK
                            } else if muted.contains(&Some(child)) {
                                [190, 199, 195]
                            } else {
                                [237, 241, 239]
                            }),
                        );
                        Some(background.brush(dc, hwnd, child) as isize)
                    }
                    WM_DRAWITEM if lparam != 0 => {
                        let item = &*(lparam as *const DRAWITEMSTRUCT);
                        let id = Some(item.hwndItem);
                        let (_, level) = buttons.iter().find(|(handle, _)| *handle == id)?;
                        let brush = background.brush(item.hDC, hwnd, item.hwndItem);
                        FillRect(item.hDC, &item.rcItem, brush);
                        draw_button(
                            item,
                            id == Some(toggle)
                                || id == copy
                                || (id == add && winapi::um::winuser::IsWindowEnabled(toggle) == 0),
                            id == drop_zone,
                            level.get(),
                        );
                        Some(TRUE as isize)
                    }
                    _ => None,
                }
            }
        },
    )?);
    Ok(handlers)
}

const INK: [u8; 3] = [16, 20, 18];
const MINT: [u8; 3] = [69, 249, 156];

fn blend(from: [u8; 3], to: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (from[i] as f32 * (1.0 - t) + to[i] as f32 * t).round() as u8)
}

unsafe fn draw_button(item: &DRAWITEMSTRUCT, primary: bool, drop_zone: bool, level: u8) {
    let dc = item.hDC;
    let mut area = item.rcItem;
    let mut label = [0u16; 64];
    let len = unsafe { GetWindowTextW(item.hwndItem, label.as_mut_ptr(), label.len() as i32) };
    let stopping = String::from_utf16_lossy(&label[..len as usize]).starts_with("Stop ");
    let disabled = item.itemState & ODS_DISABLED != 0;
    let pressed = item.itemState & ODS_SELECTED != 0;
    let t = if disabled {
        0.
    } else {
        level as f32 / FRAMES as f32
    };
    let (base, hover, text) = if disabled {
        ([41, 44, 43], [41, 44, 43], [165, 171, 168])
    } else if drop_zone {
        ([32, 36, 35], [40, 56, 49], [242, 246, 244])
    } else if stopping {
        ([255, 162, 141], [255, 190, 171], INK)
    } else if primary {
        (MINT, [146, 255, 203], INK)
    } else {
        ([48, 52, 51], [68, 74, 72], [245; 3])
    };
    let fill = if pressed {
        blend(base, INK, 0.18)
    } else {
        blend(base, hover, t)
    };
    let outline = if drop_zone {
        blend([77, 88, 84], MINT, t)
    } else {
        fill
    };
    let scale = area.bottom as f32 / if drop_zone { 124. } else { 46. };
    let px = |n: i32| (n as f32 * scale).round() as i32;
    let radius = if drop_zone { px(36) } else { area.bottom };
    let offset = if pressed { px(2) } else { 0 };
    area.top += offset;
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        SelectObject(dc, GetStockObject(DC_BRUSH as i32));
        SelectObject(dc, GetStockObject(DC_PEN as i32));
        SetDCBrushColor(dc, color(fill));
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
        if item.itemState & ODS_FOCUS != 0 {
            SelectObject(dc, GetStockObject(HOLLOW_BRUSH as i32));
            SetDCPenColor(dc, color(if primary { INK } else { MINT }));
            let d = px(4);
            RoundRect(
                dc,
                area.left + d,
                area.top + d,
                area.right - d,
                area.bottom - d,
                radius - 2 * d,
                radius - 2 * d,
            );
        }
        if drop_zone {
            let x = area.right / 2;
            let y = px(34) + offset - (t * px(4) as f32).round() as i32;
            let point = |a, b| POINT {
                x: x + px(a),
                y: y + px(b),
            };
            let pen = CreatePen(PS_SOLID as i32, px(3), color(MINT));
            let old = SelectObject(dc, pen.cast());
            for line in [
                &[point(-9, 9), point(0, 0), point(9, 9)][..],
                &[point(0, 0), point(0, 20)],
                &[point(-15, 17), point(-15, 26), point(15, 26), point(15, 17)],
            ] {
                Polyline(dc, line.as_ptr(), line.len() as i32);
            }
            SelectObject(dc, old);
            DeleteObject(pen.cast());
            area.top += px(46);
        }
        SelectObject(dc, SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as _);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color(text));
        DrawTextW(
            dc,
            label.as_ptr(),
            len,
            &mut area,
            DT_SINGLELINE | DT_CENTER | DT_VCENTER | DT_NOPREFIX,
        );
        RestoreDC(dc, saved);
    }
}

pub(super) fn color([red, green, blue]: [u8; 3]) -> u32 {
    u32::from_le_bytes([red, green, blue, 0])
}

const QR_TIMER_ID: u32 = 0xDA52;
const INBOX_TIMER_ID: u32 = 0xDA55;

pub fn inbox_timer_handle(window: &nwg::Window) -> Option<nwg::ControlHandle> {
    window.handle.hwnd().map(|hwnd| nwg::ControlHandle::Timer(hwnd, INBOX_TIMER_ID))
}

pub fn start_inbox_timer(window: &nwg::Window) {
    if let Some(hwnd) = window.handle.hwnd() {
        unsafe { SetTimer(hwnd, INBOX_TIMER_ID as usize, 750, None) };
    }
}

pub fn stop_inbox_timer(window: &nwg::Window) {
    if let Some(hwnd) = window.handle.hwnd() {
        unsafe { KillTimer(hwnd, INBOX_TIMER_ID as usize) };
    }
}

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
