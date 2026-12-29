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
            CreateCompatibleDC, CreatePatternBrush, DC_BRUSH, DC_PEN, DeleteDC, DeleteObject,
            GetStockObject, RestoreDC, RoundRect, SaveDC, SelectObject, SetBkColor, SetBkMode,
            SetBrushOrgEx, SetDCBrushColor, SetDCPenColor, SetTextColor, TRANSPARENT,
        },
        winuser::{
            BS_OWNERDRAW, ClientToScreen, DRAWITEMSTRUCT, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE,
            DT_VCENTER, DrawIconEx, DrawTextW, FillRect, GWL_STYLE, GetClientRect, GetWindowLongW,
            GetWindowRect, GetWindowTextW, InvalidateRect, IsIconic, IsZoomed, KillTimer,
            MINMAXINFO, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, SC_MAXIMIZE,
            SPI_GETCLIENTAREAANIMATION, SW_RESTORE, SW_SHOWNORMAL, SWP_NOSIZE, ScreenToClient,
            SendMessageW, SetTimer, SetWindowLongW, ShowWindow, SystemParametersInfoW, TME_LEAVE,
            TRACKMOUSEEVENT, TrackMouseEvent, WINDOWPOS, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX,
            WM_CTLCOLORSTATIC, WM_DRAWITEM, WM_ENABLE, WM_ERASEBKGND, WM_GETFONT, WM_GETMINMAXINFO,
            WM_MOUSELEAVE, WM_MOUSEMOVE, WM_SHOWWINDOW, WM_SYSCOMMAND, WM_TIMER,
            WM_WINDOWPOSCHANGING,
        },
    },
};

const SURFACE: [u8; 3] = [25, 29, 28];

// NWG scales logical geometry using the system DPI, but init() alone does
// not opt the process into native DPI rendering. Opt in before any HWND or
// font exists so Windows never stretches the primary-display UI bitmap.
pub fn enable_dpi_awareness() {
    unsafe {
        winapi::um::winuser::SetProcessDPIAware();
    }
}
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

// The controls and artwork use one fixed logical canvas. Keep the frame's
// physical dimensions in sync with the DPI-aware dimensions at construction.
pub fn show_normal(window: &nwg::Window) {
    if let Some(hwnd) = window.handle.hwnd() {
        unsafe {
            ShowWindow(hwnd, SW_SHOWNORMAL);
            // A launcher may override the first ShowWindow call with its
            // requested window state, even for a non-resizable window.
            if IsZoomed(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
        }
    }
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
    let background = Rc::new(surface(&ui.window, wallpaper, panel));
    let (width, height) = client_size(&ui.window);
    let mut bounds: RECT = unsafe { zeroed() };
    unsafe { GetWindowRect(ui.window.handle.hwnd().unwrap(), &mut bounds) };
    let fixed = POINT {
        x: bounds.right - bounds.left,
        y: bounds.bottom - bounds.top,
    };
    let count = ui.count.handle.hwnd();
    let link = ui.link.handle.hwnd();
    let muted = [ui.status.handle.hwnd(), ui.network_label.handle.hwnd()];
    let minimize = ui.minimize.handle.hwnd();
    let close = ui.close.handle.hwnd();
    let drop_zone = ui.empty.handle.hwnd();
    let add = ui.add.handle.hwnd();
    let toggle = ui.toggle.handle.hwnd().unwrap();
    let copy = ui.copy.handle.hwnd();
    let mut handlers = vec![
        super::fields::install(ui)?,
        install_qr(ui, background.clone())?,
    ];
    let mut buttons = Vec::new();
    for button in [
        &ui.minimize,
        &ui.close,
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
        // Keep the empty drop target static: no hover timer, color shift or
        // moving icon. Native mouse, file-drop and keyboard actions stay intact.
        if button.handle.hwnd() != drop_zone {
            handlers.push(animate(button, level.clone())?);
        }
        // The owner-draw renderer fills a complete backing frame. Prevent
        // the native control class from separately clearing it first.
        handlers.push(nwg::bind_raw_event_handler(
            &button.handle,
            0x1_DA56,
            |_, msg, _, _| (msg == WM_ERASEBKGND).then_some(TRUE as isize),
        )?);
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
                    winapi::um::winuser::WM_NCHITTEST => {
                        // Signed screen coordinates also support monitors left of the primary.
                        let mut pt = POINT {
                            x: lparam as i16 as i32,
                            y: (lparam >> 16) as i16 as i32,
                        };
                        ScreenToClient(hwnd, &mut pt);
                        let drag_height = (36 * height / 500) as i32;
                        (pt.x >= 0 && pt.x < width as i32 && pt.y >= 0 && pt.y < drag_height)
                            .then_some(winapi::um::winuser::HTCAPTION as isize)
                    }
                    WM_GETMINMAXINFO if lparam != 0 => {
                        let limits = &mut *(lparam as *mut MINMAXINFO);
                        limits.ptMinTrackSize = fixed;
                        limits.ptMaxTrackSize = fixed;
                        limits.ptMaxSize = fixed;
                        Some(0)
                    }
                    WM_SYSCOMMAND if wparam & 0xFFF0 == SC_MAXIMIZE as usize => Some(0),
                    WM_WINDOWPOSCHANGING if lparam != 0 => {
                        let position = &mut *(lparam as *mut WINDOWPOS);
                        // Preserve the minimized window's system-managed size;
                        // ordinary and snap-driven resizes use our fixed canvas.
                        if position.flags & SWP_NOSIZE == 0 && IsIconic(hwnd) == 0 {
                            position.cx = fixed.x;
                            position.cy = fixed.y;
                        }
                        None
                    }
                    WM_ERASEBKGND => {
                        let mut area: RECT = zeroed();
                        GetClientRect(hwnd, &mut area);
                        // Do not tile the panel if Windows asks us to paint an
                        // enlarged client area before the size guard runs.
                        if area.right > width as i32 || area.bottom > height as i32 {
                            SetDCBrushColor(dc, color(SURFACE));
                            FillRect(dc, &area, GetStockObject(DC_BRUSH as i32).cast());
                        }
                        area.right = area.right.min(width as i32);
                        area.bottom = area.bottom.min(height as i32);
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
                        let frame = super::paint::Frame::new(
                            item.hDC,
                            item.rcItem.right - item.rcItem.left,
                            item.rcItem.bottom - item.rcItem.top,
                        );
                        let mut buffered = *item;
                        if let Some(frame) = &frame {
                            buffered.hDC = frame.dc;
                            buffered.rcItem = RECT {
                                left: 0,
                                top: 0,
                                right: item.rcItem.right - item.rcItem.left,
                                bottom: item.rcItem.bottom - item.rcItem.top,
                            };
                        }
                        let brush = background.brush(buffered.hDC, hwnd, buffered.hwndItem);
                        FillRect(buffered.hDC, &buffered.rcItem, brush);
                        draw_button(
                            &buffered,
                            id == Some(toggle)
                                || id == copy
                                || (id == add && winapi::um::winuser::IsWindowEnabled(toggle) == 0),
                            id == drop_zone,
                            if id == minimize {
                                Some(ChromeGlyph::Minimize)
                            } else if id == close {
                                Some(ChromeGlyph::Close)
                            } else {
                                None
                            },
                            level.get(),
                            width as f32 / super::WINDOW_WIDTH as f32,
                        );
                        if let Some(frame) = &frame {
                            frame.present(item.hDC, item.rcItem.left, item.rcItem.top);
                        }
                        Some(TRUE as isize)
                    }
                    _ => None,
                }
            }
        },
    )?);
    Ok(handlers)
}

// Standard-polarity QR modules, with at least four light modules' clearance
// on every side. The light cells and quiet zone are the actual sky artwork,
// not an opaque white bitmap. Keep every module an integral physical square.
fn qr_layout(modules: usize, width: i32, height: i32) -> Option<(i32, i32, i32)> {
    let modules = i32::try_from(modules).ok()?;
    let extent = modules.checked_add(8)?;
    if modules <= 0 || width <= 0 || height <= 0 {
        return None;
    }
    let scale = width.min(height) / extent;
    if scale == 0 {
        return None;
    }
    Some((
        scale,
        (width - modules * scale) / 2,
        (height - modules * scale) / 2,
    ))
}

fn install_qr(
    ui: &super::Desktop,
    background: Rc<Background>,
) -> Result<nwg::RawEventHandler, nwg::NwgError> {
    use winapi::um::winuser::{BeginPaint, EndPaint, WM_PAINT, WM_PRINTCLIENT};
    let parent = ui.window.handle.hwnd().unwrap();
    let matrix = ui.qr_code.clone();
    nwg::bind_raw_event_handler(
        &ui.qr.handle,
        0x1_DA57,
        move |hwnd, msg, wparam, _| unsafe {
            let paint = |dc: HDC| {
                if dc.is_null() {
                    return;
                }
                let mut area: RECT = zeroed();
                GetClientRect(hwnd, &mut area);
                let frame = super::paint::Frame::new(dc, area.right, area.bottom);
                let target = frame.as_ref().map_or(dc, |frame| frame.dc);
                // Sample the same parent-aligned wallpaper even during the QR
                // reveal movement, so there is no rectangular seam.
                FillRect(target, &area, background.brush(target, parent, hwnd));
                if let Some(code) = matrix.borrow().as_ref() {
                    let modules = code.width();
                    if let Some((scale, left, top)) = qr_layout(modules, area.right, area.bottom) {
                        SetDCBrushColor(target, color([10, 14, 13]));
                        let brush = GetStockObject(DC_BRUSH as i32).cast();
                        for y in 0..modules {
                            for x in 0..modules {
                                if code[(x, y)] == qrcode::Color::Dark {
                                    let x = left + x as i32 * scale;
                                    let y = top + y as i32 * scale;
                                    let cell = RECT {
                                        left: x,
                                        top: y,
                                        right: x + scale,
                                        bottom: y + scale,
                                    };
                                    FillRect(target, &cell, brush);
                                }
                            }
                        }
                    }
                }
                if let Some(frame) = frame {
                    frame.present(dc, 0, 0);
                }
            };
            match msg {
                WM_PAINT => {
                    let mut ps = zeroed();
                    let dc = BeginPaint(hwnd, &mut ps);
                    paint(dc);
                    EndPaint(hwnd, &ps);
                    Some(0)
                }
                WM_PRINTCLIENT => {
                    paint(wparam as HDC);
                    Some(0)
                }
                WM_ERASEBKGND => Some(TRUE as isize),
                _ => None,
            }
        },
    )
}

#[cfg(test)]
mod qr_tests {
    use super::qr_layout;
    #[test]
    fn qr_layout_preserves_square_modules_and_four_module_quiet_zone() {
        for side in [220, 275, 330, 440] {
            for modules in [21, 29, 33, 37, 41] {
                let (scale, x, y) = qr_layout(modules, side, side + 1).unwrap();
                assert!(scale > 0);
                assert!(x >= 4 * scale && y >= 4 * scale);
                assert!(side - x - modules as i32 * scale >= 4 * scale);
                assert!(side + 1 - y - modules as i32 * scale >= 4 * scale);
            }
        }
        assert!(qr_layout(41, 48, 48).is_none());
    }
}

const INK: [u8; 3] = [16, 20, 18];
const BUTTON_ACCENT: [u8; 3] = [218, 215, 205];

fn blend(from: [u8; 3], to: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (from[i] as f32 * (1.0 - t) + to[i] as f32 * t).round() as u8)
}

#[derive(Clone, Copy)]
enum ChromeGlyph {
    Minimize,
    Close,
}

unsafe fn draw_button(
    item: &DRAWITEMSTRUCT,
    primary: bool,
    drop_zone: bool,
    symbol: Option<ChromeGlyph>,
    level: u8,
    scale: f32,
) {
    let dc = item.hDC;
    let mut area = item.rcItem;
    let mut label = [0u16; 64];
    let len = unsafe { GetWindowTextW(item.hwndItem, label.as_mut_ptr(), label.len() as i32) };
    let disabled = item.itemState & ODS_DISABLED != 0;
    let pressed = !drop_zone && item.itemState & ODS_SELECTED != 0;
    let t = if disabled || drop_zone {
        0.
    } else {
        level as f32 / FRAMES as f32
    };
    // Neutral, warm action colors match the existing dark card and mascot's
    // golden housing. State ("On"/"Off", "Stop"/"Start") remains explicit text.
    let (base, hover, text, border) = if disabled {
        ([35, 39, 38], [35, 39, 38], [163, 169, 166], [47, 51, 49])
    } else if drop_zone {
        ([32, 36, 35], [32, 36, 35], [242, 246, 244], [77, 84, 80])
    } else if primary {
        ([222, 219, 209], [241, 238, 229], INK, [238, 234, 224])
    } else {
        ([43, 47, 46], [58, 63, 61], [245, 245, 242], [65, 71, 68])
    };
    let fill = if pressed {
        blend(base, INK, 0.14)
    } else {
        blend(base, hover, t)
    };
    let outline = blend(border, hover, t * 0.5);
    let height = (area.bottom - area.top) as f32;
    let width = (area.right - area.left) as f32;
    let radius = if drop_zone {
        18. * scale
    } else if symbol.is_some() {
        height / 2.
    } else {
        (11. * scale).min(height / 2.)
    };
    let offset = if pressed { 1. * scale } else { 0. };
    let inset = |[l, t, r, b]: [f32; 4], d: f32| [l + d, t + d, r - d, b - d];
    let bounds = [0., offset, width, height];
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        if let Some(mut layer) = super::paint::Layer::new(dc, width as i32, height as i32) {
            layer.round(bounds, radius, outline);
            if outline != fill {
                let d = scale.max(1.);
                layer.round(inset(bounds, d), (radius - d).max(0.), fill);
            }
            if item.itemState & ODS_FOCUS != 0
                && item.itemState & winapi::um::winuser::ODS_NOFOCUSRECT == 0
            {
                let d = 3. * scale;
                layer.round(
                    inset(bounds, d),
                    (radius - d).max(0.),
                    if primary { INK } else { BUTTON_ACCENT },
                );
                layer.round(inset(bounds, d + scale), (radius - d - scale).max(0.), fill);
            }
            if drop_zone {
                let x = width / 2.;
                let y = 34. * scale;
                let point = |a: f32, b: f32| (x + a * scale, y + b * scale);
                for (a, b) in [
                    (point(-9., 9.), point(0., 0.)),
                    (point(0., 0.), point(9., 9.)),
                    (point(0., 0.), point(0., 20.)),
                    (point(-15., 17.), point(-15., 26.)),
                    (point(-15., 26.), point(15., 26.)),
                    (point(15., 26.), point(15., 17.)),
                ] {
                    layer.line(a, b, 2.5 * scale, BUTTON_ACCENT);
                }
            } else if let Some(symbol) = symbol {
                // Stroke these at the same physical scale as the native buttons.
                // A font glyph is not guaranteed to be centered or circular.
                let x = width / 2.;
                let y = (height + offset) / 2.;
                let d = 4. * scale;
                if matches!(symbol, ChromeGlyph::Minimize) {
                    layer.line((x - d, y), (x + d, y), 1.6 * scale, text);
                } else {
                    layer.line((x - d, y - d), (x + d, y + d), 1.6 * scale, text);
                    layer.line((x - d, y + d), (x + d, y - d), 1.6 * scale, text);
                }
            }
            layer.present(dc, area.left, area.top);
            if symbol.is_some() {
                RestoreDC(dc, saved);
                return;
            }
        } else {
            // If Windows cannot allocate the overlay, retain usable native controls.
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
                (radius * 2.) as i32,
                (radius * 2.) as i32,
            );
        }
        area.top += offset.round() as i32;
        if drop_zone {
            area.top += (46. * scale).round() as i32;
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
    window
        .handle
        .hwnd()
        .map(|hwnd| nwg::ControlHandle::Timer(hwnd, INBOX_TIMER_ID))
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
