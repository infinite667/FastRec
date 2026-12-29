//! The logo, drawn at any size.

/// The tile, the letter, and the dot of "recording" as the middle bar of the F.
const TILE: [f32; 3] = [20.0, 17.0, 28.0];
const LETTER: [f32; 3] = [247.0, 245.0, 255.0];
const DOT: [f32; 3] = [143.0, 92.0, 255.0];

/// How far the letter leans, as on something that moves.
const LEAN: f32 = 0.22;

/// What is at a point of the 64-unit square of assets/logo/fastrec-app-icon.svg:
/// `None` outside of the tile.
fn colour_at(x: f32, y: f32) -> Option<[f32; 3]> {
    let (dx, dy) = (((x - 32.0).abs() - 17.0).max(0.0), ((y - 32.0).abs() - 17.0).max(0.0));
    if dx * dx + dy * dy > 15.0 * 15.0 {
        return None;
    }
    // Upright again, a bar is a plain box.
    let u = x + (y - 32.0) * LEAN;
    let within = |left: f32, top: f32, right: f32, bottom: f32| (left..right).contains(&u) && (top..bottom).contains(&y);
    if (x - 37.5).hypot(y - 35.0) < 8.5 {
        return Some(DOT);
    }
    let letter = within(15.0, 12.0, 25.0, 52.0) || within(15.0, 12.0, 51.0, 22.0);
    Some(if letter { LETTER } else { TILE })
}

/// The logo on its dark tile, `size` pixels wide, as RGBA.
pub fn render_icon_rgba(size: u32) -> Vec<u8> {
    let size = size.max(1);
    // Small ones need more looks at each pixel for smooth edges.
    let samples = if size <= 64 { 8 } else { 4 };
    let unit = 64.0 / size as f32;
    let step = unit / samples as f32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for row in 0..size {
        for column in 0..size {
            let (mut sum, mut hits) = ([0.0_f32; 3], 0_u32);
            for i in 0..samples * samples {
                let x = column as f32 * unit + ((i % samples) as f32 + 0.5) * step;
                let y = row as f32 * unit + ((i / samples) as f32 + 0.5) * step;
                if let Some(colour) = colour_at(x, y) {
                    hits += 1;
                    sum.iter_mut().zip(colour).for_each(|(sum, part)| *sum += part);
                }
            }
            let alpha = hits * 255 / (samples * samples);
            rgba.extend(sum.map(|part| (part / hits.max(1) as f32).round() as u8));
            rgba.push(alpha as u8);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbaImage};

    /// The icon of the programs and of Setup.
    const ICON_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon.ico");

    /// The way Windows has always kept small icons: rows from the bottom up,
    /// blue first, and then a mask that no longer counts.
    fn bitmap(size: u32) -> Vec<u8> {
        let header = [40, size, size * 2, 32 << 16 | 1, 0, 0, 0, 0, 0, 0];
        let mut bitmap: Vec<u8> = header.into_iter().flat_map(u32::to_le_bytes).collect();
        for row in render_icon_rgba(size).chunks(size as usize * 4).rev() {
            bitmap.extend(row.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
        }
        bitmap.resize(bitmap.len() + (size.div_ceil(32) * 4 * size) as usize, 0);
        bitmap
    }

    fn png(size: u32) -> Vec<u8> {
        let mut png = std::io::Cursor::new(Vec::new());
        RgbaImage::from_raw(size, size, render_icon_rgba(size)).unwrap().write_to(&mut png, ImageFormat::Png).unwrap();
        png.into_inner()
    }

    fn ico_bytes() -> Vec<u8> {
        let mut pictures = vec![(256, png(256))];
        pictures.extend([64, 48, 40, 32, 24, 20, 16].map(|size| (size, bitmap(size))));
        let mut ico = vec![0, 0, 1, 0];
        ico.extend((pictures.len() as u16).to_le_bytes());
        let mut offset = 6 + 16 * pictures.len() as u32;
        for (size, picture) in &pictures {
            // 256 is written as 0; then one plane of 32 bits per pixel.
            ico.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
            ico.extend((picture.len() as u32).to_le_bytes());
            ico.extend(offset.to_le_bytes());
            offset += picture.len() as u32;
        }
        pictures.iter().for_each(|(_, picture)| ico.extend(picture));
        ico
    }

    // After a change of the logo:
    // cargo test --lib app_icon::tests::write_the_icon_file -- --ignored
    #[test]
    #[ignore = "writes assets/icon.ico"]
    fn write_the_icon_file() {
        std::fs::write(ICON_FILE, ico_bytes()).unwrap();
    }

    #[test]
    fn the_icon_file_is_the_logo() {
        assert!(std::fs::read(ICON_FILE).unwrap() == ico_bytes(), "write it again");
    }

    #[test]
    fn a_small_icon_still_shows_letter_and_dot() {
        let icon = RgbaImage::from_raw(16, 16, render_icon_rgba(16)).unwrap();
        assert_eq!(icon[(0, 0)][3], 0, "round corners");
        let near = |x: u32, y: u32, colour: [f32; 3]| {
            let dot = icon[(x, y)];
            dot[3] == 255 && colour.iter().zip(dot.0).all(|(want, is)| (want - f32::from(is)).abs() < 40.0)
        };
        assert!(near(8, 4, LETTER) && near(9, 8, DOT) && near(9, 13, TILE));
    }

    // cargo test --lib app_icon::tests::write_logo_previews -- --ignored
    #[test]
    #[ignore = "writes PNGs to target"]
    fn write_logo_previews() {
        std::fs::create_dir_all("target").unwrap();
        for (size, path) in [
            (256, "target/logo-preview.png"),
            (32, "target/logo-preview-32.png"),
        ] {
            let rgba = render_icon_rgba(size);
            RgbaImage::from_raw(size, size, rgba)
                .unwrap()
                .save(path)
                .unwrap();
        }
    }
}
