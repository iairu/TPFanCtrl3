//! Drawing surface: a DIB section shared by tiny-skia (anti-aliased shapes) and GDI (text).
//! No GPU or toolkit start-up cost, so the first frame is on screen within milliseconds.

use crate::sys::wide;
use std::collections::HashMap;
use std::ptr::null_mut;
use tiny_skia::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;

/// Rectangle in logical (96 dpi) units.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct R { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

pub const fn r(x: f32, y: f32, w: f32, h: f32) -> R { R { x, y, w, h } }

impl R {
    pub fn inset(self, dx: f32, dy: f32) -> R { r(self.x + dx, self.y + dy, self.w - 2.0 * dx, self.h - 2.0 * dy) }
    pub fn has(self, x: f32, y: f32) -> bool { x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h }
    /// Remove and return a strip from the top, left, or right edge.
    pub fn top(&mut self, h: f32) -> R { let t = r(self.x, self.y, self.w, h); self.y += h; self.h -= h; t }
    pub fn bottom(&mut self, h: f32) -> R { self.h -= h; r(self.x, self.y + self.h, self.w, h) }
    pub fn left(&mut self, w: f32) -> R { let t = r(self.x, self.y, w, self.h); self.x += w; self.w -= w; t }
    pub fn right(&mut self, w: f32) -> R { self.w -= w; r(self.x + self.w, self.y, w, self.h) }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align { Left, Center, Right }

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    fonts: HashMap<(i32, bool), HFONT>,
    text_pending: bool,
}

fn rgba(c: u32) -> Color {
    // Red and blue are swapped because the DIB is BGRA.
    Color::from_rgba8(c as u8, (c >> 8) as u8, (c >> 16) as u8, (c >> 24) as u8)
}

impl Canvas {
    pub fn new(w: i32, h: i32, scale: f32) -> Canvas {
        let (w, h) = (w.max(1), h.max(1));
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
            Canvas { w, h, scale, dc, bmp, old, bits: bits.cast(), fonts: HashMap::new(), text_pending: false }
        }
    }

    pub fn bitmap(&self) -> HBITMAP { self.bmp }

    pub fn pixels(&mut self) -> &mut [u8] {
        if std::mem::take(&mut self.text_pending) { unsafe { GdiFlush() }; }
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
    }

    /// GDI clears alpha wherever it draws text; DWM and icons want opaque pixels.
    pub fn make_opaque(&mut self) { for p in self.pixels().chunks_exact_mut(4) { p[3] = 255 } }

    fn px(&self, v: f32) -> f32 { (v * self.scale).round() }

    pub fn fill(&mut self, a: R, c: u32) {
        let (x0, y0) = (self.px(a.x).max(0.0) as i32, self.px(a.y).max(0.0) as i32);
        let (x1, y1) = ((self.px(a.x + a.w) as i32).min(self.w), (self.px(a.y + a.h) as i32).min(self.h));
        if x1 <= x0 || y1 <= y0 { return }
        let (sa, w) = (c >> 24, self.w);
        let px = self.pixels();
        for y in y0..y1 {
            for p in px[((y * w + x0) * 4) as usize..((y * w + x1) * 4) as usize].chunks_exact_mut(4) {
                for i in 0..3 {
                    let s = c >> (8 * i) & 255;
                    p[i as usize] = ((s * sa + p[i as usize] as u32 * (255 - sa) + 127) / 255) as u8;
                }
                p[3] = 255;
            }
        }
    }

    /// Hairlines stay one physical pixel (or a whole multiple) at every scale.
    pub fn hline(&mut self, x: f32, y: f32, w: f32, c: u32) { let t = self.scale.floor().max(1.0) / self.scale; self.fill(r(x, y, w, t), c) }
    pub fn vline(&mut self, x: f32, y: f32, h: f32, c: u32) { let t = self.scale.floor().max(1.0) / self.scale; self.fill(r(x, y, t, h), c) }

    fn with(&mut self, f: impl FnOnce(&mut PixmapMut)) {
        let (w, h) = (self.w as u32, self.h as u32);
        if let Some(mut p) = PixmapMut::from_bytes(self.pixels(), w, h) { f(&mut p) }
    }

    fn rounded(&self, a: R, radius: f32, inset: f32) -> Option<Path> {
        let (x, y) = (self.px(a.x) + inset, self.px(a.y) + inset);
        let (x1, y1) = (self.px(a.x + a.w) - inset, self.px(a.y + a.h) - inset);
        let q = (radius * self.scale - inset).max(0.1).min((x1 - x) / 2.0).min((y1 - y) / 2.0);
        if q <= 0.0 { return None }
        let k = q * 0.4477;
        let mut p = PathBuilder::new();
        p.move_to(x + q, y);
        p.line_to(x1 - q, y); p.cubic_to(x1 - k, y, x1, y + k, x1, y + q);
        p.line_to(x1, y1 - q); p.cubic_to(x1, y1 - k, x1 - k, y1, x1 - q, y1);
        p.line_to(x + q, y1); p.cubic_to(x + k, y1, x, y1 - k, x, y1 - q);
        p.line_to(x, y + q); p.cubic_to(x, y + k, x + k, y, x + q, y);
        p.close();
        p.finish()
    }

    pub fn round(&mut self, a: R, radius: f32, c: u32) {
        if let Some(p) = self.rounded(a, radius, 0.0) {
            self.with(|m| m.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None));
        }
    }
    pub fn outline(&mut self, a: R, radius: f32, c: u32) {
        let t = self.scale.floor().max(1.0);
        if let Some(p) = self.rounded(a, radius, t / 2.0) {
            self.with(|m| m.stroke_path(&p, &paint(c), &Stroke { width: t, ..Default::default() }, Transform::identity(), None));
        }
    }
    pub fn dot(&mut self, x: f32, y: f32, radius: f32, c: u32) {
        let s = self.scale;
        if let Some(p) = PathBuilder::from_circle(x * s, y * s, radius * s) {
            self.with(|m| m.fill_path(&p, &paint(c), FillRule::Winding, Transform::identity(), None));
        }
    }
    pub fn polyline(&mut self, pts: &[(f32, f32)], width: f32, c: u32) {
        let mut b = PathBuilder::new();
        for (i, &(x, y)) in pts.iter().enumerate() { if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) } }
        if let Some(p) = b.finish() { self.stroke(&p, width, c, Transform::from_scale(self.scale, self.scale)) }
    }
    pub fn polygon(&mut self, pts: &[(f32, f32)], c: u32) {
        let mut b = PathBuilder::new();
        for (i, &(x, y)) in pts.iter().enumerate() { if i == 0 { b.move_to(x, y) } else { b.line_to(x, y) } }
        b.close();
        let t = Transform::from_scale(self.scale, self.scale);
        if let Some(p) = b.finish() { self.with(|m| m.fill_path(&p, &paint(c), FillRule::Winding, t, None)) }
    }
    fn stroke(&mut self, p: &Path, width: f32, c: u32, t: Transform) {
        let s = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        self.with(|m| m.stroke_path(p, &paint(c), &s, t, None));
    }
    /// Draw a 24-unit icon into a square of `size` at (x, y).
    pub fn icon(&mut self, name: &str, x: f32, y: f32, size: f32, c: u32) {
        let k = size / 24.0 * self.scale;
        let t = Transform::from_row(k, 0.0, 0.0, k, self.px(x), self.px(y));
        for (p, filled) in crate::icons::paths(name) {
            if filled { self.with(|m| m.fill_path(&p, &paint(c), FillRule::Winding, t, None)) }
            else { self.stroke(&p, 1.7, c, t) }
        }
    }

    pub fn font(&mut self, size: f32, bold: bool) -> HFONT {
        let px = (size * self.scale).round() as i32;
        *self.fonts.entry((px, bold)).or_insert_with(|| unsafe {
            let face = wide(if bold { "Segoe UI Semibold" } else { "Segoe UI" });
            CreateFontW(-px, 0, 0, 0, if bold { 600 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET as _, OUT_DEFAULT_PRECIS as _,
                CLIP_DEFAULT_PRECIS as _, CLEARTYPE_QUALITY as _, 0, face.as_ptr())
        })
    }

    /// One line of text, vertically centred, with an ellipsis if it does not fit.
    pub fn text(&mut self, a: R, s: &str, size: f32, bold: bool, c: u32, align: Align) {
        let f = self.font(size, bold);
        let mut rc = RECT { left: self.px(a.x) as i32, top: self.px(a.y - 3.0) as i32, right: self.px(a.x + a.w) as i32, bottom: self.px(a.y + a.h + 3.0) as i32 }; // room for descenders
        let how = match align { Align::Left => DT_LEFT, Align::Center => DT_CENTER, Align::Right => DT_RIGHT };
        let t: Vec<u16> = s.encode_utf16().collect();
        if t.is_empty() { return }
        unsafe {
            SelectObject(self.dc, f);
            SetTextColor(self.dc, (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF);
            DrawTextW(self.dc, t.as_ptr(), t.len() as i32, &mut rc, how | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
        self.text_pending = true;
    }

    pub fn measure(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        let f = self.font(size, bold);
        let t: Vec<u16> = s.encode_utf16().collect();
        let mut z = SIZE { cx: 0, cy: 0 };
        unsafe { SelectObject(self.dc, f); GetTextExtentPoint32W(self.dc, t.as_ptr(), t.len() as i32, &mut z) };
        z.cx as f32 / self.scale
    }

    /// Restrict text drawing; shapes are clipped by their callers.
    pub fn clip_text(&mut self, a: Option<R>) {
        unsafe {
            SelectClipRgn(self.dc, null_mut());
            if let Some(a) = a { IntersectClipRect(self.dc, self.px(a.x) as i32, self.px(a.y) as i32, self.px(a.x + a.w) as i32, self.px(a.y + a.h) as i32); }
        }
    }
}

fn paint(c: u32) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Default::default() };
    p.set_color(rgba(c));
    p
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            for f in self.fonts.values() { DeleteObject(*f); }
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

pub fn blit(dc: HDC, c: &Canvas) { unsafe { BitBlt(dc, 0, 0, c.w, c.h, c.dc, 0, 0, SRCCOPY) }; }
