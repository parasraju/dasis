//! Small antialiased overlay surfaces drawn at the actual window DPI.
//! GDI's RoundRect/Polyline have binary coverage; compositing partial coverage
//! pixels over the existing backdrop avoids stair-stepped corners and strokes.
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    slice,
};
use winapi::{
    shared::windef::{HBITMAP, HDC, HGDIOBJ},
    um::wingdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, AlphaBlend, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, SRCCOPY, SelectObject,
    },
};

/// A full opaque frame, including the backdrop, is presented with a single blit.
/// Owner-draw controls never expose a cleared frame during invalidation.
pub(super) struct Frame {
    pub dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Frame {
    pub(super) fn new(dest: HDC, width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(dest);
            if dc.is_null() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(dest, width, height);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap.cast());
            if old.is_null() || old as isize == -1 {
                DeleteObject(bitmap.cast());
                DeleteDC(dc);
                return None;
            }
            Some(Self {
                dc,
                bitmap,
                old,
                width,
                height,
            })
        }
    }
    pub(super) fn present(&self, dest: HDC, x: i32, y: i32) {
        unsafe {
            BitBlt(dest, x, y, self.width, self.height, self.dc, 0, 0, SRCCOPY);
        }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap.cast());
            DeleteDC(self.dc);
        }
    }
}

pub(super) struct Layer {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *mut [u8; 4],
    width: i32,
    height: i32,
}

impl Layer {
    pub(super) fn new(dc: HDC, width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let mem = CreateCompatibleDC(dc);
            if mem.is_null() {
                return None;
            }
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height; // top-down BGRA
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut raw = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
            if bitmap.is_null() || raw.is_null() {
                if !bitmap.is_null() {
                    DeleteObject(bitmap.cast());
                }
                DeleteDC(mem);
                return None;
            }
            let old = SelectObject(mem, bitmap.cast());
            if old.is_null() || old as isize == -1 {
                DeleteObject(bitmap.cast());
                DeleteDC(mem);
                return None;
            }
            let pixels = raw.cast::<[u8; 4]>();
            slice::from_raw_parts_mut(pixels, width as usize * height as usize).fill([0; 4]);
            Some(Self {
                dc: mem,
                bitmap,
                old,
                pixels,
                width,
                height,
            })
        }
    }

    fn area(&mut self, bounds: [f32; 4], color: [u8; 3], coverage: impl Fn(f32, f32) -> f32) {
        let [l, t, r, b] = bounds;
        let left = (l.floor() as i32).clamp(0, self.width);
        let top = (t.floor() as i32).clamp(0, self.height);
        let right = (r.ceil() as i32).clamp(0, self.width);
        let bottom = (b.ceil() as i32).clamp(0, self.height);
        let pixels = unsafe {
            slice::from_raw_parts_mut(self.pixels, self.width as usize * self.height as usize)
        };
        for y in top..bottom {
            for x in left..right {
                let alpha = (coverage(x as f32 + 0.5, y as f32 + 0.5) * 255.0).round() as u16;
                if alpha == 0 {
                    continue;
                }
                let p = &mut pixels[(y * self.width + x) as usize];
                // Source-over, premultiplied BGRA as required by AlphaBlend.
                let inverse = 255 - alpha;
                for (channel, value) in [color[2], color[1], color[0]].into_iter().enumerate() {
                    p[channel] =
                        ((value as u16 * alpha + p[channel] as u16 * inverse + 127) / 255) as u8;
                }
                p[3] = (alpha + (p[3] as u16 * inverse + 127) / 255) as u8;
            }
        }
    }

    pub(super) fn round(&mut self, rect: [f32; 4], radius: f32, color: [u8; 3]) {
        let [l, t, r, b] = rect;
        if r <= l || b <= t {
            return;
        }
        self.area([l - 1., t - 1., r + 1., b + 1.], color, |x, y| {
            rounded_coverage(rect, radius, x, y)
        });
    }

    pub(super) fn line(&mut self, a: (f32, f32), b: (f32, f32), thickness: f32, color: [u8; 3]) {
        let radius = thickness / 2.;
        let pad = radius + 1.;
        let vx = b.0 - a.0;
        let vy = b.1 - a.1;
        let len_squared = vx * vx + vy * vy;
        self.area(
            [
                a.0.min(b.0) - pad,
                a.1.min(b.1) - pad,
                a.0.max(b.0) + pad,
                a.1.max(b.1) + pad,
            ],
            color,
            |x, y| {
                let t = if len_squared > 0. {
                    ((x - a.0) * vx + (y - a.1) * vy) / len_squared
                } else {
                    0.
                }
                .clamp(0., 1.);
                let distance = (x - (a.0 + t * vx)).hypot(y - (a.1 + t * vy));
                (radius + 0.5 - distance).clamp(0., 1.)
            },
        );
    }

    pub(super) fn present(&self, dest: HDC, x: i32, y: i32) {
        unsafe {
            AlphaBlend(
                dest,
                x,
                y,
                self.width,
                self.height,
                self.dc,
                0,
                0,
                self.width,
                self.height,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA,
                },
            );
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap.cast());
            DeleteDC(self.dc);
        }
    }
}

fn rounded_coverage([l, t, r, b]: [f32; 4], radius: f32, x: f32, y: f32) -> f32 {
    let hw = (r - l) / 2.;
    let hh = (b - t) / 2.;
    let rad = radius.clamp(0., hw.min(hh));
    let dx = (x - (l + r) / 2.).abs() - (hw - rad);
    let dy = (y - (t + b) / 2.).abs() - (hh - rad);
    let distance = if dx <= 0. || dy <= 0. {
        dx.max(dy) - rad
    } else {
        dx.hypot(dy) - rad
    };
    (0.5 - distance).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::rounded_coverage;

    #[test]
    fn curved_edges_have_partial_coverage_and_are_symmetric() {
        // Non-binary coverage at the rounded corner, opaque center, transparent outside.
        let bounds = [0., 0., 32., 32.];
        let mut partial = 0;
        for y in 0..32 {
            for x in 0..32 {
                let a = rounded_coverage(bounds, 16., x as f32 + 0.5, y as f32 + 0.5);
                let b = rounded_coverage(bounds, 16., 31.5 - x as f32, y as f32 + 0.5);
                assert_eq!(a, b);
                partial += usize::from(a > 0. && a < 1.);
            }
        }
        assert!(partial > 32);
        assert_eq!(rounded_coverage(bounds, 16., 0.5, 0.5), 0.);
        assert_eq!(rounded_coverage(bounds, 16., 16., 16.), 1.);
    }
}
