//! A DIB section shared by tiny-skia and GDI, which draws the text.

use crate::gfx::{Align, Canvas};
use crate::sys::wide;
use std::collections::HashMap;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;

pub struct Surface {
    len: usize,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    fonts: HashMap<(i32, bool), HFONT>,
    text_pending: bool,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Surface {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32,
                ..std::mem::zeroed()
            };
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!bmp.is_null() && !bits.is_null(), "out of memory for a {w}x{h} surface");
            let old = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as _);
            Surface { len: (w * h * 4) as usize, dc, bmp, old, bits: bits.cast(), fonts: HashMap::new(), text_pending: false }
        }
    }

    pub fn bitmap(&self) -> HBITMAP { self.bmp }

    pub fn pixels(&mut self) -> &mut [u8] {
        if std::mem::take(&mut self.text_pending) { unsafe { GdiFlush() }; }
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.len) }
    }

    pub fn font(&mut self, px: f32, bold: bool) -> HFONT {
        let px = px.round() as i32;
        *self.fonts.entry((px, bold)).or_insert_with(|| unsafe {
            let face = wide(if bold { "Segoe UI Semibold" } else { "Segoe UI" });
            CreateFontW(-px, 0, 0, 0, if bold { 600 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET as _, OUT_DEFAULT_PRECIS as _,
                CLIP_DEFAULT_PRECIS as _, CLEARTYPE_QUALITY as _, 0, face.as_ptr())
        })
    }

    pub fn text(&mut self, [left, top, right, bottom]: [i32; 4], s: &str, px: f32, bold: bool, c: u32, align: Align) {
        let f = self.font(px, bold);
        let mut rc = RECT { left, top, right, bottom };
        let how = match align { Align::Left => DT_LEFT, Align::Center => DT_CENTER, Align::Right => DT_RIGHT };
        let t: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            SelectObject(self.dc, f);
            SetTextColor(self.dc, (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF);
            DrawTextW(self.dc, t.as_ptr(), t.len() as i32, &mut rc, how | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
        self.text_pending = true;
    }

    pub fn measure(&mut self, s: &str, px: f32, bold: bool) -> f32 {
        let f = self.font(px, bold);
        let t: Vec<u16> = s.encode_utf16().collect();
        let mut z = SIZE { cx: 0, cy: 0 };
        unsafe { SelectObject(self.dc, f); GetTextExtentPoint32W(self.dc, t.as_ptr(), t.len() as i32, &mut z) };
        z.cx as f32
    }

    pub fn clip(&mut self, a: Option<[i32; 4]>) {
        unsafe {
            SelectClipRgn(self.dc, null_mut());
            if let Some([l, t, r, b]) = a { IntersectClipRect(self.dc, l, t, r, b); }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            for f in self.fonts.values() { DeleteObject(*f); }
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

pub fn blit(dc: HDC, c: &Canvas) { unsafe { BitBlt(dc, 0, 0, c.w, c.h, c.surface.dc, 0, 0, SRCCOPY) }; }
