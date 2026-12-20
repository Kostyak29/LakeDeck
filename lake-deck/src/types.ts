export type DeviceModePreference = "auto" | "virtual" | "real_only";
export type DitherAlgorithm = "none" | "threshold" | "floyd_steinberg" | "atkinson";
export type CropMode = "contain" | "cover" | "stretch";
export type TextAlignVertical = "top" | "middle" | "bottom";
export type OledMode = "smart_grid" | "custom_text" | "media" | "screensaver";
export type RgbMode =
  | "static"
  | "breathing"
  | "swirl"
  | "rainbow"
  | "breathing_rainbow"
  | "knight"
  | "dual_gradient"
  | "comet";

export interface ImageAdjustments {
  dither: DitherAlgorithm;
  threshold: number;
  invert: boolean;
  brightness: number;
  contrast: number;
  crop_mode: CropMode;
  rotation?: number;
  blue_zone_only?: boolean;
}

export interface VisualConfig {
  title: string;
  show_title: boolean;
  font: string;
  font_size: number;
  text_align: TextAlignVertical;
  text_color: string;
  stroke_color: string;
  bg_color: string;
  image_path: string | null;
  adjustments: ImageAdjustments;
}

export type EncoderHoldMode =
  | "auto"
  | "none"
  | "rgb_brightness"
  | "rgb_speed"
  | "rgb_hue"
  | "rgb_saturation"
  | "rgb_mode"
  | "oled_brightness"
  | "oled_mode"
  | "system_volume"
  | "media_track"
  | "page"
  | "profile"
  | "sound_volume";

export interface ActionInstance {
  id: string;
  action_uuid: string;
  plugin_uuid: string | null;
  name: string;
  controller: string;
  states: [VisualConfig, VisualConfig];
  active_state: number;
  settings: Record<string, any>;
  long_press: ActionInstance | null;
  encoder_hold?: EncoderHoldMode;
}

export interface FolderNode {
  id: string;
  name: string;
  visual: VisualConfig;
  slots: SlotConfig[];
}

export type SlotConfig =
  | { kind: "empty" }
  | { kind: "action"; action: ActionInstance }
  | { kind: "folder"; folder: FolderNode };

export interface WallpaperConfig {
  enabled: boolean;
  image_path: string | null;
  opacity: number;
  apply_to_oled: boolean;
}

export interface OledConfig {
  mode: OledMode;
  flip: boolean;
  brightness: number;
  header: string;
  smart_grid_header: string;
  smart_grid_header_font: string;
  lines: [string, string, string];
  font: string;
  media_path: string | null;
  adjustments: ImageAdjustments;
  feedback_overlay: boolean;
  feedback_duration_ms: number;
  nav_feedback_duration_ms: number;
  screensaver_timeout_s: number;
  screensaver_media_path: string | null;
  sleep_timeout_s: number;
}

export interface RgbConfig {
  enabled: boolean;
  mode: RgbMode;
  color_hex: string;
  hue: number;
  sat: number;
  val: number;
  speed: number;
  reverse: boolean;
  reactive_flash: boolean;
  breathe_center: number;
  effect_length: number;
  color2_hex: string;
  hue2: number;
  sat2: number;
}

export interface FirmwareZipEntry {
  path: string;
  size_bytes: number;
}

export interface FirmwareZipPreview {
  archive_path: string;
  valid: boolean;
  stripped_prefix: string | null;
  files: FirmwareZipEntry[];
  skipped_protected: string[];
  total_bytes: number;
  message: string;
}

export interface ReleaseAssetInfo {
  name: string;
  download_url: string;
  size_bytes: number;
}

export interface OtaCheckResult {
  repo: string;
  latest_tag: string;
  latest_version: string;
  release_name: string;
  release_url: string;
  published_at: string;
  notes: string;
  current_app_version: string;
  app_update_available: boolean;
  app_asset: ReleaseAssetInfo | null;
  current_fw_version: string | null;
  fw_update_available: boolean;
  fw_asset: ReleaseAssetInfo | null;
}

export interface FirmwareFlashReport {
  files_written: number;
  bytes_written: number;
  backup_path: string | null;
  reboot_triggered: boolean;
  message: string;
}

export interface EncoderConfig {
  left: ActionInstance | null;
  right: ActionInstance | null;
  press: ActionInstance | null;
  plugin_action: ActionInstance | null;
  label: string;
}

export interface Page {
  id: string;
  name: string;
  slots: SlotConfig[];
  wallpaper: WallpaperConfig;
}

export interface Profile {
  id: string;
  name: string;
  linked_apps: string[];
  pages: Page[];
  sticky_slots: Record<number, ActionInstance>;
  encoder: EncoderConfig;
  oled: OledConfig;
  rgb: RgbConfig;
}

export interface AppSettings {
  minimize_to_tray: boolean;
  start_minimized: boolean;
  autostart: boolean;
  oled_fps_limit: number;
  led_count: number;
  long_press_ms: number;
  preferred_device_mode: DeviceModePreference;
  serial_port_override: string | null;
  ws_port: number;
  http_port: number;
  auto_switch_profiles: boolean;
  disabled_plugins: string[];
  github_repo?: string;
  auto_check_updates?: boolean;
}

export interface AppStateData {
  schema_version: number;
  settings: AppSettings;
  active_profile_id: string;
  active_page_index: number;
  profiles: Profile[];
}

export interface DeviceInfo {
  proto_ver: number;
  rows: number;
  cols: number;
  encoders: number;
  oled_w: number;
  oled_h: number;
  led_count: number;
  fw_major: number;
  fw_minor: number;
  name: string;
  port: string | null;
  is_virtual: boolean;
}

export interface Rp2040StorageInfo {
  available: boolean;
  mount_path: string | null;
  has_saved_state: boolean;
  free_bytes: number;
  total_bytes: number;
  last_sync_ms: number | null;
  assets_count: number;
}

export interface DeviceStatus {
  connected: boolean;
  active_transport: string;
  real_connected: boolean;
  port_name: string | null;
  info: DeviceInfo;
  brightness: number;
  sleeping: boolean;
  flip: boolean;
  circuitpy_mount: string | null;
  rp2040_storage: Rp2040StorageInfo;
}

export interface BuiltinActionDescriptor {
  uuid: string;
  name: string;
  category: string;
  tooltip: string;
  icon_glyph: string;
  bg_color: string;
  supports_encoder: boolean;
  default_settings: Record<string, any>;
}

export interface ManifestAction {
  UUID: string;
  Name: string;
  Icon: string;
  Tooltip: string;
  Controllers: string[];
  PropertyInspectorPath?: string;
}

export interface InstalledPlugin {
  uuid: string;
  dir: string;
  manifest: {
    Name: string;
    Author: string;
    Description: string;
    Version: string;
    Icon: string;
    Category?: string;
    Actions: ManifestAction[];
  };
  enabled: boolean;
  running: boolean;
  log_path: string;
}

export interface HydratedSlot {
  index: number;
  is_sticky: boolean;
  is_auto_back: boolean;
  slot: SlotConfig;
  preview_data_uri: string;
  animated_gif_url: string | null;
  badge: string | null;
}

export interface FullUiSnapshot {
  state: AppStateData;
  active_profile: Profile;
  active_page_index: number;
  breadcrumb: [string, string][];
  effective_slots: HydratedSlot[];
  device: DeviceStatus;
  oled_frame_b64: string;
  builtin_actions: BuiltinActionDescriptor[];
  plugins: InstalledPlugin[];
  available_ports: string[];
  backups: string[];
  ws_port: number;
  http_port: number;
  data_dir: string;
  app_version?: string;
}

export interface OledFrameEvent {
  frame_b64: string;
  flip: boolean;
  brightness: number;
  sleeping: boolean;
}

export type SelectionTarget =
  | { kind: "slot"; index: number }
  | { kind: "encoder" }
  | { kind: "oled_rgb" };

export function defaultVisual(title = "", bg = "#201d31"): VisualConfig {
  return {
    title,
    show_title: true,
    font: title.length <= 5 ? "Press Start 2P" : "Jersey 15",
    font_size: title.length <= 5 ? 16 : 24,
    text_align: "bottom",
    text_color: "#ffffff",
    stroke_color: "#0d0c14",
    bg_color: bg,
    image_path: null,
    adjustments: {
      dither: "floyd_steinberg",
      threshold: 128,
      invert: false,
      brightness: 0,
      contrast: 0,
      crop_mode: "contain",
      rotation: 0,
      blue_zone_only: true,
    },
  };
}

export function hexToHsv255(hex: string): { hue: number; sat: number } {
  const clean = hex.replace("#", "");
  if (clean.length !== 6) return { hue: 200, sat: 235 };
  const r = parseInt(clean.slice(0, 2), 16) / 255;
  const g = parseInt(clean.slice(2, 4), 16) / 255;
  const b = parseInt(clean.slice(4, 6), 16) / 255;
  const mx = Math.max(r, g, b);
  const mn = Math.min(r, g, b);
  const d = mx - mn;
  let h = 0;
  if (d !== 0) {
    if (mx === r) h = ((g - b) / d + (g < b ? 6 : 0)) / 6;
    else if (mx === g) h = ((b - r) / d + 2) / 6;
    else h = ((r - g) / d + 4) / 6;
  }
  const s = mx === 0 ? 0 : d / mx;
  return { hue: Math.round(h * 255), sat: Math.round(s * 255) };
}

export function hsv255ToHex(hue: number, sat: number): string {
  const h = ((hue & 0xff) / 255) * 6;
  const s = Math.max(0, Math.min(255, sat)) / 255;
  const c = s;
  const x = c * (1 - Math.abs((h % 2) - 1));
  const m = 1 - c;
  let r = 0, g = 0, b = 0;
  if (h < 1) { r = c; g = x; }
  else if (h < 2) { r = x; g = c; }
  else if (h < 3) { g = c; b = x; }
  else if (h < 4) { g = x; b = c; }
  else if (h < 5) { r = x; b = c; }
  else { r = c; b = x; }
  const toHex = (v: number) => Math.round((v + m) * 255).toString(16).padStart(2, "0");
  return `#${toHex(r)}${toHex(g)}${toHex(b)}`;
}
