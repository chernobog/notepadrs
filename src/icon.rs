//! Procedural multi-resolution RGBA, PNG, ICO, and ICNS application icon generator for NotepadRS.

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;

/// Generates a crisp 64×64 RGBA window icon featuring an emerald rounded document badge,
/// folded top-right corner, bright code lines, and Rust-amber caret.
pub fn app_icon() -> egui::IconData {
    const SIZE: u32 = 64;
    egui::IconData {
        rgba: render_icon_rgba(SIZE),
        width: SIZE,
        height: SIZE,
    }
}

/// Renders the NotepadRS document icon at any square resolution using 2×2 supersampled SDF
/// evaluation for smooth anti-aliased edges from 16×16 up to 512×512.
pub fn render_icon_rgba(size: u32) -> Vec<u8> {
    let size_usize = size as usize;
    let mut rgba = vec![0u8; size_usize * size_usize * 4];
    let scale = 64.0 / (size.max(1) as f32);

    for y in 0..size_usize {
        for x in 0..size_usize {
            let mut r_acc = 0.0f32;
            let mut g_acc = 0.0f32;
            let mut b_acc = 0.0f32;
            let mut a_acc = 0.0f32;

            // 2×2 supersampling grid inside each pixel
            for sy in [0.25f32, 0.75f32] {
                for sx in [0.25f32, 0.75f32] {
                    let fx = (x as f32 + sx) * scale;
                    let fy = (y as f32 + sy) * scale;
                    let (r, g, b, a) = sample_icon_sdf(fx, fy);
                    let af = a as f32 / 255.0;
                    r_acc += (r as f32) * af;
                    g_acc += (g as f32) * af;
                    b_acc += (b as f32) * af;
                    a_acc += af;
                }
            }

            let idx = (y * size_usize + x) * 4;
            if a_acc > 0.001 {
                rgba[idx] = (r_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (g_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (b_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = ((a_acc * 0.25) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    rgba
}

fn sample_icon_sdf(fx: f32, fy: f32) -> (u8, u8, u8, u8) {
    // Outer rounded document silhouette (x in [7, 57], y in [4, 60], corner radius 7)
    // with top-right 14px diagonal fold cut.
    let dist = rounded_rect_sdf(fx, fy, 7.0, 4.0, 57.0, 60.0, 7.0);
    let in_rect = dist <= 0.0;
    let in_fold_cut = (fx - 43.0) + (4.0 - fy) > 0.0 && fx > 43.0 && fy < 18.0;

    if !in_rect || in_fold_cut {
        return (0, 0, 0, 0);
    }

    // Diagonal folded flap triangle in top-right corner
    let is_fold_flap = fx >= 43.0 && fy <= 18.0 && (fx - 43.0) <= (fy - 4.0);
    if is_fold_flap {
        return (148, 224, 174, 255);
    }

    // Smooth emerald-to-forest vertical gradient
    let t = ((fy - 4.0) / 56.0).clamp(0.0, 1.0);
    let mut r = lerp_u8(46, 26, t);
    let mut g = lerp_u8(168, 114, t);
    let mut b = lerp_u8(102, 74, t);

    // Subtle dark border on outer 2px edge
    if dist > -2.0 {
        r = r.saturating_sub(14);
        g = g.saturating_sub(18);
        b = b.saturating_sub(14);
    }

    // Crisp white/mint code lines representing a fast editor
    let is_line_1 = (24.0..=28.0).contains(&fy) && (15.0..=39.0).contains(&fx);
    let is_line_2 = (34.0..=38.0).contains(&fy) && (15.0..=48.0).contains(&fx);
    let is_line_3 = (44.0..=48.0).contains(&fy) && (15.0..=34.0).contains(&fx);
    // Rust-inspired warm amber accent caret on line 3
    let is_caret = (43.0..=49.0).contains(&fy) && (37.0..=41.0).contains(&fx);

    if is_caret {
        (246, 178, 66, 255)
    } else if is_line_1 || is_line_2 || is_line_3 {
        (240, 248, 244, 255)
    } else {
        (r, g, b, 255)
    }
}

/// Encodes an RGBA8 image buffer as a valid compressed PNG.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "Image dimensions overflow".to_owned())?;
    if rgba.len() != expected {
        return Err(format!(
            "RGBA buffer size mismatch: expected {expected}, got {}",
            rgba.len()
        ));
    }

    let mut out = Vec::with_capacity(1024);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // color type: RGBA
    ihdr.push(0); // compression: deflate
    ihdr.push(0); // filter: adaptive
    ihdr.push(0); // interlace: none
    write_png_chunk(&mut out, *b"IHDR", &ihdr);

    let row_bytes = (width as usize) * 4;
    let mut raw_scanlines = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for row in rgba.chunks_exact(row_bytes) {
        raw_scanlines.push(0u8); // filter type 0 (None)
        raw_scanlines.extend_from_slice(row);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(&raw_scanlines)
        .map_err(|e| format!("PNG zlib compression failed: {e}"))?;
    let compressed = encoder
        .finish()
        .map_err(|e| format!("PNG zlib finish failed: {e}"))?;
    write_png_chunk(&mut out, *b"IDAT", &compressed);
    write_png_chunk(&mut out, *b"IEND", &[]);

    Ok(out)
}

/// Encodes a multi-resolution Windows `.ico` file using PNG-in-ICO frames.
pub fn encode_ico(sizes: &[u32]) -> Result<Vec<u8>, String> {
    if sizes.is_empty() || sizes.len() > u16::MAX as usize {
        return Err("ICO requires between 1 and 65535 icon sizes".to_owned());
    }

    let mut pngs: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for &size in sizes {
        if size == 0 || size > 256 {
            return Err(format!("Unsupported ICO size {size} (must be 1..=256)"));
        }
        let rgba = render_icon_rgba(size);
        let png = encode_png_rgba(size, size, &rgba)?;
        pngs.push((size, png));
    }

    let mut out = Vec::new();
    // ICONDIR header
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = ICO
    out.extend_from_slice(&(pngs.len() as u16).to_le_bytes());

    let mut offset = 6u32 + (pngs.len() as u32) * 16;
    for (size, png) in &pngs {
        let dim_byte = if *size == 256 { 0u8 } else { *size as u8 };
        out.push(dim_byte); // width
        out.push(dim_byte); // height
        out.push(0); // palette color count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // color planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset
            .checked_add(png.len() as u32)
            .ok_or_else(|| "ICO byte offset overflow".to_owned())?;
    }

    for (_, png) in pngs {
        out.extend_from_slice(&png);
    }
    Ok(out)
}

/// Encodes a multi-resolution Apple `.icns` file using PNG chunks (`ic07`=128, `ic08`=256, `ic09`=512).
pub fn encode_icns() -> Result<Vec<u8>, String> {
    let entries: [([u8; 4], u32); 3] = [(*b"ic07", 128), (*b"ic08", 256), (*b"ic09", 512)];
    let mut chunks: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(entries.len());
    let mut total_len: u32 = 8;

    for (ostype, size) in entries {
        let rgba = render_icon_rgba(size);
        let png = encode_png_rgba(size, size, &rgba)?;
        let chunk_len = 8u32
            .checked_add(png.len() as u32)
            .ok_or_else(|| "ICNS chunk size overflow".to_owned())?;
        total_len = total_len
            .checked_add(chunk_len)
            .ok_or_else(|| "ICNS total size overflow".to_owned())?;
        chunks.push((ostype, png));
    }

    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&total_len.to_be_bytes());
    for (ostype, png) in chunks {
        out.extend_from_slice(&ostype);
        out.extend_from_slice(&((8 + png.len()) as u32).to_be_bytes());
        out.extend_from_slice(&png);
    }

    Ok(out)
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&chunk_type);
    out.extend_from_slice(data);
    let crc = crc32_two(&chunk_type, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32_two(a: &[u8], b: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in a.iter().chain(b.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn rounded_rect_sdf(px: f32, py: f32, left: f32, top: f32, right: f32, bottom: f32, r: f32) -> f32 {
    let cx = (left + right) * 0.5;
    let cy = (top + bottom) * 0.5;
    let hx = (right - left) * 0.5 - r;
    let hy = (bottom - top) * 0.5 - r;
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    outside + inside - r
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_64x64_rgba_icon() {
        let icon = app_icon();
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert!(icon.rgba.iter().any(|&b| b > 0));
    }

    #[test]
    fn encodes_valid_png_ico_and_icns_headers() {
        let rgba = render_icon_rgba(32);
        let png = encode_png_rgba(32, 32, &rgba).unwrap();
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        assert_eq!(&png[12..16], b"IHDR");

        let ico = encode_ico(&[16, 32, 48, 256]).unwrap();
        assert_eq!(&ico[..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 4);

        let icns = encode_icns().unwrap();
        assert_eq!(&icns[..4], b"icns");
        let declared_len = u32::from_be_bytes([icns[4], icns[5], icns[6], icns[7]]) as usize;
        assert_eq!(declared_len, icns.len());
        assert_eq!(&icns[8..12], b"ic07");
    }
}
