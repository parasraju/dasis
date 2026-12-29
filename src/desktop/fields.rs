//! Native adaptations of shadcn/ui's New York SelectTrigger and Input.
//! Keep the system combo popup, keyboard navigation and text selection.
//! The rounded outer borders and padding are laid out in assets/panel.svg.
use std::{mem::zeroed, ptr::null_mut};

use native_windows_gui as nwg;
use winapi::um::{
    wingdi::{
        DC_BRUSH, GetStockObject, SelectObject, SetBkMode, SetDCBrushColor, SetTextColor,
        TRANSPARENT,
    },
    winuser::{
        BeginPaint, CB_SETITEMHEIGHT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DrawTextW, EndPaint,
        FillRect, GWL_STYLE, GetClientRect, GetFocus, GetWindowLongW, GetWindowTextW,
        InvalidateRect, LB_SETITEMHEIGHT, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SendMessageW, SetWindowLongW, SetWindowPos, WM_GETFONT, WM_KILLFOCUS, WM_PAINT,
        WM_SETFOCUS, WS_BORDER,
    },
};

pub const FIELD: [u8; 3] = [32, 36, 35];

pub fn install(ui: &super::Desktop) -> Result<nwg::RawEventHandler, nwg::NwgError> {
    let width = super::native::client_size(&ui.window).0;
    let px = move |n: i32| (n * width as i32 + super::WINDOW_WIDTH / 2) / super::WINDOW_WIDTH;
    unsafe {
        for handle in [ui.list.handle, ui.link.handle, ui.network.handle] {
            let hwnd = handle.hwnd().unwrap();
            SetWindowLongW(
                hwnd,
                GWL_STYLE,
                GetWindowLongW(hwnd, GWL_STYLE) & !(WS_BORDER as i32),
            );
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
        SendMessageW(
            ui.list.handle.hwnd().unwrap(),
            LB_SETITEMHEIGHT,
            0,
            px(24) as isize,
        );
        SendMessageW(
            ui.network.handle.hwnd().unwrap(),
            CB_SETITEMHEIGHT,
            usize::MAX,
            px(28) as isize,
        );
    }
    nwg::bind_raw_event_handler(
        &ui.network.handle,
        0x1_DA54,
        move |hwnd, msg, _, _| unsafe {
            match msg {
                WM_SETFOCUS | WM_KILLFOCUS => {
                    InvalidateRect(hwnd, null_mut(), 0);
                    None
                }
                WM_PAINT => {
                    let mut paint = zeroed();
                    let dc = BeginPaint(hwnd, &mut paint);
                    let mut rect = zeroed();
                    GetClientRect(hwnd, &mut rect);
                    let focused = GetFocus() == hwnd;
                    SetDCBrushColor(dc, super::native::color(FIELD));
                    FillRect(dc, &rect, GetStockObject(DC_BRUSH as i32).cast());
                    let old = SelectObject(dc, SendMessageW(hwnd, WM_GETFONT, 0, 0) as _);
                    SetBkMode(dc, TRANSPARENT as i32);
                    let mut value = [0u16; 64];
                    let len = GetWindowTextW(hwnd, value.as_mut_ptr(), 64);
                    let label = if len == 0 {
                        "No network found".encode_utf16().collect::<Vec<_>>()
                    } else {
                        value[..len as usize].to_vec()
                    };
                    let flags = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
                    rect.left += px(8);
                    rect.right -= px(10);
                    let tint = if focused {
                        [225, 226, 220]
                    } else if len == 0 {
                        [177, 187, 182]
                    } else {
                        [244; 3]
                    };
                    SetTextColor(dc, super::native::color(tint));
                    DrawTextW(dc, label.as_ptr(), label.len() as i32, &mut rect, flags);
                    let x = rect.right - px(6);
                    let y = rect.bottom / 2;
                    let size = px(16);
                    if let Some(mut arrow) = super::paint::Layer::new(dc, size, size) {
                        let c = size as f32 / 2.;
                        let scale = size as f32 / 16.;
                        arrow.line(
                            (c - 5. * scale, c - 2. * scale),
                            (c, c + 3. * scale),
                            1.6 * scale,
                            tint,
                        );
                        arrow.line(
                            (c, c + 3. * scale),
                            (c + 5. * scale, c - 2. * scale),
                            1.6 * scale,
                            tint,
                        );
                        arrow.present(dc, x - size / 2, y - size / 2);
                    }
                    SelectObject(dc, old);
                    EndPaint(hwnd, &paint);
                    Some(0)
                }
                _ => None,
            }
        },
    )
}
