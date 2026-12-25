//! Procedural 64×64 RGBA application icon for NotepadRS (zero binary assets or extra crates).

/// Generates a crisp 64×64 RGBA window icon featuring an emerald rounded document badge,
/// folded top-right corner, and bright code lines + accent bar.
pub fn app_icon() -> egui::IconData {
    const SIZE: usize = 64;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let idx = (y * SIZE + x) * 4;

            // Outer rounded document silhouette (x in [7, 57], y in [4, 60], corner radius 7)
            // with top-right 14px diagonal fold cut.
            let in_rect = rounded_rect_sdf(fx, fy, 7.0, 4.0, 57.0, 60.0, 7.0) <= 0.0;
            let in_fold_cut = (fx - 43.0) + (4.0 - fy) > 0.0 && fx > 43.0 && fy < 18.0;

            if !in_rect || in_fold_cut {
                continue;
            }

            // Diagonal folded flap triangle in top-right corner
            let is_fold_flap = fx >= 43.0 && fy <= 18.0 && (fx - 43.0) <= (fy - 4.0);

            let (r, g, b, a) = if is_fold_flap {
                (148, 224, 174, 255)
            } else {
                // Smooth emerald-to-forest vertical gradient
                let t = ((fy - 4.0) / 56.0).clamp(0.0, 1.0);
                let mut r = lerp_u8(46, 26, t);
                let mut g = lerp_u8(168, 114, t);
                let mut b = lerp_u8(102, 74, t);

                // Subtle dark border on outer 2px edge
                let dist = rounded_rect_sdf(fx, fy, 7.0, 4.0, 57.0, 60.0, 7.0);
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
            };

            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = a;
        }
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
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
}
