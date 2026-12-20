use ab_glyph::FontArc;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

static PRESS_START_BYTES: &[u8] = include_bytes!("../../assets/fonts/PressStart2P-Regular.ttf");
static JERSEY_15_BYTES: &[u8] = include_bytes!("../../assets/fonts/Jersey15-Regular.ttf");

static PRESS_START_FONT: OnceLock<FontArc> = OnceLock::new();
static JERSEY_15_FONT: OnceLock<FontArc> = OnceLock::new();

pub fn press_start_2p() -> FontArc {
    PRESS_START_FONT
        .get_or_init(|| {
            FontArc::try_from_slice(PRESS_START_BYTES).expect("embedded Press Start 2P is valid TTF")
        })
        .clone()
}

pub fn jersey_15() -> FontArc {
    JERSEY_15_FONT
        .get_or_init(|| {
            FontArc::try_from_slice(JERSEY_15_BYTES).expect("embedded Jersey 15 is valid TTF")
        })
        .clone()
}

pub fn resolve_font(name: &str) -> FontArc {
    match name.trim() {
        "Press Start 2P" | "press_start_2p" => press_start_2p(),
        "Jersey 15" | "jersey_15" => jersey_15(),
        custom if Path::new(custom).exists() => fs::read(custom)
            .ok()
            .and_then(|b| FontArc::try_from_vec(b).ok())
            .unwrap_or_else(jersey_15),
        _ => jersey_15(),
    }
}
