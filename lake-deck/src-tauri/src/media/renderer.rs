use crate::hardware::protocol::{OLED_FRAME_BYTES, OLED_HEIGHT, OLED_WIDTH};
use crate::media::dither::{fit_image, rgba_to_1bit_oled, set_oled_pixel};
use crate::media::fonts::{jersey_15, press_start_2p, resolve_font};
use crate::state::models::{CropMode, DitherAlgorithm, ImageAdjustments, TextAlignVertical, VisualConfig};
use ab_glyph::{Font, PxScale, ScaleFont};
use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use gif::{ColorOutput, DecodeOptions};
use image::{Rgba, RgbaImage};
use imageproc::drawing::{draw_filled_rect_mut, draw_hollow_rect_mut, draw_text_mut};
use imageproc::rect::Rect;
use std::fs;
use std::io::Cursor;
use std::path::Path;

pub const KEY_TILE_SIZE: u32 = 144;

#[derive(Debug, Clone)]
pub struct DecodedFrame {
    pub rgba: RgbaImage,
    pub delay_ms: u32,
}

pub fn parse_hex_color(hex: &str, fallback: Rgba<u8>) -> Rgba<u8> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok();
        let g = u8::from_str_radix(&s[2..4], 16).ok();
        let b = u8::from_str_radix(&s[4..6], 16).ok();
        if let (Some(r), Some(g), Some(b)) = (r, g, b) {
            return Rgba([r, g, b, 255]);
        }
    }
    fallback
}

/// Load PNG/JPG/WebP/BMP/SVG or data: URI into an RgbaImage.
pub fn load_static_image(source: &str, target_w: u32, target_h: u32) -> Result<RgbaImage> {
    if let Some(rest) = source.strip_prefix("data:") {
        let (meta, data) = rest
            .split_once(',')
            .ok_or_else(|| anyhow!("Invalid data URI"))?;
        let bytes = if meta.contains(";base64") {
            B64.decode(data.trim())?
        } else {
            data.as_bytes().to_vec()
        };
        if meta.contains("svg") {
            return rasterize_svg(&bytes, target_w, target_h);
        }
        return Ok(image::load_from_memory(&bytes)?.to_rgba8());
    }

    let path = Path::new(source);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = fs::read(path)?;
    if ext == "svg" {
        return rasterize_svg(&bytes, target_w, target_h);
    }
    Ok(image::load_from_memory(&bytes)?.to_rgba8())
}

pub fn rasterize_svg(svg_bytes: &[u8], w: u32, h: u32) -> Result<RgbaImage> {
    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg_bytes, &opts)
        .map_err(|e| anyhow!("SVG parse error: {e}"))?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1))
        .ok_or_else(|| anyhow!("Failed to allocate SVG pixmap"))?;
    let size = tree.size();
    let sx = w as f32 / size.width().max(1.0);
    let sy = h as f32 / size.height().max(1.0);
    let s = sx.min(sy);
    let tx = (w as f32 - size.width() * s) / 2.0;
    let ty = (h as f32 - size.height() * s) / 2.0;
    let transform = resvg::tiny_skia::Transform::from_scale(s, s).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let raw = pixmap.take();
    RgbaImage::from_raw(w.max(1), h.max(1), raw).ok_or_else(|| anyhow!("Invalid SVG buffer"))
}

pub fn is_gif_source(source: &str) -> bool {
    if source.starts_with("data:image/gif") {
        return true;
    }
    Path::new(source)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
}

/// Decode animated GIF with proper canvas compositing across frames.
pub fn decode_gif_frames(source: &str) -> Result<Vec<DecodedFrame>> {
    let bytes = if let Some(rest) = source.strip_prefix("data:") {
        let (_, data) = rest.split_once(',').ok_or_else(|| anyhow!("Bad GIF URI"))?;
        B64.decode(data.trim())?
    } else {
        fs::read(source)?
    };

    let mut opts = DecodeOptions::new();
    opts.set_color_output(ColorOutput::RGBA);
    let mut decoder = opts.read_info(Cursor::new(bytes))?;
    let cw = decoder.width() as u32;
    let ch = decoder.height() as u32;
    if cw == 0 || ch == 0 {
        return Err(anyhow!("GIF has zero dimensions"));
    }

    let mut canvas = RgbaImage::from_pixel(cw, ch, Rgba([0, 0, 0, 0]));
    let mut frames = Vec::new();
    while let Some(frame) = decoder.read_next_frame()? {
        let delay_ms = (frame.delay as u32 * 10).max(33);
        let dispose = frame.dispose;
        let prev = if dispose == gif::DisposalMethod::Previous {
            Some(canvas.clone())
        } else {
            None
        };

        let left = frame.left as u32;
        let top = frame.top as u32;
        let fw = frame.width as u32;
        let fh = frame.height as u32;
        for fy in 0..fh {
            for fx in 0..fw {
                let idx = ((fy * fw + fx) * 4) as usize;
                if idx + 3 < frame.buffer.len() {
                    let px = Rgba([
                        frame.buffer[idx],
                        frame.buffer[idx + 1],
                        frame.buffer[idx + 2],
                        frame.buffer[idx + 3],
                    ]);
                    if px[3] > 0 && left + fx < cw && top + fy < ch {
                        canvas.put_pixel(left + fx, top + fy, px);
                    }
                }
            }
        }
        frames.push(DecodedFrame {
            rgba: canvas.clone(),
            delay_ms,
        });

        match dispose {
            gif::DisposalMethod::Background => {
                for fy in 0..fh {
                    for fx in 0..fw {
                        if left + fx < cw && top + fy < ch {
                            canvas.put_pixel(left + fx, top + fy, Rgba([0, 0, 0, 0]));
                        }
                    }
                }
            }
            gif::DisposalMethod::Previous => {
                if let Some(p) = prev {
                    canvas = p;
                }
            }
            _ => {}
        }
        // Cap runaway huge GIFs in memory
        if frames.len() >= 180 {
            break;
        }
    }

    if frames.is_empty() {
        return Err(anyhow!("GIF contains no frames"));
    }
    Ok(frames)
}

fn measure_text_width(font: &impl Font, scale: PxScale, text: &str) -> i32 {
    let scaled = font.as_scaled(scale);
    let mut w = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            w += scaled.kern(p, gid);
        }
        w += scaled.h_advance(gid);
        prev = Some(gid);
    }
    w.round() as i32
}

pub fn draw_text_with_outline(
    img: &mut RgbaImage,
    text: &str,
    font: &impl Font,
    scale: PxScale,
    pos: (i32, i32),
    color: Rgba<u8>,
    stroke: Rgba<u8>,
) {
    let (x, y) = pos;
    for dy in -1..=1 {
        for dx in -1..=1 {
            if dx != 0 || dy != 0 {
                draw_text_mut(img, stroke, x + dx, y + dy, scale, font, text);
            }
        }
    }
    draw_text_mut(img, color, x, y, scale, font, text);
}

pub fn render_key_tile(
    visual: &VisualConfig,
    wallpaper_slice: Option<&RgbaImage>,
    media_override: Option<&RgbaImage>,
) -> RgbaImage {
    let bg = parse_hex_color(&visual.bg_color, Rgba([32, 29, 49, 255]));
    let mut canvas = RgbaImage::from_pixel(KEY_TILE_SIZE, KEY_TILE_SIZE, bg);

    if let Some(wp) = wallpaper_slice {
        let fitted = fit_image(wp, KEY_TILE_SIZE, KEY_TILE_SIZE, &CropMode::Cover, bg);
        image::imageops::overlay(&mut canvas, &fitted, 0, 0);
    }

    if let Some(img) = media_override {
        let fitted = fit_image(
            img,
            KEY_TILE_SIZE,
            KEY_TILE_SIZE,
            &visual.adjustments.crop_mode,
            Rgba([0, 0, 0, 0]),
        );
        image::imageops::overlay(&mut canvas, &fitted, 0, 0);
    } else if let Some(ref src) = visual.image_path {
        if !src.is_empty() {
            let loaded = if is_gif_source(src) {
                decode_gif_frames(src).ok().and_then(|mut f| f.drain(..1).next().map(|d| d.rgba))
            } else {
                load_static_image(src, KEY_TILE_SIZE, KEY_TILE_SIZE).ok()
            };
            if let Some(img) = loaded {
                let fitted = fit_image(
                    &img,
                    KEY_TILE_SIZE,
                    KEY_TILE_SIZE,
                    &visual.adjustments.crop_mode,
                    Rgba([0, 0, 0, 0]),
                );
                image::imageops::overlay(&mut canvas, &fitted, 0, 0);
            }
        }
    }

    if visual.show_title && !visual.title.trim().is_empty() {
        let font = resolve_font(&visual.font);
        let size = visual.font_size.clamp(10, 48) as f32;
        let scale = PxScale::from(size);
        let txt_color = parse_hex_color(&visual.text_color, Rgba([255, 255, 255, 255]));
        let stroke_color = parse_hex_color(&visual.stroke_color, Rgba([13, 12, 20, 255]));
        let tw = measure_text_width(&font, scale, visual.title.trim());
        let x = ((KEY_TILE_SIZE as i32 - tw) / 2).max(4);
        let y = match visual.text_align {
            TextAlignVertical::Top => 12,
            TextAlignVertical::Middle => ((KEY_TILE_SIZE as i32 - size as i32) / 2).max(0),
            TextAlignVertical::Bottom => (KEY_TILE_SIZE as i32 - size as i32 - 14).max(0),
        };
        draw_text_with_outline(
            &mut canvas,
            visual.title.trim(),
            &font,
            scale,
            (x, y),
            txt_color,
            stroke_color,
        );
    }

    canvas
}

pub fn encode_png_data_uri(img: &RgbaImage) -> Result<String> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::ImageEncoder;
    let mut bytes = Vec::with_capacity(16 * 1024);
    let encoder = PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::NoFilter);
    encoder.write_image(
        img.as_raw(),
        img.width(),
        img.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(format!("data:image/png;base64,{}", B64.encode(bytes)))
}

pub fn slice_wallpaper_3x3(img: &RgbaImage) -> [RgbaImage; 9] {
    let side = KEY_TILE_SIZE * 3;
    let fitted = fit_image(img, side, side, &CropMode::Cover, Rgba([13, 12, 20, 255]));
    std::array::from_fn(|i| {
        let r = (i / 3) as u32;
        let c = (i % 3) as u32;
        image::imageops::crop_imm(
            &fitted,
            c * KEY_TILE_SIZE,
            r * KEY_TILE_SIZE,
            KEY_TILE_SIZE,
            KEY_TILE_SIZE,
        )
        .to_image()
    })
}

fn rgba_to_hard_1bit(img: &RgbaImage) -> [u8; OLED_FRAME_BYTES] {
    let mut out = [0u8; OLED_FRAME_BYTES];
    for y in 0..OLED_HEIGHT {
        for x in 0..OLED_WIDTH {
            let p = img.get_pixel(x as u32, y as u32);
            if p[0] > 130 || p[1] > 130 || p[2] > 130 {
                set_oled_pixel(&mut out, x, y, true);
            }
        }
    }
    out
}

fn trim_to_pixel_width(text: &str, font: &impl Font, scale: PxScale, max_w: i32) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        let mut cand = out.clone();
        cand.push(ch);
        if measure_text_width(font, scale, &cand) > max_w {
            break;
        }
        out.push(ch);
    }
    out
}

/// Smart 3x3 OLED layout: Yellow top bar (0..15) header + Blue bottom (16..63) 3x3 action grid.
pub fn render_oled_smart_grid(
    header: &str,
    labels: &[String; 9],
    pressed_mask: u16,
    font_name: &str,
    header_font_name: &str,
) -> [u8; OLED_FRAME_BYTES] {
    render_oled_smart_grid_with_folders(
        header,
        labels,
        pressed_mask,
        0,
        font_name,
        header_font_name,
    )
}

/// Smart 3x3 OLED layout with crisp folder corner markers and pixel-width auto-fit.
pub fn render_oled_smart_grid_with_folders(
    header: &str,
    labels: &[String; 9],
    pressed_mask: u16,
    folder_mask: u16,
    font_name: &str,
    header_font_name: &str,
) -> [u8; OLED_FRAME_BYTES] {
    let mut img = RgbaImage::from_pixel(OLED_WIDTH as u32, OLED_HEIGHT as u32, Rgba([0, 0, 0, 255]));
    let white = Rgba([255, 255, 255, 255]);
    let black = Rgba([0, 0, 0, 255]);
    let hdr_is_ps2p = header_font_name == "Press Start 2P";
    let hdr_font = resolve_font(header_font_name);
    let hdr_scale = PxScale::from(if hdr_is_ps2p { 8.0 } else { 14.0 });

    // Top yellow zone (y = 0..15)
    let hdr_clean = trim_to_pixel_width(header.trim(), &hdr_font, hdr_scale, OLED_WIDTH as i32 - 4);
    let hw = measure_text_width(&hdr_font, hdr_scale, &hdr_clean);
    let hx = ((OLED_WIDTH as i32 - hw) / 2).max(2);
    let hy = if hdr_is_ps2p { 4 } else { 1 };
    draw_text_mut(&mut img, white, hx, hy, hdr_scale, &hdr_font, &hdr_clean);

    // Bottom blue zone (y = 16..63) 3x3 grid
    let cell_font = resolve_font(font_name);
    let fallback_j15 = jersey_15();
    let is_ps2p = font_name == "Press Start 2P";
    let ps2p_scale = PxScale::from(8.0);
    let j15_scale = PxScale::from(13.0);
    let cw = 42i32;
    let ch = 15i32;
    let inner_w = cw - 3; // 39 px inside 1px left/right border

    // Pick ONE uniform font for all 9 cells so every button has identical height & visual weight:
    // use native 8px Press Start 2P only when every non-empty label fits inside inner_w;
    // otherwise render the whole grid uniformly with crisp Jersey 15 13px.
    let all_fit_ps2p = is_ps2p
        && labels
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .all(|s| measure_text_width(&cell_font, ps2p_scale, s) <= inner_w);
    let (use_font, use_scale, ty_off) = if all_fit_ps2p {
        (&cell_font, ps2p_scale, 4)
    } else if is_ps2p {
        (&fallback_j15, j15_scale, 1)
    } else {
        (&cell_font, j15_scale, 1)
    };

    for r in 0..3 {
        for c in 0..3 {
            let idx = r * 3 + c;
            let x0 = 1 + (c as i32) * cw;
            let y0 = 17 + (r as i32) * (ch + 1);
            let rect = Rect::at(x0, y0).of_size((cw - 1) as u32, ch as u32);
            let pressed = (pressed_mask & (1 << idx)) != 0;
            let is_folder = (folder_mask & (1 << idx)) != 0;
            let fg = if pressed { black } else { white };
            let bg = if pressed { white } else { black };
            if pressed {
                draw_filled_rect_mut(&mut img, rect, white);
            } else {
                draw_hollow_rect_mut(&mut img, rect, white);
            }
            if is_folder {
                // Crisp 5x3 notched folder tab in the top-left corner of the cell
                draw_filled_rect_mut(&mut img, Rect::at(x0, y0).of_size(5, 3), fg);
                draw_filled_rect_mut(&mut img, Rect::at(x0 + 1, y0 + 1).of_size(3, 1), bg);
            }
            let raw = labels[idx].trim();
            if !raw.is_empty() {
                let lbl = trim_to_pixel_width(raw, use_font, use_scale, inner_w);
                let lw = measure_text_width(use_font, use_scale, &lbl);
                let tx = x0 + 1 + ((inner_w - lw) / 2).max(0);
                let ty = y0 + ty_off;
                draw_text_mut(&mut img, fg, tx, ty, use_scale, use_font, &lbl);
            }
        }
    }

    rgba_to_hard_1bit(&img)
}

/// Custom text OLED layout: Yellow header + 3 blue lines.
pub fn render_oled_custom_text(
    header: &str,
    lines: &[String; 3],
    font_name: &str,
) -> [u8; OLED_FRAME_BYTES] {
    let mut img = RgbaImage::from_pixel(OLED_WIDTH as u32, OLED_HEIGHT as u32, Rgba([0, 0, 0, 255]));
    let white = Rgba([255, 255, 255, 255]);
    let font = resolve_font(font_name);
    let is_ps2p = font_name == "Press Start 2P";
    let hdr_scale = PxScale::from(if is_ps2p { 8.0 } else { 14.0 });
    let line_scale = PxScale::from(if is_ps2p { 8.0 } else { 15.0 });

    let hdr: String = header.chars().take(if is_ps2p { 15 } else { 22 }).collect();
    let hw = measure_text_width(&font, hdr_scale, &hdr);
    draw_text_mut(
        &mut img,
        white,
        ((OLED_WIDTH as i32 - hw) / 2).max(2),
        if is_ps2p { 4 } else { 1 },
        hdr_scale,
        &font,
        &hdr,
    );

    let y_positions = if is_ps2p { [21, 36, 51] } else { [18, 33, 48] };
    for (i, yp) in y_positions.iter().enumerate() {
        let line: String = lines[i].chars().take(if is_ps2p { 15 } else { 24 }).collect();
        if !line.is_empty() {
            let lw = measure_text_width(&font, line_scale, &line);
            draw_text_mut(
                &mut img,
                white,
                ((OLED_WIDTH as i32 - lw) / 2).max(2),
                *yp,
                line_scale,
                &font,
                &line,
            );
        }
    }

    rgba_to_hard_1bit(&img)
}

/// Action feedback overlay (e.g. key triggered, encoder volume bar, plugin OK/ALERT)
pub fn render_oled_feedback(
    title: &str,
    subtitle: &str,
    progress: Option<f32>,
) -> [u8; OLED_FRAME_BYTES] {
    let mut img = RgbaImage::from_pixel(OLED_WIDTH as u32, OLED_HEIGHT as u32, Rgba([0, 0, 0, 255]));
    let white = Rgba([255, 255, 255, 255]);
    let font_h = press_start_2p();
    let scale_h = PxScale::from(8.0);
    let t: String = title.chars().take(15).collect();
    let tw = measure_text_width(&font_h, scale_h, &t);
    draw_text_mut(
        &mut img,
        white,
        ((OLED_WIDTH as i32 - tw) / 2).max(2),
        4,
        scale_h,
        &font_h,
        &t,
    );

    let s: String = subtitle.chars().take(15).collect();
    let sw = measure_text_width(&font_h, scale_h, &s);
    draw_text_mut(
        &mut img,
        white,
        ((OLED_WIDTH as i32 - sw) / 2).max(2),
        if progress.is_some() { 26 } else { 36 },
        scale_h,
        &font_h,
        &s,
    );

    if let Some(p) = progress {
        let clamped = p.clamp(0.0, 1.0);
        draw_hollow_rect_mut(&mut img, Rect::at(10, 44).of_size(108, 12), white);
        let fw = (clamped * 102.0).round() as u32;
        if fw > 0 {
            draw_filled_rect_mut(&mut img, Rect::at(13, 47).of_size(fw, 6), white);
        }
    }

    rgba_to_hard_1bit(&img)
}

/// Built-in animated pixel-art screensaver (clock + bouncing LAKE badge).
pub fn render_oled_screensaver_frame(tick: u64) -> [u8; OLED_FRAME_BYTES] {
    let mut img = RgbaImage::from_pixel(OLED_WIDTH as u32, OLED_HEIGHT as u32, Rgba([0, 0, 0, 255]));
    let white = Rgba([255, 255, 255, 255]);
    let font = press_start_2p();
    let now = chrono::Local::now().format("%H:%M:%S").to_string();
    let tw = measure_text_width(&font, PxScale::from(8.0), &now);
    draw_text_mut(
        &mut img,
        white,
        ((OLED_WIDTH as i32 - tw) / 2).max(2),
        4,
        PxScale::from(8.0),
        &font,
        &now,
    );

    let bx_range = 52i64;
    let by_range = 24i64;
    let x_phase = (tick % (bx_range as u64 * 2)) as i64;
    let y_phase = (tick % (by_range as u64 * 2)) as i64;
    let bx = (if x_phase < bx_range { x_phase } else { bx_range * 2 - x_phase }) as i32 + 4;
    let by = (if y_phase < by_range { y_phase } else { by_range * 2 - y_phase }) as i32 + 22;

    draw_hollow_rect_mut(&mut img, Rect::at(bx, by).of_size(68, 16), white);
    draw_text_mut(&mut img, white, bx + 6, by + 4, PxScale::from(7.0), &font, "LakeDeck");

    rgba_to_hard_1bit(&img)
}

pub fn render_oled_from_image_source(source: &str, adj: &ImageAdjustments) -> Result<[u8; OLED_FRAME_BYTES]> {
    let target_h = if adj.blue_zone_only {
        OLED_HEIGHT - crate::media::dither::OLED_YELLOW_HEIGHT
    } else {
        OLED_HEIGHT
    };
    let (rw, rh) = if (adj.rotation / 90) % 2 == 1 {
        (target_h as u32, OLED_WIDTH as u32)
    } else {
        (OLED_WIDTH as u32, target_h as u32)
    };
    let img = if is_gif_source(source) {
        decode_gif_frames(source)?.remove(0).rgba
    } else {
        load_static_image(source, rw, rh)?
    };
    Ok(rgba_to_1bit_oled(&img, adj))
}

pub fn default_oled_dither() -> ImageAdjustments {
    ImageAdjustments {
        dither: DitherAlgorithm::FloydSteinberg,
        ..ImageAdjustments::default()
    }
}
