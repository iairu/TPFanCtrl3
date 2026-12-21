//! A plain pixel buffer, with text drawn from the embedded font so that it looks the same on every system.

use crate::gfx::Align;
use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont, point};
use std::cell::RefCell;
use std::collections::HashMap;

/// Coverage of one glyph, with its offset from the pen position on the baseline.
struct Mask { x: i32, y: i32, w: usize, cover: Vec<u8> }

struct Fonts {
    faces: [FontRef<'static>; 2],
    /// By glyph, size in 1/64 pixels, weight and horizontal position in quarters of a pixel.
    masks: HashMap<(u16, u32, bool, u8), Option<Mask>>,
}

thread_local! {
    static FONTS: RefCell<Fonts> = RefCell::new(Fonts {
        faces: [include_bytes!("../../assets/fonts/Inter-Regular.otf").as_slice(), include_bytes!("../../assets/fonts/Inter-SemiBold.otf")]
            .map(|b| FontRef::try_from_slice(b).expect("embedded font")),
        masks: HashMap::new(),
    });
}

pub struct Surface { w: i32, h: i32, px: Vec<u8>, clip: Option<[i32; 4]> }

fn scale(f: &FontRef, px: f32) -> PxScale {
    // `px` is the size of the em square, as on Windows; ab_glyph counts ascent plus descent.
    PxScale::from(px * f.height_unscaled() / f.units_per_em().unwrap_or(1000.0))
}

/// Glyphs with their pen positions, and the total width.
fn line(f: &FontRef, s: &str, px: f32) -> (Vec<(GlyphId, f32)>, f32) {
    let f = f.as_scaled(scale(f, px));
    let (mut x, mut last, mut out) = (0.0, None, vec![]);
    for c in s.chars() {
        let g = f.glyph_id(c);
        if let Some(l) = last { x += f.kern(l, g) }
        out.push((g, x));
        x += f.h_advance(g);
        last = Some(g);
    }
    (out, x)
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Surface { Surface { w, h, px: vec![0; (w * h * 4) as usize], clip: None } }

    pub fn pixels(&mut self) -> &mut [u8] { &mut self.px }

    pub fn clip(&mut self, a: Option<[i32; 4]>) { self.clip = a }

    pub fn measure(&mut self, s: &str, px: f32, bold: bool) -> f32 { FONTS.with_borrow(|f| line(&f.faces[bold as usize], s, px).1) }

    pub fn text(&mut self, [x0, y0, x1, y1]: [i32; 4], s: &str, px: f32, bold: bool, c: u32, align: Align) {
        FONTS.with_borrow_mut(|Fonts { faces, masks }| {
            let f = &faces[bold as usize];
            let room = (x1 - x0) as f32;
            let (mut glyphs, mut width) = line(f, s, px);
            if width > room {
                let mut t: Vec<char> = s.chars().collect();
                while width > room && t.pop().is_some() {
                    (glyphs, width) = line(f, &format!("{}…", t.iter().collect::<String>().trim_end()), px);
                }
            }
            let sc = scale(f, px);
            let m = f.as_scaled(sc);
            let x = match align { Align::Left => x0 as f32, Align::Center => x0 as f32 + (room - width) / 2.0, Align::Right => x1 as f32 - width };
            let base = ((y0 + y1) as f32 / 2.0 + (m.ascent() + m.descent()) / 2.0).round() as i32;
            let mut b = [x0.max(0), y0.max(0), x1.min(self.w), y1.min(self.h)];
            if let Some(c) = self.clip { b = [b[0].max(c[0]), b[1].max(c[1]), b[2].min(c[2]), b[3].min(c[3])] }
            let rgb = [c, c >> 8, c >> 16].map(|v| v & 255);
            for (g, gx) in glyphs {
                let at = ((x + gx) * 4.0).round() as i32;
                let (pen, sub) = (at.div_euclid(4), at.rem_euclid(4) as u8);
                let mask = masks.entry((g.0, (px * 64.0) as u32, bold, sub)).or_insert_with(|| {
                    let o = f.outline_glyph(g.with_scale_and_position(sc, point(sub as f32 / 4.0, 0.0)))?;
                    let r = o.px_bounds();
                    let w = r.width() as usize;
                    let mut cover = vec![0; w * r.height() as usize];
                    // Slightly stronger than linear coverage: small light text on black looks thin otherwise.
                    o.draw(|x, y, v| if let Some(p) = cover.get_mut(y as usize * w + x as usize) { *p = (v.clamp(0.0, 1.0).powf(0.85) * 255.0) as u8 });
                    Some(Mask { x: r.min.x as i32, y: r.min.y as i32, w, cover })
                });
                let Some(k) = mask else { continue };
                for (i, a) in k.cover.iter().enumerate().filter(|a| *a.1 > 0) {
                    let (x, y) = (pen + k.x + (i % k.w) as i32, base + k.y + (i / k.w) as i32);
                    if x < b[0] || x >= b[2] || y < b[1] || y >= b[3] { continue }
                    let p = ((y * self.w + x) * 4) as usize;
                    for (d, s) in self.px[p..p + 3].iter_mut().zip(rgb) { *d = ((s * *a as u32 + *d as u32 * (255 - *a as u32) + 127) / 255) as u8 }
                }
            }
        })
    }
}
