use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub const KEY_COUNT: usize = 9;
pub const GRID_ROWS: usize = 3;
pub const GRID_COLS: usize = 3;
pub const RGB_SAFE_VAL_LIMIT: u8 = 220; // ~86% cap for WS2812B without R1/C1

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeviceModePreference {
    #[default]
    Auto,
    Virtual,
    RealOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DitherAlgorithm {
    None,
    Threshold,
    #[default]
    FloydSteinberg,
    Atkinson,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CropMode {
    #[default]
    Contain,
    Cover,
    Stretch,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignVertical {
    Top,
    Middle,
    #[default]
    Bottom,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImageAdjustments {
    #[serde(default)]
    pub dither: DitherAlgorithm,
    #[serde(default = "default_threshold")]
    pub threshold: u8,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub brightness: i16, // -100..=100
    #[serde(default)]
    pub contrast: i16, // -100..=100
    #[serde(default)]
    pub crop_mode: CropMode,
    #[serde(default)]
    pub rotation: u16, // 0, 90, 180, 270 degrees clockwise (source image/GIF rotation)
    #[serde(default = "default_true")]
    pub blue_zone_only: bool, // Keep OLED media/GIF inside bottom blue zone (y = 16..63)
}

fn default_threshold() -> u8 {
    128
}

impl Default for ImageAdjustments {
    fn default() -> Self {
        Self {
            dither: DitherAlgorithm::FloydSteinberg,
            threshold: 128,
            invert: false,
            brightness: 0,
            contrast: 0,
            crop_mode: CropMode::Contain,
            rotation: 0,
            blue_zone_only: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VisualConfig {
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_true")]
    pub show_title: bool,
    #[serde(default = "default_font_name")]
    pub font: String, // "Press Start 2P" | "Jersey 15" | custom path
    #[serde(default = "default_font_size")]
    pub font_size: u16,
    #[serde(default)]
    pub text_align: TextAlignVertical,
    #[serde(default = "default_text_color")]
    pub text_color: String,
    #[serde(default = "default_stroke_color")]
    pub stroke_color: String,
    #[serde(default = "default_bg_color")]
    pub bg_color: String,
    /// Path to local image/SVG/GIF or data: URI
    #[serde(default)]
    pub image_path: Option<String>,
    #[serde(default)]
    pub adjustments: ImageAdjustments,
}

fn default_true() -> bool {
    true
}
fn default_font_name() -> String {
    "Jersey 15".to_string()
}
fn default_font_size() -> u16 {
    26
}
fn default_text_color() -> String {
    "#ffffff".to_string()
}
fn default_stroke_color() -> String {
    "#0d0c14".to_string()
}
fn default_bg_color() -> String {
    "#201d31".to_string()
}

impl Default for VisualConfig {
    fn default() -> Self {
        Self {
            title: String::new(),
            show_title: true,
            font: default_font_name(),
            font_size: default_font_size(),
            text_align: TextAlignVertical::Bottom,
            text_color: default_text_color(),
            stroke_color: default_stroke_color(),
            bg_color: default_bg_color(),
            image_path: None,
            adjustments: ImageAdjustments::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EncoderHoldMode {
    #[default]
    Auto,
    None,
    RgbBrightness,
    RgbSpeed,
    RgbHue,
    RgbSaturation,
    RgbMode,
    OledBrightness,
    OledMode,
    SystemVolume,
    MediaTrack,
    Page,
    Profile,
    SoundVolume,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionInstance {
    pub id: String,
    /// e.g. "builtin.hotkey", "builtin.media", or third-party plugin action UUID
    pub action_uuid: String,
    /// None for built-in actions, Some("com.example.plugin") for third-party plugins
    #[serde(default)]
    pub plugin_uuid: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub controller: String, // "Keypad" | "Encoder"
    #[serde(default)]
    pub states: [VisualConfig; 2],
    #[serde(default)]
    pub active_state: usize,
    #[serde(default)]
    pub settings: Value,
    #[serde(default)]
    pub long_press: Option<Box<ActionInstance>>,
    #[serde(default)]
    pub encoder_hold: EncoderHoldMode,
}

impl ActionInstance {
    pub fn new_builtin(uuid: &str, name: &str, title: &str, bg_color: &str, settings: Value) -> Self {
        let mut s0 = VisualConfig {
            title: title.to_string(),
            bg_color: bg_color.to_string(),
            ..VisualConfig::default()
        };
        if title.len() <= 5 {
            s0.font = "Press Start 2P".to_string();
            s0.font_size = 16;
        }
        let s1 = s0.clone();
        Self {
            id: Uuid::new_v4().to_string(),
            action_uuid: uuid.to_string(),
            plugin_uuid: None,
            name: name.to_string(),
            controller: "Keypad".to_string(),
            states: [s0, s1],
            active_state: 0,
            settings,
            long_press: None,
            encoder_hold: EncoderHoldMode::Auto,
        }
    }

    pub fn resolve_encoder_hold_mode(&self) -> EncoderHoldMode {
        if self.plugin_uuid.is_some() {
            return EncoderHoldMode::None;
        }
        if self.encoder_hold != EncoderHoldMode::Auto {
            return self.encoder_hold.clone();
        }
        match self.action_uuid.as_str() {
            "builtin.hardware_rgb" => match self.settings.get("command").and_then(|v| v.as_str()) {
                Some("set_mode") | Some("cycle_mode") => EncoderHoldMode::RgbMode,
                Some("speed_delta") => EncoderHoldMode::RgbSpeed,
                Some("hue_delta") => EncoderHoldMode::RgbHue,
                Some("sat_delta") => EncoderHoldMode::RgbSaturation,
                _ => EncoderHoldMode::RgbBrightness,
            },
            "builtin.hardware_oled" => match self.settings.get("command").and_then(|v| v.as_str()) {
                Some("cycle_mode") => EncoderHoldMode::OledMode,
                _ => EncoderHoldMode::OledBrightness,
            },
            "builtin.media" => match self.settings.get("command").and_then(|v| v.as_str()) {
                Some("play_pause") | Some("next") | Some("prev") => EncoderHoldMode::MediaTrack,
                _ => EncoderHoldMode::SystemVolume,
            },
            "builtin.switch_page" => EncoderHoldMode::Page,
            "builtin.switch_profile" => EncoderHoldMode::Profile,
            "builtin.soundboard" => {
                if self.settings.get("stop_all").and_then(|v| v.as_bool()).unwrap_or(false) {
                    EncoderHoldMode::None
                } else {
                    EncoderHoldMode::SoundVolume
                }
            }
            _ => EncoderHoldMode::None,
        }
    }

    pub fn current_visual(&self) -> &VisualConfig {
        &self.states[self.active_state.min(1)]
    }

    pub fn current_visual_mut(&mut self) -> &mut VisualConfig {
        let idx = self.active_state.min(1);
        &mut self.states[idx]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderNode {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub visual: VisualConfig,
    /// Slot 0 is automatically reserved as Back when navigating inside a folder.
    pub slots: Vec<SlotConfig>,
}

impl FolderNode {
    pub fn new(name: &str) -> Self {
        let visual = VisualConfig {
            title: name.to_string(),
            bg_color: "#2a2346".to_string(),
            font: "Press Start 2P".to_string(),
            font_size: 13,
            text_color: "#ffd84d".to_string(),
            ..VisualConfig::default()
        };
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.to_string(),
            visual,
            slots: vec![SlotConfig::Empty; KEY_COUNT],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SlotConfig {
    #[default]
    Empty,
    Action {
        action: Box<ActionInstance>,
    },
    Folder {
        folder: Box<FolderNode>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WallpaperConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub image_path: Option<String>,
    #[serde(default = "default_opacity")]
    pub opacity: f32, // 0.0..=1.0
    #[serde(default)]
    pub apply_to_oled: bool,
}

fn default_opacity() -> f32 {
    0.55
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OledMode {
    #[default]
    SmartGrid,
    CustomText,
    Media,
    Screensaver,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OledConfig {
    #[serde(default)]
    pub mode: OledMode,
    #[serde(default)]
    pub flip: bool,
    #[serde(default = "default_oled_brightness")]
    pub brightness: u8, // 0..=100 UI scale -> 0..=255 SSD1315 contrast
    #[serde(default = "default_oled_header")]
    pub header: String,
    #[serde(default)]
    pub smart_grid_header: String, // empty = auto current page/folder; supports {page}, {folder}, {profile}, {time}, {time_s}
    #[serde(default = "default_press_start")]
    pub smart_grid_header_font: String,
    #[serde(default = "default_oled_lines")]
    pub lines: [String; 3],
    #[serde(default = "default_press_start")]
    pub font: String,
    #[serde(default)]
    pub media_path: Option<String>,
    #[serde(default)]
    pub adjustments: ImageAdjustments,
    #[serde(default = "default_true")]
    pub feedback_overlay: bool,
    #[serde(default = "default_feedback_ms")]
    pub feedback_duration_ms: u64,
    #[serde(default = "default_nav_feedback_ms")]
    pub nav_feedback_duration_ms: u64,
    #[serde(default = "default_screensaver_s")]
    pub screensaver_timeout_s: u64, // 0 = disabled
    #[serde(default)]
    pub screensaver_media_path: Option<String>,
    #[serde(default = "default_sleep_s")]
    pub sleep_timeout_s: u64, // 0 = disabled
}

fn default_oled_brightness() -> u8 {
    85
}
fn default_oled_header() -> String {
    "LakeDeck".to_string()
}
fn default_oled_lines() -> [String; 3] {
    [
        "Ready to rock".to_string(),
        "Host Mode Live".to_string(),
        "Edit in LAKE".to_string(),
    ]
}
fn default_press_start() -> String {
    "Press Start 2P".to_string()
}
fn default_feedback_ms() -> u64 {
    650
}
fn default_nav_feedback_ms() -> u64 {
    400
}
fn default_screensaver_s() -> u64 {
    180
}
fn default_sleep_s() -> u64 {
    0
}

impl Default for OledConfig {
    fn default() -> Self {
        Self {
            mode: OledMode::SmartGrid,
            flip: false,
            brightness: default_oled_brightness(),
            header: default_oled_header(),
            smart_grid_header: String::new(),
            smart_grid_header_font: default_press_start(),
            lines: default_oled_lines(),
            font: default_press_start(),
            media_path: None,
            adjustments: ImageAdjustments::default(),
            feedback_overlay: true,
            feedback_duration_ms: default_feedback_ms(),
            nav_feedback_duration_ms: default_nav_feedback_ms(),
            screensaver_timeout_s: default_screensaver_s(),
            screensaver_media_path: None,
            sleep_timeout_s: default_sleep_s(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RgbMode {
    Static,
    #[default]
    Breathing,
    Swirl,
    Rainbow,
    BreathingRainbow,
    Knight,
    DualGradient,
    Comet,
}

impl RgbMode {
    pub const ALL: [RgbMode; 8] = [
        RgbMode::Static,
        RgbMode::Breathing,
        RgbMode::Swirl,
        RgbMode::Rainbow,
        RgbMode::BreathingRainbow,
        RgbMode::Knight,
        RgbMode::DualGradient,
        RgbMode::Comet,
    ];

    pub fn to_wire_id(&self) -> u8 {
        match self {
            RgbMode::Static => 0,
            RgbMode::Breathing => 1,
            RgbMode::Swirl => 2,
            RgbMode::Rainbow => 3,
            RgbMode::BreathingRainbow => 4,
            RgbMode::Knight => 5,
            RgbMode::DualGradient => 6,
            RgbMode::Comet => 7,
        }
    }

    pub fn cycle(&self, delta: i8) -> RgbMode {
        let len = Self::ALL.len() as isize;
        let cur = self.to_wire_id() as isize;
        let step = if delta >= 0 { 1 } else { -1 };
        let next = (cur + step).rem_euclid(len) as usize;
        Self::ALL[next].clone()
    }
}

pub fn hsv255_to_hex(hue: u8, sat: u8) -> String {
    let h = (hue as f32 / 255.0) * 6.0;
    let s = (sat as f32) / 255.0;
    let c = s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = 1.0 - c;
    let (r, g, b) = if h < 1.0 {
        (c, x, 0.0)
    } else if h < 2.0 {
        (x, c, 0.0)
    } else if h < 3.0 {
        (0.0, c, x)
    } else if h < 4.0 {
        (0.0, x, c)
    } else if h < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    format!(
        "#{:02x}{:02x}{:02x}",
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RgbConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub mode: RgbMode,
    #[serde(default = "default_rgb_color")]
    pub color_hex: String,
    #[serde(default = "default_hue")]
    pub hue: u8, // 0..=255
    #[serde(default = "default_sat")]
    pub sat: u8, // 0..=255
    #[serde(default = "default_val")]
    pub val: u8, // clamped <= 220
    #[serde(default = "default_rgb_speed")]
    pub speed: u8, // 1..=10
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub reactive_flash: bool,
    #[serde(default = "default_breathe_center")]
    pub breathe_center: u8, // 10..=27 (1.0..=2.7 x 10)
    #[serde(default = "default_effect_length")]
    pub effect_length: u8, // 1..=12
    #[serde(default = "default_rgb_color2")]
    pub color2_hex: String,
    #[serde(default = "default_hue2")]
    pub hue2: u8,
    #[serde(default = "default_sat2")]
    pub sat2: u8,
}

fn default_rgb_color() -> String {
    "#9b6dff".to_string()
}
fn default_rgb_color2() -> String {
    "#4fd4ff".to_string()
}
fn default_hue() -> u8 {
    200
}
fn default_sat() -> u8 {
    235
}
fn default_hue2() -> u8 {
    138
}
fn default_sat2() -> u8 {
    220
}
fn default_val() -> u8 {
    80
}
fn default_rgb_speed() -> u8 {
    3
}
fn default_breathe_center() -> u8 {
    14
}
fn default_effect_length() -> u8 {
    4
}

impl Default for RgbConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: RgbMode::Breathing,
            color_hex: default_rgb_color(),
            hue: default_hue(),
            sat: default_sat(),
            val: default_val(),
            speed: default_rgb_speed(),
            reverse: false,
            reactive_flash: false,
            breathe_center: default_breathe_center(),
            effect_length: default_effect_length(),
            color2_hex: default_rgb_color2(),
            hue2: default_hue2(),
            sat2: default_sat2(),
        }
    }
}

impl RgbConfig {
    pub fn clamped_val(&self) -> u8 {
        self.val.min(RGB_SAFE_VAL_LIMIT)
    }

    pub fn clamped_speed(&self) -> u8 {
        self.speed.clamp(1, 10)
    }

    pub fn to_wire_payload(&self) -> [u8; 11] {
        let flags = u8::from(self.reverse) | (u8::from(self.reactive_flash) << 1);
        [
            u8::from(self.enabled),
            self.mode.to_wire_id(),
            self.hue,
            self.sat,
            self.clamped_val(),
            self.clamped_speed(),
            flags,
            self.breathe_center.clamp(10, 27),
            self.effect_length.clamp(1, 12),
            self.hue2,
            self.sat2,
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncoderConfig {
    #[serde(default)]
    pub left: Option<ActionInstance>,
    #[serde(default)]
    pub right: Option<ActionInstance>,
    #[serde(default)]
    pub press: Option<ActionInstance>,
    /// Optional unified third-party plugin Encoder action (dialRotate/dialDown/dialUp)
    #[serde(default)]
    pub plugin_action: Option<ActionInstance>,
    #[serde(default = "default_encoder_label")]
    pub label: String,
}

fn default_encoder_label() -> String {
    "VOL / MUTE".to_string()
}

impl Default for EncoderConfig {
    fn default() -> Self {
        Self {
            left: Some(ActionInstance::new_builtin(
                "builtin.media",
                "Volume Down",
                "VOL-",
                "#1d2336",
                serde_json::json!({"command": "vol_down"}),
            )),
            right: Some(ActionInstance::new_builtin(
                "builtin.media",
                "Volume Up",
                "VOL+",
                "#1d2336",
                serde_json::json!({"command": "vol_up"}),
            )),
            press: Some(ActionInstance::new_builtin(
                "builtin.media",
                "Mute Toggle",
                "MUTE",
                "#331d2d",
                serde_json::json!({"command": "mute"}),
            )),
            plugin_action: None,
            label: default_encoder_label(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    pub name: String,
    pub slots: Vec<SlotConfig>,
    #[serde(default)]
    pub wallpaper: WallpaperConfig,
}

impl Page {
    pub fn new(name: &str) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.to_string(),
            slots: vec![SlotConfig::Empty; KEY_COUNT],
            wallpaper: WallpaperConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub linked_apps: Vec<String>,
    pub pages: Vec<Page>,
    /// Sticky actions pinned across every page of this profile (slot index 0..9 -> Action)
    #[serde(default)]
    pub sticky_slots: std::collections::HashMap<usize, ActionInstance>,
    #[serde(default)]
    pub encoder: EncoderConfig,
    #[serde(default)]
    pub oled: OledConfig,
    #[serde(default)]
    pub rgb: RgbConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default = "default_fps")]
    pub oled_fps_limit: u8, // 5..=30
    #[serde(default = "default_led_count")]
    pub led_count: u8, // default 24 (supports 16/24/custom)
    #[serde(default = "default_long_press_ms")]
    pub long_press_ms: u64,
    #[serde(default)]
    pub preferred_device_mode: DeviceModePreference,
    #[serde(default)]
    pub serial_port_override: Option<String>,
    #[serde(default = "default_ws_port")]
    pub ws_port: u16,
    #[serde(default = "default_http_port")]
    pub http_port: u16,
    #[serde(default = "default_true")]
    pub auto_switch_profiles: bool,
    #[serde(default)]
    pub disabled_plugins: Vec<String>,
    #[serde(default = "default_github_repo")]
    pub github_repo: String, // e.g. "owner/repo" for GitHub Releases OTA updates
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
}

fn default_fps() -> u8 {
    15
}
fn default_led_count() -> u8 {
    24
}
fn default_long_press_ms() -> u64 {
    450
}
fn default_ws_port() -> u16 {
    57116
}
fn default_http_port() -> u16 {
    57117
}
fn default_github_repo() -> String {
    "Kostyak29/LakeDeck".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            minimize_to_tray: true,
            start_minimized: false,
            autostart: false,
            oled_fps_limit: default_fps(),
            led_count: default_led_count(),
            long_press_ms: default_long_press_ms(),
            preferred_device_mode: DeviceModePreference::Auto,
            serial_port_override: None,
            ws_port: default_ws_port(),
            http_port: default_http_port(),
            auto_switch_profiles: true,
            disabled_plugins: Vec::new(),
            github_repo: default_github_repo(),
            auto_check_updates: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStateData {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub saved_at_ms: i64,
    pub settings: AppSettings,
    pub active_profile_id: String,
    pub active_page_index: usize,
    pub profiles: Vec<Profile>,
    /// Per-plugin global settings stored via setGlobalSettings/getGlobalSettings
    #[serde(default)]
    pub plugin_global_settings: std::collections::HashMap<String, Value>,
}

fn default_schema_version() -> u32 {
    1
}

impl AppStateData {
    pub fn starter_default() -> Self {
        let mut p1 = Page::new("MAIN");
        // Showcase 3x3 starter layout matching firmware/config.json ergonomics
        p1.slots[0] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.media",
                "Previous Track",
                "PREV",
                "#1d2638",
                serde_json::json!({"command": "prev"}),
            )),
        };
        p1.slots[1] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.media",
                "Play / Pause",
                "PLAY",
                "#282046",
                serde_json::json!({"command": "play_pause"}),
            )),
        };
        p1.slots[2] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.media",
                "Next Track",
                "NEXT",
                "#1d2638",
                serde_json::json!({"command": "next"}),
            )),
        };
        p1.slots[3] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hotkey",
                "Copy",
                "COPY",
                "#1f332c",
                serde_json::json!({"combo": "CmdOrCtrl+C"}),
            )),
        };
        p1.slots[4] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hotkey",
                "Paste",
                "PASTE",
                "#1f332c",
                serde_json::json!({"combo": "CmdOrCtrl+V"}),
            )),
        };
        p1.slots[5] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hotkey",
                "Undo",
                "UNDO",
                "#332c1f",
                serde_json::json!({"combo": "CmdOrCtrl+Z"}),
            )),
        };
        p1.slots[6] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.multi_action",
                "Morning Boost",
                "WORK",
                "#35223d",
                serde_json::json!({
                    "steps": [
                        {"action_uuid": "builtin.open_url", "settings": {"url": "https://github.com"}},
                        {"delay_ms": 250},
                        {"action_uuid": "builtin.hardware_rgb", "settings": {"command": "set_mode", "mode": "swirl"}}
                    ]
                }),
            )),
        };
        let mut tools_folder = FolderNode::new("TOOLS");
        tools_folder.slots[1] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hardware_oled",
                "OLED Mode",
                "OLED",
                "#1d2b3b",
                serde_json::json!({"command": "cycle_mode"}),
            )),
        };
        tools_folder.slots[2] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hardware_rgb",
                "RGB Toggle",
                "RGB",
                "#331e3d",
                serde_json::json!({"command": "toggle"}),
            )),
        };
        tools_folder.slots[4] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.webhook",
                "Webhook Ping",
                "HTTP",
                "#1b3330",
                serde_json::json!({"method": "GET", "url": "https://httpbin.org/get"}),
            )),
        };
        p1.slots[7] = SlotConfig::Folder {
            folder: Box::new(tools_folder),
        };
        p1.slots[8] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.switch_page",
                "Next Page",
                "PAGE>",
                "#2c2444",
                serde_json::json!({"mode": "next", "page": 1}),
            )),
        };

        let mut p2 = Page::new("RGB & FX");
        p2.slots[0] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hardware_rgb",
                "RGB Toggle",
                "ON/OF",
                "#2d1c3d",
                serde_json::json!({"command": "toggle"}),
            )),
        };
        p2.slots[1] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hardware_rgb",
                "Swirl Mode",
                "SWIRL",
                "#1f2b40",
                serde_json::json!({"command": "set_mode", "mode": "swirl"}),
            )),
        };
        p2.slots[2] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hardware_rgb",
                "Rainbow",
                "RNBW",
                "#3b2232",
                serde_json::json!({"command": "set_mode", "mode": "rainbow"}),
            )),
        };
        p2.slots[3] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hardware_oled",
                "Bright -",
                "DIM-",
                "#1c2633",
                serde_json::json!({"command": "brightness_delta", "delta": -15}),
            )),
        };
        p2.slots[4] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hardware_oled",
                "Bright +",
                "DIM+",
                "#233345",
                serde_json::json!({"command": "brightness_delta", "delta": 15}),
            )),
        };
        p2.slots[5] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hardware_oled",
                "OLED Flip",
                "FLIP",
                "#272238",
                serde_json::json!({"command": "toggle_flip"}),
            )),
        };
        p2.slots[6] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.text",
                "Type Greeting",
                "HELLO",
                "#22332c",
                serde_json::json!({"text": "LakeDeck!", "delay_ms": 12, "press_enter": false}),
            )),
        };
        p2.slots[7] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.soundboard",
                "Stop Sounds",
                "STOP!",
                "#3b1d25",
                serde_json::json!({"stop_all": true, "path": "", "volume": 0.8}),
            )),
        };
        p2.slots[8] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.switch_page",
                "Main Page",
                "<PAGE",
                "#2c2444",
                serde_json::json!({"mode": "prev", "page": 0}),
            )),
        };

        let profile_id = Uuid::new_v4().to_string();
        let profile = Profile {
            id: profile_id.clone(),
            name: "LAKE Default".to_string(),
            linked_apps: Vec::new(),
            pages: vec![p1, p2],
            sticky_slots: std::collections::HashMap::new(),
            encoder: EncoderConfig::default(),
            oled: OledConfig::default(),
            rgb: RgbConfig::default(),
        };

        // Second showcase profile for quick switching & auto-switch demo
        let mut dev_page = Page::new("CODE");
        dev_page.slots[0] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hotkey",
                "Save File",
                "SAVE",
                "#1d332c",
                serde_json::json!({"combo": "CmdOrCtrl+S"}),
            )),
        };
        dev_page.slots[1] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hotkey",
                "Find",
                "FIND",
                "#1d293b",
                serde_json::json!({"combo": "CmdOrCtrl+F"}),
            )),
        };
        dev_page.slots[2] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hotkey",
                "Palette",
                "CMD",
                "#2c2142",
                serde_json::json!({"combo": "CmdOrCtrl+Shift+P"}),
            )),
        };
        dev_page.slots[3] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.hotkey",
                "Comment",
                "CMNT",
                "#2e293d",
                serde_json::json!({"combo": "CmdOrCtrl+Slash"}),
            )),
        };
        dev_page.slots[4] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.shell",
                "Git Status",
                "GIT",
                "#36231d",
                serde_json::json!({"command": "git status"}),
            )),
        };
        dev_page.slots[8] = SlotConfig::Action {
            action: Box::new(ActionInstance::new_builtin(
                "builtin.switch_profile",
                "Main Profile",
                "HOME",
                "#292244",
                serde_json::json!({"profile_id": profile_id.clone()}),
            )),
        };
        let dev_profile = Profile {
            id: Uuid::new_v4().to_string(),
            name: "Coding / IDE".to_string(),
            linked_apps: vec!["Code".to_string(), "Cursor".to_string(), "Zed".to_string()],
            pages: vec![dev_page],
            sticky_slots: std::collections::HashMap::new(),
            encoder: EncoderConfig::default(),
            oled: OledConfig {
                header: "DEV MODE".to_string(),
                ..OledConfig::default()
            },
            rgb: RgbConfig {
                color_hex: "#4fd4ff".to_string(),
                hue: 140,
                sat: 230,
                val: 75,
                mode: RgbMode::Static,
                enabled: true,
                ..RgbConfig::default()
            },
        };

        Self {
            schema_version: 1,
            saved_at_ms: chrono::Utc::now().timestamp_millis(),
            settings: AppSettings::default(),
            active_profile_id: profile_id,
            active_page_index: 0,
            profiles: vec![profile, dev_profile],
            plugin_global_settings: std::collections::HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuiltinActionDescriptor {
    pub uuid: String,
    pub name: String,
    pub category: String,
    pub tooltip: String,
    pub icon_glyph: String,
    pub bg_color: String,
    pub supports_encoder: bool,
    pub default_settings: Value,
}

pub fn builtin_action_catalog() -> Vec<BuiltinActionDescriptor> {
    vec![
        BuiltinActionDescriptor {
            uuid: "builtin.hotkey".into(),
            name: "Hotkey / Combo".into(),
            category: "System".into(),
            tooltip: "Send keyboard shortcut (supports short & long press)".into(),
            icon_glyph: "KB".into(),
            bg_color: "#1f332c".into(),
            supports_encoder: true,
            default_settings: serde_json::json!({"combo": "CmdOrCtrl+C"}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.text".into(),
            name: "Text / Macro".into(),
            category: "System".into(),
            tooltip: "Type text with configurable delay and optional Enter".into(),
            icon_glyph: "TX".into(),
            bg_color: "#22332c".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"text": "", "delay_ms": 10, "press_enter": false}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.open_app".into(),
            name: "Launch App / Script".into(),
            category: "System".into(),
            tooltip: "Launch executable or script with args and working dir".into(),
            icon_glyph: "APP".into(),
            bg_color: "#1f2a3d".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"path": "", "args": "", "cwd": ""}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.open_url".into(),
            name: "Open URL / File".into(),
            category: "System".into(),
            tooltip: "Open website URL, file, or folder".into(),
            icon_glyph: "URL".into(),
            bg_color: "#1b2d3b".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"url": "https://"}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.shell".into(),
            name: "Shell Command".into(),
            category: "System".into(),
            tooltip: "Run background shell command".into(),
            icon_glyph: ">_".into(),
            bg_color: "#2f2422".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"command": ""}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.webhook".into(),
            name: "HTTP Webhook".into(),
            category: "System".into(),
            tooltip: "Send HTTP GET/POST/PUT/DELETE request".into(),
            icon_glyph: "API".into(),
            bg_color: "#1b3330".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"method": "GET", "url": "http://127.0.0.1:8080/", "headers": "{}", "body": ""}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.switch_profile".into(),
            name: "Switch Profile".into(),
            category: "Navigation".into(),
            tooltip: "Switch active profile".into(),
            icon_glyph: "PRF".into(),
            bg_color: "#2c2444".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"profile_id": ""}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.switch_page".into(),
            name: "Switch Page".into(),
            category: "Navigation".into(),
            tooltip: "Jump to Next, Previous, or Specific page".into(),
            icon_glyph: "PG".into(),
            bg_color: "#292344".into(),
            supports_encoder: true,
            default_settings: serde_json::json!({"mode": "next", "page": 0}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.folder".into(),
            name: "Create Folder".into(),
            category: "Navigation".into(),
            tooltip: "Nested folder with automatic Back button in slot 1".into(),
            icon_glyph: "DIR".into(),
            bg_color: "#2a2346".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"name": "FOLDER"}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.back".into(),
            name: "Folder Back".into(),
            category: "Navigation".into(),
            tooltip: "Return to parent folder or root page".into(),
            icon_glyph: "<-".into(),
            bg_color: "#382c1e".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.multi_action".into(),
            name: "Multi-Action".into(),
            category: "Multi-Action".into(),
            tooltip: "Run a sequence of actions with Delay ms steps".into(),
            icon_glyph: "SEQ".into(),
            bg_color: "#35223d".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"steps": []}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.multi_action_switch".into(),
            name: "Multi-Action Switch".into(),
            category: "Multi-Action".into(),
            tooltip: "Toggle between two action sequences (State 0 / State 1)".into(),
            icon_glyph: "SWT".into(),
            bg_color: "#3d2238".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"steps_a": [], "steps_b": []}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.media".into(),
            name: "Media Control".into(),
            category: "Media".into(),
            tooltip: "Play/Pause, Next, Prev, Stop, Mute, Vol +/-".into(),
            icon_glyph: "MED".into(),
            bg_color: "#1d2638".into(),
            supports_encoder: true,
            default_settings: serde_json::json!({"command": "play_pause"}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.soundboard".into(),
            name: "Soundboard Clip".into(),
            category: "Audio".into(),
            tooltip: "Play local WAV/MP3/OGG/FLAC clip or stop all sounds".into(),
            icon_glyph: "SFX".into(),
            bg_color: "#3b1d2f".into(),
            supports_encoder: false,
            default_settings: serde_json::json!({"path": "", "volume": 0.85, "stop_all": false}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.hardware_oled".into(),
            name: "OLED Display Control".into(),
            category: "Hardware / Display".into(),
            tooltip: "Cycle mode, adjust brightness, or flip OLED".into(),
            icon_glyph: "SCR".into(),
            bg_color: "#1d2b3b".into(),
            supports_encoder: true,
            default_settings: serde_json::json!({"command": "cycle_mode", "delta": 15}),
        },
        BuiltinActionDescriptor {
            uuid: "builtin.hardware_rgb".into(),
            name: "RGB Ring Control".into(),
            category: "Hardware / Display".into(),
            tooltip: "Toggle WS2812B ring, switch effect, or adjust safe brightness".into(),
            icon_glyph: "RGB".into(),
            bg_color: "#331e3d".into(),
            supports_encoder: true,
            default_settings: serde_json::json!({"command": "toggle", "mode": "breathing", "delta": 15}),
        },
    ]
}
