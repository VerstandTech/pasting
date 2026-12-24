use std::io::Cursor;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat};
use pasting_domain::{DomainError, DomainResult};

/// Decodes raw image bytes (TIFF or PNG), normalizes to a crisp 64×64 PNG icon,
/// and computes a vibrant dominant brand accent hex color (`#RRGGBB`).
pub fn process_app_icon_bytes(raw_bytes: &[u8]) -> DomainResult<(Vec<u8>, Option<String>)> {
    let decoded = image::load_from_memory(raw_bytes)
        .map_err(|err| DomainError::Platform(format!("decode app icon image: {err}")))?;

    let resized = decoded.resize_exact(64, 64, FilterType::Lanczos3);
    let accent = extract_dominant_accent(&resized);

    let mut png_out = Vec::new();
    resized
        .write_to(&mut Cursor::new(&mut png_out), ImageFormat::Png)
        .map_err(|err| DomainError::Platform(format!("encode app icon png: {err}")))?;

    Ok((png_out, accent))
}

/// Decodes clipboard image bytes (PNG or TIFF) into normalized PNG bytes + `(width, height)`.
pub fn normalize_clipboard_image(raw_bytes: &[u8]) -> DomainResult<(Vec<u8>, u32, u32)> {
    let decoded = image::load_from_memory(raw_bytes)
        .map_err(|err| DomainError::Platform(format!("decode clipboard image: {err}")))?;
    let width = decoded.width();
    let height = decoded.height();

    let mut png_out = Vec::new();
    decoded
        .write_to(&mut Cursor::new(&mut png_out), ImageFormat::Png)
        .map_err(|err| DomainError::Platform(format!("encode clipboard png: {err}")))?;

    Ok((png_out, width, height))
}

/// Computes a tasteful dominant accent color from an icon by weighting saturated non-neutral pixels.
pub fn extract_dominant_accent(img: &DynamicImage) -> Option<String> {
    let rgba = img.to_rgba8();
    let mut r_acc: f64 = 0.0;
    let mut g_acc: f64 = 0.0;
    let mut b_acc: f64 = 0.0;
    let mut weight_acc: f64 = 0.0;

    for px in rgba.pixels() {
        let [r, g, b, a] = px.0;
        if a < 128 {
            continue;
        }
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let delta = f64::from(max_c - min_c);
        let lightness = (f64::from(max_c) + f64::from(min_c)) / 510.0;

        // Ignore near-gray, near-black, and near-white pixels
        if delta < 28.0 || !(0.14..=0.88).contains(&lightness) {
            continue;
        }

        let weight = (delta / 255.0) * (f64::from(a) / 255.0);
        r_acc += f64::from(r) * weight;
        g_acc += f64::from(g) * weight;
        b_acc += f64::from(b) * weight;
        weight_acc += weight;
    }

    if weight_acc <= 0.0 {
        return None;
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let r = (r_acc / weight_acc).round().clamp(0.0, 255.0) as u8;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let g = (g_acc / weight_acc).round().clamp(0.0, 255.0) as u8;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let b = (b_acc / weight_acc).round().clamp(0.0, 255.0) as u8;

    Some(format!("#{r:02X}{g:02X}{b:02X}"))
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;

    #[test]
    fn extracts_vivid_brand_accent_and_ignores_neutral_borders() {
        let mut img = RgbaImage::from_pixel(16, 16, Rgba([20, 20, 20, 255]));
        for y in 4..12 {
            for x in 4..12 {
                img.put_pixel(x, y, Rgba([99, 102, 241, 255]));
            }
        }
        let accent = extract_dominant_accent(&DynamicImage::ImageRgba8(img));
        assert_eq!(accent.as_deref(), Some("#6366F1"));
    }

    #[test]
    fn processes_icon_to_64x64_png_and_handles_neutral_icons() {
        let mut raw_png = Vec::new();
        let neutral = DynamicImage::ImageRgba8(RgbaImage::from_pixel(32, 32, Rgba([220, 220, 220, 255])));
        neutral
            .write_to(&mut Cursor::new(&mut raw_png), ImageFormat::Png)
            .unwrap();

        let (icon_png, accent) = process_app_icon_bytes(&raw_png).unwrap();
        assert!(accent.is_none());
        let decoded = image::load_from_memory(&icon_png).unwrap();
        assert_eq!(decoded.width(), 64);
        assert_eq!(decoded.height(), 64);

        let (norm_png, w, h) = normalize_clipboard_image(&raw_png).unwrap();
        assert_eq!((w, h), (32, 32));
        assert!(norm_png.len() > 8);
    }
}
