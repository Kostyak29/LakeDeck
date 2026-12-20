use crate::hardware::protocol::{OLED_FRAME_BYTES, OLED_HEIGHT, OLED_PAGES, OLED_WIDTH};
use crate::state::models::{CropMode, DitherAlgorithm, ImageAdjustments};
use image::imageops::FilterType;
use image::{Rgba, RgbaImage};

#[inline]
pub fn set_oled_pixel(buf: &mut [u8; OLED_FRAME_BYTES], x: usize, y: usize, on: bool) {
    if x >= OLED_WIDTH || y >= OLED_HEIGHT {
        return;
    }
    let idx = (y / 8) * OLED_WIDTH + x;
    let mask = 1u8 << (y % 8);
    if on {
        buf[idx] |= mask;
    } else {
        buf[idx] &= !mask;
    }
}

#[inline]
pub fn get_oled_pixel(buf: &[u8; OLED_FRAME_BYTES], x: usize, y: usize) -> bool {
    if x >= OLED_WIDTH || y >= OLED_HEIGHT {
        return false;
    }
    let idx = (y / 8) * OLED_WIDTH + x;
    (buf[idx] & (1u8 << (y % 8))) != 0
}

pub fn fit_image(src: &RgbaImage, dst_w: u32, dst_h: u32, crop: &CropMode, bg: Rgba<u8>) -> RgbaImage {
    let mut canvas = RgbaImage::from_pixel(dst_w, dst_h, bg);
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 {
        return canvas;
    }

    match crop {
        CropMode::Stretch => {
            image::imageops::resize(src, dst_w, dst_h, FilterType::Lanczos3)
        }
        CropMode::Contain => {
            let scale = (dst_w as f32 / sw as f32).min(dst_h as f32 / sh as f32);
            let nw = (sw as f32 * scale).round().max(1.0) as u32;
            let nh = (sh as f32 * scale).round().max(1.0) as u32;
            let resized = image::imageops::resize(src, nw, nh, FilterType::Lanczos3);
            let ox = (dst_w as i64 - nw as i64) / 2;
            let oy = (dst_h as i64 - nh as i64) / 2;
            image::imageops::overlay(&mut canvas, &resized, ox, oy);
            canvas
        }
        CropMode::Cover => {
            let scale = (dst_w as f32 / sw as f32).max(dst_h as f32 / sh as f32);
            let nw = (sw as f32 * scale).round().max(1.0) as u32;
            let nh = (sh as f32 * scale).round().max(1.0) as u32;
            let resized = image::imageops::resize(src, nw, nh, FilterType::Lanczos3);
            let cx = nw.saturating_sub(dst_w) / 2;
            let cy = nh.saturating_sub(dst_h) / 2;
            image::imageops::crop_imm(&resized, cx, cy, dst_w.min(nw), dst_h.min(nh)).to_image()
        }
    }
}

pub fn apply_adjustments_to_luma(img: &RgbaImage, adj: &ImageAdjustments) -> Vec<f32> {
    let (w, h) = img.dimensions();
    let total = (w * h) as usize;
    let mut gray = Vec::with_capacity(total);
    let b = adj.brightness as f32 * 2.55;
    let c_val = adj.contrast.clamp(-99, 100) as f32 * 2.55;
    let factor = (259.0 * (c_val + 255.0)) / (255.0 * (259.0 - c_val));

    for px in img.pixels() {
        let a = px[3] as f32 / 255.0;
        let luma = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32) * a;
        let adjusted = factor * (luma + b - 128.0) + 128.0;
        let clamped = adjusted.clamp(0.0, 255.0);
        gray.push(if adj.invert { 255.0 - clamped } else { clamped });
    }
    gray
}

pub fn rotate_image_deg(img: &RgbaImage, rotation_deg: u16) -> std::borrow::Cow<'_, RgbaImage> {
    match (rotation_deg / 90) % 4 {
        1 => std::borrow::Cow::Owned(image::imageops::rotate90(img)),
        2 => std::borrow::Cow::Owned(image::imageops::rotate180(img)),
        3 => std::borrow::Cow::Owned(image::imageops::rotate270(img)),
        _ => std::borrow::Cow::Borrowed(img),
    }
}

pub const OLED_YELLOW_HEIGHT: usize = 16;

pub fn rgba_to_1bit_oled(img: &RgbaImage, adj: &ImageAdjustments) -> [u8; OLED_FRAME_BYTES] {
    let offset_y = if adj.blue_zone_only { OLED_YELLOW_HEIGHT } else { 0 };
    let target_h = OLED_HEIGHT - offset_y;
    let rotated = rotate_image_deg(img, adj.rotation);
    let fitted = fit_image(
        &rotated,
        OLED_WIDTH as u32,
        target_h as u32,
        &adj.crop_mode,
        Rgba([0, 0, 0, 255]),
    );
    let mut gray = apply_adjustments_to_luma(&fitted, adj);
    let thr = adj.threshold as f32;
    let mut out = [0u8; OLED_FRAME_BYTES];

    match adj.dither {
        DitherAlgorithm::None | DitherAlgorithm::Threshold => {
            for y in 0..target_h {
                for x in 0..OLED_WIDTH {
                    let on = gray[y * OLED_WIDTH + x] >= thr;
                    set_oled_pixel(&mut out, x, y + offset_y, on);
                }
            }
        }
        DitherAlgorithm::FloydSteinberg => {
            for y in 0..target_h {
                for x in 0..OLED_WIDTH {
                    let idx = y * OLED_WIDTH + x;
                    let old_p = gray[idx];
                    let new_p = if old_p >= thr { 255.0 } else { 0.0 };
                    set_oled_pixel(&mut out, x, y + offset_y, new_p > 127.0);
                    let err = old_p - new_p;
                    if x + 1 < OLED_WIDTH {
                        gray[idx + 1] += err * 7.0 / 16.0;
                    }
                    if y + 1 < target_h {
                        if x > 0 {
                            gray[idx + OLED_WIDTH - 1] += err * 3.0 / 16.0;
                        }
                        gray[idx + OLED_WIDTH] += err * 5.0 / 16.0;
                        if x + 1 < OLED_WIDTH {
                            gray[idx + OLED_WIDTH + 1] += err * 1.0 / 16.0;
                        }
                    }
                }
            }
        }
        DitherAlgorithm::Atkinson => {
            for y in 0..target_h {
                for x in 0..OLED_WIDTH {
                    let idx = y * OLED_WIDTH + x;
                    let old_p = gray[idx];
                    let new_p = if old_p >= thr { 255.0 } else { 0.0 };
                    set_oled_pixel(&mut out, x, y + offset_y, new_p > 127.0);
                    let err = (old_p - new_p) / 8.0;
                    if x + 1 < OLED_WIDTH {
                        gray[idx + 1] += err;
                    }
                    if x + 2 < OLED_WIDTH {
                        gray[idx + 2] += err;
                    }
                    if y + 1 < target_h {
                        if x > 0 {
                            gray[idx + OLED_WIDTH - 1] += err;
                        }
                        gray[idx + OLED_WIDTH] += err;
                        if x + 1 < OLED_WIDTH {
                            gray[idx + OLED_WIDTH + 1] += err;
                        }
                    }
                    if y + 2 < target_h {
                        gray[idx + OLED_WIDTH * 2] += err;
                    }
                }
            }
        }
    }
    out
}

/// Returns (dirty_page_mask, concatenated_128B_pages)
pub fn diff_oled_pages(prev: &[u8; OLED_FRAME_BYTES], next: &[u8; OLED_FRAME_BYTES]) -> (u8, Vec<u8>) {
    let mut mask = 0u8;
    let mut data = Vec::new();
    for p in 0..OLED_PAGES {
        let s = p * OLED_WIDTH;
        let e = s + OLED_WIDTH;
        if prev[s..e] != next[s..e] {
            mask |= 1 << p;
            data.extend_from_slice(&next[s..e]);
        }
    }
    (mask, data)
}

/// Encodes 128x64 1-bit SSD1315 framebuffer into a 1086-byte Windows 1-bit BMP for CircuitPython
pub fn encode_bmp_1bit(buf: &[u8; OLED_FRAME_BYTES]) -> Vec<u8> {
    let row_bytes = OLED_WIDTH / 8; // 16 bytes (already 4-byte aligned)
    let pixel_data_size = row_bytes * OLED_HEIGHT; // 1024
    let file_size = 62 + pixel_data_size; // 1086
    let mut out = vec![0u8; file_size];
    // File header
    out[0] = b'B';
    out[1] = b'M';
    out[2..6].copy_from_slice(&(file_size as u32).to_le_bytes());
    out[10..14].copy_from_slice(&62u32.to_le_bytes());
    // BITMAPINFOHEADER (40B)
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&(OLED_WIDTH as i32).to_le_bytes());
    out[22..26].copy_from_slice(&(OLED_HEIGHT as i32).to_le_bytes()); // bottom-up
    out[26..28].copy_from_slice(&1u16.to_le_bytes()); // planes
    out[28..30].copy_from_slice(&1u16.to_le_bytes()); // 1 bpp
    out[34..38].copy_from_slice(&(pixel_data_size as u32).to_le_bytes());
    out[46..50].copy_from_slice(&2u32.to_le_bytes()); // colors used
    // Palette: 0=black, 1=white
    out[54..58].copy_from_slice(&0x0000_0000u32.to_le_bytes());
    out[58..62].copy_from_slice(&0x00FF_FFFFu32.to_le_bytes());

    for y in 0..OLED_HEIGHT {
        let src_y = OLED_HEIGHT - 1 - y;
        for bx in 0..row_bytes {
            let mut byte = 0u8;
            for bit in 0..8 {
                if get_oled_pixel(buf, bx * 8 + bit, src_y) {
                    byte |= 1 << (7 - bit);
                }
            }
            out[62 + y * row_bytes + bx] = byte;
        }
    }
    out
}

pub fn rgba_apply_preview_dither(img: &RgbaImage, adj: &ImageAdjustments) -> RgbaImage {
    if adj.dither == DitherAlgorithm::None && !adj.invert && adj.brightness == 0 && adj.contrast == 0 {
        return img.clone();
    }
    let oled = rgba_to_1bit_oled(img, adj);
    let mut out = RgbaImage::new(OLED_WIDTH as u32, OLED_HEIGHT as u32);
    for y in 0..OLED_HEIGHT {
        let color = if y < 16 {
            Rgba([255, 216, 77, 255])
        } else {
            Rgba([79, 212, 255, 255])
        };
        for x in 0..OLED_WIDTH {
            out.put_pixel(
                x as u32,
                y as u32,
                if get_oled_pixel(&oled, x, y) {
                    color
                } else {
                    Rgba([6, 7, 12, 255])
                },
            );
        }
    }
    out
}
