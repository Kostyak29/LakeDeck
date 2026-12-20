import React, { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  CropMode,
  DitherAlgorithm,
  OledConfig,
  OledMode,
  RgbConfig,
  RgbMode,
  WallpaperConfig,
} from "../types";
import { hexToHsv255, hsv255ToHex } from "../types";

interface Props {
  oled: OledConfig;
  rgb: RgbConfig;
  wallpaper: WallpaperConfig;
  ledCount: number;
  fwOutdatedMsg?: string | null;
  onChangeOled: (next: OledConfig) => void;
  onChangeRgb: (next: RgbConfig) => void;
  onChangeWallpaper: (next: WallpaperConfig) => void;
  onImportMedia: (path: string) => Promise<string>;
}

const RGB_PRESETS: { label: string; color1: string; color2: string }[] = [
  { label: "LAKE", color1: "#9b6dff", color2: "#4fd4ff" },
  { label: "CYBER", color1: "#ff2d95", color2: "#00f0ff" },
  { label: "SUNSET", color1: "#ff6b35", color2: "#ffd166" },
  { label: "MATRIX", color1: "#00ff7f", color2: "#00b341" },
  { label: "FIRE", color1: "#ff3b1f", color2: "#ffae00" },
  { label: "ICE", color1: "#4fd4ff", color2: "#c2e9fb" },
  { label: "WHITE", color1: "#ffffff", color2: "#cfd8ff" },
];

export const OledRgbStudio: React.FC<Props> = ({
  oled,
  rgb,
  wallpaper,
  ledCount,
  fwOutdatedMsg,
  onChangeOled,
  onChangeRgb,
  onChangeWallpaper,
  onImportMedia,
}) => {
  const [tab, setTab] = useState<"oled" | "rgb" | "wallpaper">("oled");

  const pickFile = async (filters: { name: string; extensions: string[] }[]) => {
    const p = await open({ multiple: false, filters });
    if (typeof p === "string") {
      return await onImportMedia(p);
    }
    return null;
  };

  const applyPrimaryHex = (hex: string) => {
    const hsv = hexToHsv255(hex);
    onChangeRgb({ ...rgb, color_hex: hex, hue: hsv.hue, sat: hsv.sat });
  };

  const applySecondaryHex = (hex: string) => {
    const hsv = hexToHsv255(hex);
    onChangeRgb({ ...rgb, color2_hex: hex, hue2: hsv.hue, sat2: hsv.sat });
  };

  const showBreatheCenter =
    rgb.mode === "breathing" || rgb.mode === "breathing_rainbow";
  const showEffectLength = rgb.mode === "knight" || rgb.mode === "comet";
  const showSecondary =
    rgb.mode === "dual_gradient" || rgb.reactive_flash;

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
      <div className="tab-bar">
        <button
          className={`tab-btn ${tab === "oled" ? "active" : ""}`}
          onClick={() => setTab("oled")}
        >
          OLED 128×64
        </button>
        <button
          className={`tab-btn ${tab === "rgb" ? "active" : ""}`}
          onClick={() => setTab("rgb")}
        >
          RGB RING ({ledCount})
        </button>
        <button
          className={`tab-btn ${tab === "wallpaper" ? "active" : ""}`}
          onClick={() => setTab("wallpaper")}
        >
          WALLPAPER
        </button>
      </div>

      {tab === "oled" && (
        <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
          <div className="form-grid" style={{ gridTemplateColumns: "1.1fr 1fr 1fr auto" }}>
            <div className="field">
              <label>Display Mode</label>
              <select
                value={oled.mode}
                onChange={(e) => onChangeOled({ ...oled, mode: e.target.value as OledMode })}
              >
                <option value="smart_grid">Smart 3×3 Grid</option>
                <option value="custom_text">Custom Text</option>
                <option value="media">Image / Animated GIF</option>
                <option value="screensaver">Screensaver</option>
              </select>
            </div>
            <div className="field">
              <label>Body Font</label>
              <select
                value={oled.font}
                onChange={(e) => onChangeOled({ ...oled, font: e.target.value })}
              >
                <option value="Press Start 2P">Press Start 2P</option>
                <option value="Jersey 15">Jersey 15</option>
              </select>
            </div>
            <div className="field">
              <label>Brightness ({oled.brightness}%)</label>
              <input
                type="range"
                min={5}
                max={100}
                value={oled.brightness}
                onChange={(e) => onChangeOled({ ...oled, brightness: Number(e.target.value) })}
              />
            </div>
            {(() => {
              const isImageMode = oled.mode === "media" || oled.mode === "screensaver";
              const currentDeg = isImageMode
                ? ((Math.round((oled.adjustments.rotation ?? 0) / 90) % 4) + 4) % 4 * 90
                : oled.flip
                  ? 180
                  : 0;
              return (
                <button
                  type="button"
                  className="small"
                  style={{
                    alignSelf: "flex-end",
                    minWidth: 74,
                    justifyContent: "center",
                    padding: "5px 10px",
                  }}
                  title={
                    isImageMode
                      ? "Rotate image 90° clockwise"
                      : "Flip OLED 180° (text mode)"
                  }
                  onClick={() => {
                    if (isImageMode) {
                      const nextDeg = (currentDeg + 90) % 360;
                      onChangeOled({
                        ...oled,
                        flip: false,
                        adjustments: { ...oled.adjustments, rotation: nextDeg },
                      });
                    } else {
                      onChangeOled({ ...oled, flip: !oled.flip });
                    }
                  }}
                >
                  <svg
                    width="14"
                    height="14"
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    strokeWidth="2.4"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    aria-hidden="true"
                    style={{ display: "block", flexShrink: 0 }}
                  >
                    <path d="M21 12a9 9 0 1 1-2.64-6.36" />
                    <polyline points="21 3 21 9 15 9" />
                  </svg>
                  <span>{currentDeg}°</span>
                </button>
              );
            })()}
          </div>

          {oled.mode === "smart_grid" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
              <div className="form-grid" style={{ gridTemplateColumns: "1.8fr 1fr" }}>
                <div className="field">
                  <label>Smart Grid Header (empty = current page/folder)</label>
                  <input
                    type="text"
                    value={oled.smart_grid_header ?? ""}
                    placeholder="{page}"
                    onChange={(e) => onChangeOled({ ...oled, smart_grid_header: e.target.value })}
                  />
                </div>
                <div className="field">
                  <label>Header Font</label>
                  <select
                    value={oled.smart_grid_header_font || "Press Start 2P"}
                    onChange={(e) =>
                      onChangeOled({ ...oled, smart_grid_header_font: e.target.value })
                    }
                  >
                    <option value="Press Start 2P">Press Start 2P</option>
                    <option value="Jersey 15">Jersey 15</option>
                  </select>
                </div>
              </div>
              <div className="row" style={{ gap: 5 }}>
                <span style={{ fontSize: 13, color: "var(--muted)" }}>Quick:</span>
                {[
                  { label: "Auto", val: "" },
                  { label: "{page}", val: "{page}" },
                  { label: "{profile}|{page}", val: "{profile}|{page}" },
                  { label: "{time}", val: "{page} {time}" },
                  { label: "LAKE 3x3", val: "LAKE 3x3" },
                ].map((tok) => (
                  <button
                    key={tok.label}
                    className="small preset-chip"
                    onClick={() => onChangeOled({ ...oled, smart_grid_header: tok.val })}
                  >
                    {tok.label}
                  </button>
                ))}
              </div>
            </div>
          )}

          {oled.mode === "custom_text" && (
            <div className="form-grid">
              <div className="field">
                <label>Yellow Header (0..15px)</label>
                <input
                  type="text"
                  value={oled.header}
                  onChange={(e) => onChangeOled({ ...oled, header: e.target.value })}
                />
              </div>
              {[0, 1, 2].map((i) => (
                <div className="field" key={i}>
                  <label>Blue Line {i + 1}</label>
                  <input
                    type="text"
                    value={oled.lines[i] ?? ""}
                    onChange={(e) => {
                      const next: [string, string, string] = [...oled.lines] as [string, string, string];
                      next[i] = e.target.value;
                      onChangeOled({ ...oled, lines: next });
                    }}
                  />
                </div>
              ))}
            </div>
          )}

          {(oled.mode === "media" || oled.mode === "screensaver") && (
            <>
              <div className="row">
                <button
                  className="small"
                  onClick={async () => {
                    const res = await pickFile([
                      { name: "Images & GIF", extensions: ["png", "jpg", "jpeg", "webp", "svg", "gif", "bmp"] },
                    ]);
                    if (res) {
                      if (oled.mode === "screensaver") {
                        onChangeOled({ ...oled, screensaver_media_path: res });
                      } else {
                        onChangeOled({ ...oled, media_path: res });
                      }
                    }
                  }}
                >
                  Choose Image / GIF
                </button>
                <button
                  className="small danger"
                  onClick={() =>
                    oled.mode === "screensaver"
                      ? onChangeOled({ ...oled, screensaver_media_path: null })
                      : onChangeOled({ ...oled, media_path: null })
                  }
                >
                  Clear
                </button>
                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={oled.adjustments.invert}
                    onChange={(e) =>
                      onChangeOled({
                        ...oled,
                        adjustments: { ...oled.adjustments, invert: e.target.checked },
                      })
                    }
                  />
                  Invert
                </label>
                <label className="check-label" title="Fit image strictly into the bottom blue zone (y = 16..63)">
                  <input
                    type="checkbox"
                    checked={oled.adjustments.blue_zone_only ?? true}
                    onChange={(e) =>
                      onChangeOled({
                        ...oled,
                        adjustments: { ...oled.adjustments, blue_zone_only: e.target.checked },
                      })
                    }
                  />
                  Blue Zone Only
                </label>
              </div>
              <div className="form-grid">
                <div className="field">
                  <label>Dithering</label>
                  <select
                    value={oled.adjustments.dither}
                    onChange={(e) =>
                      onChangeOled({
                        ...oled,
                        adjustments: { ...oled.adjustments, dither: e.target.value as DitherAlgorithm },
                      })
                    }
                  >
                    <option value="floyd_steinberg">Floyd-Steinberg</option>
                    <option value="atkinson">Atkinson</option>
                    <option value="threshold">Threshold</option>
                    <option value="none">None</option>
                  </select>
                </div>
                <div className="field">
                  <label>Crop Fit</label>
                  <select
                    value={oled.adjustments.crop_mode}
                    onChange={(e) =>
                      onChangeOled({
                        ...oled,
                        adjustments: { ...oled.adjustments, crop_mode: e.target.value as CropMode },
                      })
                    }
                  >
                    <option value="contain">Contain</option>
                    <option value="cover">Cover</option>
                    <option value="stretch">Stretch</option>
                  </select>
                </div>
                <div className="field">
                  <label>Threshold ({oled.adjustments.threshold})</label>
                  <input
                    type="range"
                    min={16}
                    max={240}
                    value={oled.adjustments.threshold}
                    onChange={(e) =>
                      onChangeOled({
                        ...oled,
                        adjustments: { ...oled.adjustments, threshold: Number(e.target.value) },
                      })
                    }
                  />
                </div>
                <div className="field">
                  <label>Contrast ({oled.adjustments.contrast})</label>
                  <input
                    type="range"
                    min={-80}
                    max={80}
                    value={oled.adjustments.contrast}
                    onChange={(e) =>
                      onChangeOled({
                        ...oled,
                        adjustments: { ...oled.adjustments, contrast: Number(e.target.value) },
                      })
                    }
                  />
                </div>
              </div>
            </>
          )}

          <div
            className="form-grid"
            style={{
              gridTemplateColumns: "auto 1fr 1fr auto auto",
              paddingTop: 6,
              borderTop: "1px solid var(--border)",
              alignItems: "end",
            }}
          >
            <label className="check-label" style={{ paddingBottom: 4 }}>
              <input
                type="checkbox"
                checked={oled.feedback_overlay}
                onChange={(e) => onChangeOled({ ...oled, feedback_overlay: e.target.checked })}
              />
              Press Toast
            </label>
            <div className="field">
              <label>Folder/Page ({oled.nav_feedback_duration_ms ?? 400} ms)</label>
              <input
                type="range"
                min={150}
                max={1500}
                step={50}
                value={oled.nav_feedback_duration_ms ?? 400}
                onChange={(e) =>
                  onChangeOled({ ...oled, nav_feedback_duration_ms: Number(e.target.value) })
                }
              />
            </div>
            <div className="field">
              <label>Action Toast ({oled.feedback_duration_ms ?? 650} ms)</label>
              <input
                type="range"
                min={150}
                max={2500}
                step={50}
                value={oled.feedback_duration_ms ?? 650}
                onChange={(e) =>
                  onChangeOled({ ...oled, feedback_duration_ms: Number(e.target.value) })
                }
              />
            </div>
            <label style={{ fontSize: 13, color: "var(--muted)" }}>
              SS(s)
              <input
                type="number"
                min={0}
                style={{ width: 62, marginLeft: 4 }}
                value={oled.screensaver_timeout_s}
                onChange={(e) =>
                  onChangeOled({ ...oled, screensaver_timeout_s: Number(e.target.value) || 0 })
                }
              />
            </label>
          </div>
        </div>
      )}

      {tab === "rgb" && (
        <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
          {fwOutdatedMsg && (
            <div
              style={{
                padding: "6px 10px",
                borderRadius: 6,
                border: "1px solid var(--oled-yellow)",
                background: "rgba(255, 216, 77, 0.1)",
                color: "var(--oled-yellow)",
                fontSize: 14,
              }}
            >
              {fwOutdatedMsg}
            </div>
          )}
          <div className="row" style={{ justifyContent: "space-between" }}>
            <div className="row" style={{ gap: 10 }}>
              <label className="check-label">
                <input
                  type="checkbox"
                  checked={rgb.enabled}
                  onChange={(e) => onChangeRgb({ ...rgb, enabled: e.target.checked })}
                />
                Enabled
              </label>
              <div className="row" style={{ gap: 4 }}>
                {RGB_PRESETS.map((pr) => (
                  <button
                    key={pr.label}
                    className="small preset-chip"
                    onClick={() => {
                      const h1 = hexToHsv255(pr.color1);
                      const h2 = hexToHsv255(pr.color2);
                      onChangeRgb({
                        ...rgb,
                        enabled: true,
                        color_hex: pr.color1,
                        hue: h1.hue,
                        sat: h1.sat,
                        color2_hex: pr.color2,
                        hue2: h2.hue,
                        sat2: h2.sat,
                      });
                    }}
                  >
                    <span className="preset-dot" style={{ background: pr.color1 }} />
                    {pr.label}
                  </button>
                ))}
              </div>
            </div>
            <div className="row" style={{ gap: 6 }}>
              <label style={{ fontSize: 13, color: "var(--muted)" }}>C1</label>
              <input
                type="color"
                value={rgb.color_hex}
                onChange={(e) => applyPrimaryHex(e.target.value)}
                title="Primary Color"
              />
              {showSecondary && (
                <>
                  <label style={{ fontSize: 13, color: "var(--muted)" }}>C2</label>
                  <input
                    type="color"
                    value={rgb.color2_hex || "#4fd4ff"}
                    onChange={(e) => applySecondaryHex(e.target.value)}
                    title="Secondary / Flash Color"
                  />
                </>
              )}
            </div>
          </div>

          <div className="form-grid" style={{ gridTemplateColumns: "1.2fr 1fr 1fr" }}>
            <div className="field">
              <label>Animation Mode</label>
              <select
                value={rgb.mode}
                onChange={(e) => onChangeRgb({ ...rgb, mode: e.target.value as RgbMode })}
              >
                <option value="static">Static</option>
                <option value="breathing">Breathing</option>
                <option value="swirl">Swirl</option>
                <option value="rainbow">Rainbow</option>
                <option value="breathing_rainbow">Breathing Rainbow</option>
                <option value="knight">Knight Scanner</option>
                <option value="dual_gradient">Dual Gradient</option>
                <option value="comet">Comet Trail</option>
              </select>
            </div>
            <div className="field">
              <label>Speed ({rgb.speed ?? 3} / 10)</label>
              <input
                type="range"
                min={1}
                max={10}
                value={rgb.speed ?? 3}
                onChange={(e) => onChangeRgb({ ...rgb, speed: Number(e.target.value) })}
              />
            </div>
            <div className="field">
              <label>Brightness ({rgb.val} / 220 max USB)</label>
              <input
                type="range"
                min={5}
                max={220}
                value={Math.min(220, rgb.val)}
                onChange={(e) => onChangeRgb({ ...rgb, val: Number(e.target.value) })}
              />
            </div>
          </div>

          <div className="form-grid" style={{ gridTemplateColumns: "1fr 1fr 1fr" }}>
            <div className="field">
              <label>Hue ({rgb.hue})</label>
              <input
                className="hue-slider"
                type="range"
                min={0}
                max={255}
                value={rgb.hue}
                onChange={(e) => {
                  const hue = Number(e.target.value);
                  onChangeRgb({ ...rgb, hue, color_hex: hsv255ToHex(hue, rgb.sat) });
                }}
              />
            </div>
            <div className="field">
              <label>Saturation ({rgb.sat})</label>
              <input
                type="range"
                min={0}
                max={255}
                value={rgb.sat}
                onChange={(e) => {
                  const sat = Number(e.target.value);
                  onChangeRgb({ ...rgb, sat, color_hex: hsv255ToHex(rgb.hue, sat) });
                }}
              />
            </div>
            {showBreatheCenter && (
              <div className="field">
                <label>Breathe Curve ({((rgb.breathe_center ?? 14) / 10).toFixed(1)})</label>
                <input
                  type="range"
                  min={10}
                  max={27}
                  value={rgb.breathe_center ?? 14}
                  onChange={(e) =>
                    onChangeRgb({ ...rgb, breathe_center: Number(e.target.value) })
                  }
                />
              </div>
            )}
            {showEffectLength && (
              <div className="field">
                <label>Tail / Width ({rgb.effect_length ?? 4} LEDs)</label>
                <input
                  type="range"
                  min={1}
                  max={12}
                  value={rgb.effect_length ?? 4}
                  onChange={(e) =>
                    onChangeRgb({ ...rgb, effect_length: Number(e.target.value) })
                  }
                />
              </div>
            )}
          </div>

          <div className="row" style={{ gap: 18 }}>
            <label className="check-label">
              <input
                type="checkbox"
                checked={!!rgb.reverse}
                onChange={(e) => onChangeRgb({ ...rgb, reverse: e.target.checked })}
              />
              Reverse Direction
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={!!rgb.reactive_flash}
                onChange={(e) => onChangeRgb({ ...rgb, reactive_flash: e.target.checked })}
              />
              Reactive Key Flash (uses C2)
            </label>
          </div>
        </div>
      )}

      {tab === "wallpaper" && (
        <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
          <label className="check-label">
            <input
              type="checkbox"
              checked={wallpaper.enabled}
              onChange={(e) => onChangeWallpaper({ ...wallpaper, enabled: e.target.checked })}
            />
            Slice wallpaper across 3×3 key grid
          </label>
          <div className="row">
            <button
              className="small primary"
              onClick={async () => {
                const res = await pickFile([
                  { name: "Wallpaper Image", extensions: ["png", "jpg", "jpeg", "webp", "svg", "gif"] },
                ]);
                if (res) {
                  onChangeWallpaper({ ...wallpaper, enabled: true, image_path: res });
                }
              }}
            >
              Pick Image
            </button>
            <button
              className="small danger"
              onClick={() => onChangeWallpaper({ ...wallpaper, enabled: false, image_path: null })}
            >
              Clear
            </button>
          </div>
          <div style={{ fontSize: 14, color: "var(--muted)", wordBreak: "break-all" }}>
            {wallpaper.image_path ? wallpaper.image_path.split(/[\\/]/).pop() : "No wallpaper set for this page"}
          </div>
        </div>
      )}
    </div>
  );
};
