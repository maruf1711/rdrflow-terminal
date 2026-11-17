//! rdrflow terminal brand constants and the window icon.

pub const APP_NAME: &str = "rdrflow terminal";

/// The app icon (brand book: the mark in `on-accent` on an `accent` fill), drawn in code from
/// the mark's 64-unit geometry.
pub fn window_icon() -> egui::IconData {
    const N: usize = 128;
    let accent = [0x22u8, 0xC3, 0xE6];
    let ink = [0x0Au8, 0x0E, 0x13];
    let bars: [(f32, f32, f32); 7] = [(4.0, 22.0, 10.0), (12.0, 14.0, 18.0), (20.0, 20.0, 12.0), (28.0, 34.0, 8.0), (36.0, 34.0, 16.0), (44.0, 34.0, 10.0), (52.0, 12.0, 20.0)];
    // the mark takes the middle 70% of the tile
    let k = N as f32 * 0.70 / 64.0;
    let off = N as f32 * 0.15 + 1.5 * k;
    let radius = N as f32 * 0.22;
    let mut rgba = vec![0u8; N * N * 4];
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // rounded-square tile
            let cx = fx.clamp(radius, N as f32 - radius);
            let cy = fy.clamp(radius, N as f32 - radius);
            let inside = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() <= radius;
            if !inside {
                continue;
            }
            let on_bar = bars.iter().any(|(bx, by, bh)| fx >= off + bx * k && fx < off + (bx + 5.0) * k && fy >= off + by * k - 1.5 * k && fy < off + (by + bh) * k - 1.5 * k);
            let c = if on_bar { ink } else { accent };
            let i = (y * N + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    egui::IconData { width: N as u32, height: N as u32, rgba }
}
