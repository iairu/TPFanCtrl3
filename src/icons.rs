//! Line icons on a 24x24 grid, in a tiny subset of SVG path syntax (M L C Z, absolute),
//! plus `O x y r` for a circle and `F` for three filled fan blades.

use tiny_skia::{Path, PathBuilder};

/// Icons offered for custom profiles.
pub const PROFILE_ICONS: [&str; 14] =
    ["gauge", "moon", "chat", "leaf", "snow", "bolt", "chip", "fan", "sliders", "case", "screen", "game", "flame", "home"];

fn source(name: &str) -> &'static str {
    match name {
        "gauge" => "M4.5 18 C1 12.5 4.6 5 12 5 C19.4 5 23 12.5 19.5 18 M12 15 L16 10 O12 15 1.4",
        "moon" => "M20 14.2 C18.8 14.8 17.4 15.1 16 15.1 C11.6 15.1 8.6 12 8.6 8 C8.6 6.5 9 5.1 9.8 4 C6.2 5 4 8.2 4 12 C4 16.6 7.6 20 12 20 C15.8 20 19 17.8 20 14.2 Z",
        "chat" => "M4 5 L20 5 L20 16 L12 16 L7.5 20 L7.5 16 L4 16 Z M8 9 L16 9 M8 12 L13 12",
        "leaf" => "M6 17.5 C3.5 10 9.5 4.5 20 4 C20.5 14 14.5 20.5 6 17.5 Z M4 20.5 C6.5 15.5 10 12 14 10",
        "snow" => "M12 3 L12 21 M4.2 7.5 L19.8 16.5 M19.8 7.5 L4.2 16.5 M9.5 4.5 L12 7 L14.5 4.5 M9.5 19.5 L12 17 L14.5 19.5",
        "bolt" => "M13.5 3 L5.5 13.5 L11 13.5 L10 21 L18.5 10 L13 10 Z",
        "chip" => "M7 7 L17 7 L17 17 L7 17 Z M10.5 10.5 L13.5 10.5 L13.5 13.5 L10.5 13.5 Z M10 7 L10 3.5 M14 7 L14 3.5 M10 20.5 L10 17 M14 20.5 L14 17 M3.5 10 L7 10 M3.5 14 L7 14 M17 10 L20.5 10 M17 14 L20.5 14",
        "fan" => "F O12 12 1.2",
        "sliders" => "M4 7 L12.5 7 M17.5 7 L20 7 M4 17 L6.5 17 M11.5 17 L20 17 O15 7 2.4 O9 17 2.4",
        "case" => "M4 8 L20 8 L20 19 L4 19 Z M9 8 L9 5 L15 5 L15 8 M4 13 L20 13",
        "screen" => "M3 5 L21 5 L21 16 L3 16 Z M12 16 L12 20 M8 20 L16 20",
        "game" => "M7 7.5 L17 7.5 C21 7.5 22.5 17 19.5 17.5 C17.5 17.8 16.5 15 15 15 L9 15 C7.5 15 6.5 17.8 4.5 17.5 C1.5 17 3 7.5 7 7.5 Z M8.5 9.8 L8.5 12.8 M7 11.3 L10 11.3 O15.8 11.3 0.8",
        "flame" => "M12.5 3 C13 8 18 9.5 18 14.8 C18 18.2 15.3 21 12 21 C8.7 21 6 18.2 6 14.8 C6 12 7.5 10.5 8.3 9 C9 11 9.9 12 11 12 C12.6 9.5 11.3 6 12.5 3 Z",
        "home" => "M4 11.5 L12 4.5 L20 11.5 M6 10 L6 19.5 L18 19.5 L18 10 M10 19.5 L10 14 L14 14 L14 19.5",
        "plus" => "M12 5.5 L12 18.5 M5.5 12 L18.5 12",
        "minus" => "M5.5 12 L18.5 12",
        "min" => "M6 12 L18 12",
        "close" => "M6.5 6.5 L17.5 17.5 M17.5 6.5 L6.5 17.5",
        "thermo" => "M10 13.5 L10 5.5 C10 3 14 3 14 5.5 L14 13.5 C17 15.5 15.8 20.5 12 20.5 C8.2 20.5 7 15.5 10 13.5 Z M12 16.5 L12 9",
        "list" => "M5 7 L19 7 M5 12 L19 12 M5 17 L14 17",
        _ => "M5 5 L19 5 L19 19 L5 19 Z",
    }
}

fn blades(b: &mut PathBuilder) {
    for k in 0..3 {
        let (s, c) = (k as f32 * std::f32::consts::TAU / 3.0).sin_cos();
        let p = |x: f32, y: f32| (12.0 + x * c - y * s, 12.0 + x * s + y * c);
        let cubic = |b: &mut PathBuilder, q: [(f32, f32); 3]| {
            let [a, d, e] = q.map(|(x, y)| p(x, y));
            b.cubic_to(a.0, a.1, d.0, d.1, e.0, e.1);
        };
        let m = p(-1.6, -1.6);
        b.move_to(m.0, m.1);
        cubic(b, [(-5.5, -5.0), (-3.5, -10.0), (1.5, -9.6)]);
        cubic(b, [(5.0, -9.2), (4.5, -5.0), (1.8, -1.4)]);
        b.close();
    }
}

/// Paths of an icon; the flag says whether to fill rather than stroke.
pub fn paths(name: &str) -> Vec<(Path, bool)> {
    let (mut line, mut solid) = (PathBuilder::new(), PathBuilder::new());
    let mut op = ' ';
    let mut n: Vec<f32> = vec![];
    let spaced: String = source(name).chars().flat_map(|c| if c.is_ascii_uppercase() { vec![' ', c, ' '] } else { vec![c] }).collect();
    for t in spaced.split_whitespace() {
        if let Ok(v) = t.parse::<f32>() { n.push(v) } else {
            op = t.chars().next().unwrap();
            n.clear();
        }
        match (op, &n[..]) {
            ('M', &[x, y]) => line.move_to(x, y),
            ('L', &[x, y]) => line.line_to(x, y),
            ('C', &[a, b, c, d, x, y]) => line.cubic_to(a, b, c, d, x, y),
            ('O', &[x, y, q]) => line.push_circle(x, y, q),
            ('Z', _) => line.close(),
            ('F', _) => blades(&mut solid),
            _ => {}
        }
    }
    [(line.finish(), false), (solid.finish(), true)].into_iter().filter_map(|(p, f)| Some((p?, f))).collect()
}
