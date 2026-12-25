//! The app icon, drawn from distance functions at any size. `build.rs` uses
//! this same file for the .exe icon, so the repository holds no bitmaps.

/// RGBA pixels, top row first. `badge` shows a count (up to 9) in the corner.
pub fn icon_rgba(size: u32, badge: u32, dim: bool) -> Vec<u8> {
    let s = size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let round_box = |x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32| {
        let dx = (x - cx).abs() - (hw - r);
        let dy = (y - cy).abs() - (hh - r);
        dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
    };
    let cover = |d: f32| (0.5 - d * s).clamp(0.0, 1.0);
    for py in 0..size {
        for px in 0..size {
            let (x, y) = ((px as f32 + 0.5) / s, (py as f32 + 0.5) / s);
            let mut c = [0f32; 4];
            let mut over = |rgb: [f32; 3], a: f32| {
                for i in 0..3 {
                    c[i] = rgb[i] * a + c[i] * (1.0 - a);
                }
                c[3] = a + c[3] * (1.0 - a);
            };
            // A speech bubble: rounded box plus a tail.
            let body = round_box(x, y, 0.5, 0.455, 0.46, 0.385, 0.2);
            let tail = if y > 0.6 && y < 0.97 {
                let k = (y - 0.6) / 0.37;
                (0.2 - x).max(x - (0.54 - 0.32 * k)) * 0.8
            } else {
                1.0
            };
            let top = if dim { [150.0, 146.0, 158.0] } else { [255.0, 176.0, 104.0] };
            let bot = if dim { [112.0, 108.0, 120.0] } else { [240.0, 104.0, 92.0] };
            let grad = [0, 1, 2].map(|i| top[i] + (bot[i] - top[i]) * y);
            over(grad, cover(body.min(tail)));
            // Two rising bars and a lightning-fast stroke: messages and sales.
            let ink = [36.0, 22.0, 40.0];
            for (cx, hh) in [(0.3, 0.09), (0.5, 0.15), (0.7, 0.21)] {
                over(ink, cover(round_box(x, y, cx, 0.66 - hh, 0.062, hh, 0.062)));
            }
            if badge > 0 {
                let d = (x - 0.7).hypot(y - 0.7) - 0.3;
                over([20.0, 16.0, 26.0], cover(d - 0.05));
                over([232.0, 48.0, 72.0], cover(d));
                const DIGITS: [u16; 10] = [
                    0b111_101_101_101_111,
                    0b010_110_010_010_111,
                    0b111_001_111_100_111,
                    0b111_001_111_001_111,
                    0b101_101_111_001_001,
                    0b111_100_111_001_111,
                    0b111_100_111_101_111,
                    0b111_001_010_010_010,
                    0b111_101_111_101_111,
                    0b111_101_111_001_111,
                ];
                let (gx, gy) = ((x - 0.7) / 0.095 + 1.5, (y - 0.7) / 0.08 + 2.5);
                if (0.0..3.0).contains(&gx) && (0.0..5.0).contains(&gy) {
                    let bit = 14 - (gy as u16 * 3 + gx as u16);
                    if DIGITS[badge.min(9) as usize] >> bit & 1 == 1 {
                        over([255.0; 3], 1.0);
                    }
                }
            }
            // `c` is premultiplied; icons want straight alpha.
            let a = c[3].max(1e-4);
            out.extend([c[0] / a, c[1] / a, c[2] / a].map(|v| v.round().clamp(0.0, 255.0) as u8));
            out.push((c[3] * 255.0).round() as u8);
        }
    }
    out
}
