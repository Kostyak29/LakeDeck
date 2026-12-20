import React, { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  ActionInstance,
  CropMode,
  DitherAlgorithm,
  EncoderConfig,
  EncoderHoldMode,
  FullUiSnapshot,
  OledConfig,
  RgbConfig,
  SelectionTarget,
  TextAlignVertical,
  VisualConfig,
  WallpaperConfig,
} from "../types";
import { HotkeyRecorder } from "./HotkeyRecorder";
import { OledRgbStudio } from "./OledRgbStudio";
import { PanelArrow, handleCollapsibleHeaderClick } from "./PanelArrow";
import { api } from "../api";

interface Props {
  snap: FullUiSnapshot;
  selection: SelectionTarget;
  onUpdateAction: (contextId: string, action: ActionInstance) => void;
  onUpdateFolder: (slotIndex: number, name: string, visual: VisualConfig) => void;
  onUpdateEncoder: (enc: EncoderConfig) => void;
  onUpdateOled: (oled: OledConfig) => void;
  onUpdateRgb: (rgb: RgbConfig) => void;
  onUpdateWallpaper: (wp: WallpaperConfig) => void;
  onClearSlot: (slotIndex: number) => void;
  onTestSlot: (slotIndex: number) => void;
  onImportMedia: (path: string) => Promise<string>;
  onAddPage: () => void;
  onToast: (msg: string, isErr?: boolean) => void;
  panelDragHandle?: React.ReactNode;
  collapsed?: boolean;
  onToggleCollapse?: () => void;
  collapseArrow?: string;
  expandArrow?: string;
  verticalStrip?: boolean;
  summaryLabel?: string;
}

export const PropertyInspector: React.FC<Props> = ({
  snap,
  selection,
  onUpdateAction,
  onUpdateFolder,
  onUpdateEncoder,
  onUpdateOled,
  onUpdateRgb,
  onUpdateWallpaper,
  onClearSlot,
  onTestSlot,
  onImportMedia,
  onAddPage,
  onToast,
  panelDragHandle,
  collapsed = false,
  onToggleCollapse,
  collapseArrow = "▼",
  expandArrow = "▲",
  verticalStrip = false,
  summaryLabel = "INSPECTOR",
}) => {
  const [encTab, setEncTab] = useState<"left" | "right" | "press">("left");
  const [multiTab, setMultiTab] = useState<"steps_a" | "steps_b">("steps_a");
  const [slotTab, setSlotTab] = useState<"action" | "visual" | "long">("action");

  if (collapsed) {
    return (
      <button
        type="button"
        className={`panel-collapsed-tab ${verticalStrip ? "vertical" : "horizontal"}`}
        onClick={onToggleCollapse}
        title="Show Inspector panel"
      >
        <span className="panel-collapsed-arrow">
          <PanelArrow dir={expandArrow} />
        </span>
        <span className="panel-collapsed-label">
          {verticalStrip ? "INSPECTOR" : summaryLabel}
        </span>
      </button>
    );
  }

  const collapseBtn = onToggleCollapse ? (
    <button
      type="button"
      className="small panel-collapse-btn"
      onClick={onToggleCollapse}
      title="Hide Inspector panel"
      aria-label="Hide Inspector panel"
    >
      <PanelArrow dir={collapseArrow} />
    </button>
  ) : null;

  const headerProps = onToggleCollapse
    ? {
        className: "inspector-header collapsible-header",
        onClick: (e: React.MouseEvent) => handleCollapsibleHeaderClick(e, onToggleCollapse),
        title: "Click header to hide Inspector panel",
      }
    : { className: "inspector-header" };

  const activeProfile = snap.active_profile;
  const activePage = activeProfile.pages[snap.active_page_index];

  if (selection.kind === "oled_rgb") {
    return (
      <section className="inspector">
        <div {...headerProps}>
          <div className="inspector-header-left">
            {panelDragHandle}
            <span className="section-title inspector-header-title" style={{ fontSize: 10, color: "var(--oled-blue)" }}>
              OLED / RGB / WALLPAPER STUDIO
            </span>
          </div>
          {collapseBtn && <div className="inspector-header-right">{collapseBtn}</div>}
        </div>
        <div className="inspector-single">
          <OledRgbStudio
            oled={activeProfile.oled}
            rgb={activeProfile.rgb}
            wallpaper={activePage.wallpaper}
            ledCount={snap.state.settings.led_count}
            fwOutdatedMsg={
              snap.device.real_connected &&
              !snap.device.info.is_virtual &&
              (snap.device.info.fw_major < 1 ||
                (snap.device.info.fw_major === 1 && snap.device.info.fw_minor < 2))
                ? `Firmware v${snap.device.info.fw_major}.${snap.device.info.fw_minor} detected — update to v1.2 (Settings → FIRMWARE ZIP, then replug USB once) for Speed, Reverse, Knight, Dual Gradient, Comet & Reactive Flash.`
                : null
            }
            onChangeOled={onUpdateOled}
            onChangeRgb={onUpdateRgb}
            onChangeWallpaper={onUpdateWallpaper}
            onImportMedia={onImportMedia}
          />
        </div>
      </section>
    );
  }

  if (selection.kind === "encoder") {
    const enc = activeProfile.encoder;
    if (enc.plugin_action && enc.plugin_action.plugin_uuid) {
      const pAct = enc.plugin_action;
      const piUrl = `http://127.0.0.1:${snap.http_port}/pi/${pAct.plugin_uuid}/${pAct.id}`;
      return (
        <section className="inspector">
          <div {...headerProps}>
            <div className="row" style={{ gap: 8 }}>
              {panelDragHandle}
              <span className="section-title" style={{ fontSize: 10, color: "var(--accent-bright)" }}>
                EC11 ENCODER — PLUGIN: {pAct.name}
              </span>
            </div>
            <div className="inspector-header-right">
              <button
                className="small danger"
                onClick={() => onUpdateEncoder({ ...enc, plugin_action: null })}
              >
                Detach Plugin
              </button>
              {collapseBtn}
            </div>
          </div>
          <div className="inspector-single">
            <iframe className="pi-iframe" src={piUrl} title="Encoder Plugin PI" />
          </div>
        </section>
      );
    }
    const target = enc[encTab];
    return (
      <section className="inspector">
        <div {...headerProps}>
          <div className="row">
            {panelDragHandle}
            <span className="section-title" style={{ fontSize: 10, color: "var(--accent-bright)" }}>
              EC11 ENCODER
            </span>
            {(["left", "right", "press"] as const).map((t) => (
              <button
                key={t}
                className={`small ${encTab === t ? "primary" : ""}`}
                onClick={() => setEncTab(t)}
              >
                {t.toUpperCase()}
              </button>
            ))}
          </div>
          <div className="inspector-header-right">
            <input
              type="text"
              style={{ width: 160 }}
              value={enc.label}
              onChange={(e) => onUpdateEncoder({ ...enc, label: e.target.value })}
              placeholder="Knob label"
            />
            {collapseBtn}
          </div>
        </div>
        <div className="inspector-single">
          {target ? (
            <ActionSettingsForm
              action={target}
              snap={snap}
              multiTab={multiTab}
              setMultiTab={setMultiTab}
              onChange={(next) => onUpdateEncoder({ ...enc, [encTab]: next })}
              onImportMedia={onImportMedia}
              onAddPage={onAddPage}
              onToast={onToast}
            />
          ) : (
            <div style={{ color: "var(--muted)" }}>
              No action assigned to {encTab}. Drop an encoder-compatible action here.
            </div>
          )}
        </div>
      </section>
    );
  }

  const hs = snap.effective_slots[selection.index];
  if (!hs || hs.slot.kind === "empty") {
    return (
      <section className="inspector">
        <div {...headerProps}>
          <div className="inspector-header-left">
            {panelDragHandle}
            <span className="section-title inspector-header-title" style={{ fontSize: 10, color: "var(--muted)" }}>
              KEY K{selection.index + 1} — EMPTY
            </span>
          </div>
          {collapseBtn && <div className="inspector-header-right">{collapseBtn}</div>}
        </div>
        <div className="inspector-single" style={{ color: "var(--muted)", display: "flex", alignItems: "center" }}>
          Drag any action or third-party plugin from the right sidebar onto K{selection.index + 1}, or right-click to create a Folder.
        </div>
      </section>
    );
  }

  if (hs.slot.kind === "folder") {
    const folder = hs.slot.folder;
    return (
      <section className="inspector">
        <div {...headerProps}>
          <div className="row" style={{ gap: 8 }}>
            {panelDragHandle}
            <span className="section-title" style={{ fontSize: 10, color: "var(--oled-yellow)" }}>
              FOLDER: {folder.name}
            </span>
          </div>
          <div className="inspector-header-right">
            <button className="small danger" onClick={() => onClearSlot(hs.index)}>
              Delete Folder
            </button>
            {collapseBtn}
          </div>
        </div>
        <div className="inspector-body">
          <VisualEditor
            visual={folder.visual}
            onChange={(vis) => onUpdateFolder(hs.index, vis.title || folder.name, vis)}
            onImportMedia={onImportMedia}
          />
          <div className="card-box">
            <div className="field">
              <label>Folder Name</label>
              <input
                type="text"
                value={folder.name}
                onChange={(e) =>
                  onUpdateFolder(hs.index, e.target.value, { ...folder.visual, title: e.target.value })
                }
              />
            </div>
            <div style={{ marginTop: 10, color: "var(--muted)", fontSize: 15 }}>
              Double-click this key on the canvas to enter the folder. Slot K1 inside is automatically reserved as Back.
            </div>
          </div>
        </div>
      </section>
    );
  }

  const action = hs.slot.action;
  const activeVisual = action.states[action.active_state] ?? action.states[0];

  const updateVisual = (nextVis: VisualConfig) => {
    const states: [VisualConfig, VisualConfig] = [action.states[0], action.states[1]];
    states[action.active_state] = nextVis;
    onUpdateAction(action.id, { ...action, states });
  };

  return (
    <section className="inspector">
      <div {...headerProps}>
        <div className="inspector-header-left">
          {panelDragHandle}
          <span
            className="section-title inspector-header-title"
            style={{ fontSize: 10, color: "var(--oled-yellow)" }}
          >
            K{hs.index + 1}: {action.name.toUpperCase()}
          </span>
          <div className="tab-bar">
            <button
              className={`tab-btn ${slotTab === "action" ? "active" : ""}`}
              onClick={() => setSlotTab("action")}
            >
              {action.plugin_uuid ? "PLUGIN UI" : "ACTION"}
            </button>
            <button
              className={`tab-btn ${slotTab === "visual" ? "active" : ""}`}
              onClick={() => setSlotTab("visual")}
            >
              VISUAL
            </button>
            {!action.plugin_uuid && (
              <button
                className={`tab-btn ${slotTab === "long" ? "active" : ""}`}
                onClick={() => setSlotTab("long")}
              >
                LONG PRESS
              </button>
            )}
          </div>
        </div>
        <div className="inspector-header-right">
          <button
            className={`small ${action.active_state === 0 ? "primary" : ""}`}
            onClick={() => onUpdateAction(action.id, { ...action, active_state: 0 })}
          >
            S0
          </button>
          <button
            className={`small ${action.active_state === 1 ? "primary" : ""}`}
            onClick={() => onUpdateAction(action.id, { ...action, active_state: 1 })}
          >
            S1
          </button>
          <button className="small ok" onClick={() => onTestSlot(hs.index)}>
            ▶ TEST
          </button>
          {!hs.is_auto_back && (
            <button className="small danger" onClick={() => onClearSlot(hs.index)}>
              CLEAR
            </button>
          )}
          {collapseBtn}
        </div>
      </div>

      <div className="inspector-single">
        {slotTab === "visual" ? (
          <VisualEditor
            visual={activeVisual}
            onChange={updateVisual}
            onImportMedia={onImportMedia}
          />
        ) : action.plugin_uuid ? (
          <iframe
            key={action.id}
            className="pi-iframe"
            src={`http://127.0.0.1:${snap.http_port}/pi/${action.plugin_uuid}/${action.id}`}
            title={`PI-${action.id}`}
          />
        ) : slotTab === "long" ? (
          <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
              <span style={{ color: "var(--accent-bright)" }}>
                Long Press Action (&gt;= {snap.state.settings.long_press_ms} ms)
              </span>
              {action.long_press ? (
                <div className="row" style={{ gap: 6 }}>
                  <button
                    type="button"
                    className="small ok"
                    onClick={() =>
                      api
                        .triggerSlotLongTest(hs.index)
                        .catch((e) => onToast(String(e), true))
                    }
                  >
                    ▶ TEST LONG
                  </button>
                  <button
                    type="button"
                    className="small danger"
                    onClick={() => onUpdateAction(action.id, { ...action, long_press: null })}
                  >
                    Disable Long Press
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  className="small primary"
                  onClick={() => {
                    const isRgb = action.action_uuid === "builtin.hardware_rgb";
                    const isOled = action.action_uuid === "builtin.hardware_oled";
                    const defUuid = isRgb
                      ? "builtin.hardware_rgb"
                      : isOled
                        ? "builtin.hardware_oled"
                        : "builtin.hotkey";
                    const desc = snap.builtin_actions.find((d) => d.uuid === defUuid);
                    const defSettings = isRgb
                      ? { command: "brightness_delta", mode: "breathing", delta: 20 }
                      : isOled
                        ? { command: "brightness_delta", delta: 15 }
                        : desc
                          ? { ...desc.default_settings }
                          : { combo: "CmdOrCtrl+Shift+A" };
                    onUpdateAction(action.id, {
                      ...action,
                      long_press: {
                        ...action,
                        id: crypto.randomUUID(),
                        plugin_uuid: null,
                        long_press: null,
                        action_uuid: defUuid,
                        name: desc?.name ?? "Long Press Action",
                        active_state: 0,
                        settings: defSettings,
                      },
                    });
                  }}
                >
                  Enable Long Press
                </button>
              )}
            </div>
            {action.long_press && (() => {
              const lp = action.long_press;
              const lpCatalog = snap.builtin_actions.filter((d) => d.uuid !== "builtin.folder");
              const grouped = Array.from(
                lpCatalog.reduce((map, d) => {
                  const arr = map.get(d.category) ?? [];
                  arr.push(d);
                  map.set(d.category, arr);
                  return map;
                }, new Map<string, typeof lpCatalog>())
              );
              return (
                <>
                  <div className="field">
                    <label>Action Type</label>
                    <select
                      value={lp.action_uuid}
                      onChange={(e) => {
                        const nextDesc = lpCatalog.find((d) => d.uuid === e.target.value);
                        if (!nextDesc) return;
                        onUpdateAction(action.id, {
                          ...action,
                          long_press: {
                            ...lp,
                            plugin_uuid: null,
                            action_uuid: nextDesc.uuid,
                            name: nextDesc.name,
                            active_state: 0,
                            settings: { ...nextDesc.default_settings },
                            long_press: null,
                          },
                        });
                      }}
                    >
                      {grouped.map(([cat, items]) => (
                        <optgroup key={cat} label={cat}>
                          {items.map((item) => (
                            <option key={item.uuid} value={item.uuid}>
                              {item.name}
                            </option>
                          ))}
                        </optgroup>
                      ))}
                    </select>
                  </div>
                  <ActionSettingsForm
                    action={lp}
                    snap={snap}
                    multiTab={multiTab}
                    setMultiTab={setMultiTab}
                    onChange={(nextLp) => onUpdateAction(action.id, { ...action, long_press: nextLp })}
                    onImportMedia={onImportMedia}
                    onAddPage={onAddPage}
                    onToast={onToast}
                  />
                </>
              );
            })()}
          </div>
        ) : (
          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            <ActionSettingsForm
              action={action}
              snap={snap}
              multiTab={multiTab}
              setMultiTab={setMultiTab}
              onChange={(next) => onUpdateAction(action.id, next)}
              onImportMedia={onImportMedia}
              onAddPage={onAddPage}
              onToast={onToast}
            />
            {!hs.is_auto_back && (
              <EncoderHoldSelector
                action={action}
                onChange={(mode) => onUpdateAction(action.id, { ...action, encoder_hold: mode })}
              />
            )}
          </div>
        )}
      </div>
    </section>
  );
};

const VisualEditor: React.FC<{
  visual: VisualConfig;
  onChange: (v: VisualConfig) => void;
  onImportMedia: (path: string) => Promise<string>;
}> = ({ visual, onChange, onImportMedia }) => {
  const handlePickImage = async () => {
    const p = await open({
      multiple: false,
      filters: [{ name: "Images / SVG / GIF", extensions: ["png", "jpg", "jpeg", "webp", "svg", "gif", "bmp"] }],
    });
    if (typeof p === "string") {
      const saved = await onImportMedia(p);
      onChange({ ...visual, image_path: saved });
    }
  };

  return (
    <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 6 }}>
      <div className="form-grid" style={{ gridTemplateColumns: "1fr 1fr" }}>
        <div className="field">
          <label>Title (OLED + Key)</label>
          <input
            type="text"
            value={visual.title}
            onChange={(e) => onChange({ ...visual, title: e.target.value })}
          />
        </div>
        <div className="field">
          <label>Font</label>
          <select
            value={visual.font}
            onChange={(e) => onChange({ ...visual, font: e.target.value })}
          >
            <option value="Press Start 2P">Press Start 2P</option>
            <option value="Jersey 15">Jersey 15</option>
          </select>
        </div>
      </div>

      <div className="row">
        <div className="field" style={{ width: 62 }}>
          <label>Size</label>
          <input
            type="number"
            min={10}
            max={48}
            value={visual.font_size}
            onChange={(e) => onChange({ ...visual, font_size: Number(e.target.value) || 18 })}
          />
        </div>
        <div className="field" style={{ width: 88 }}>
          <label>Align</label>
          <select
            value={visual.text_align}
            onChange={(e) => onChange({ ...visual, text_align: e.target.value as TextAlignVertical })}
          >
            <option value="top">Top</option>
            <option value="middle">Middle</option>
            <option value="bottom">Bottom</option>
          </select>
        </div>
        <div className="field">
          <label>Text</label>
          <input
            type="color"
            value={visual.text_color}
            onChange={(e) => onChange({ ...visual, text_color: e.target.value })}
          />
        </div>
        <div className="field">
          <label>Stroke</label>
          <input
            type="color"
            value={visual.stroke_color}
            onChange={(e) => onChange({ ...visual, stroke_color: e.target.value })}
          />
        </div>
        <div className="field">
          <label>BG</label>
          <input
            type="color"
            value={visual.bg_color}
            onChange={(e) => onChange({ ...visual, bg_color: e.target.value })}
          />
        </div>
      </div>

      <div className="row">
        <button className="small" onClick={handlePickImage}>IMG / GIF</button>
        {visual.image_path && (
          <button
            className="small danger"
            onClick={() => onChange({ ...visual, image_path: null })}
          >
            No Img
          </button>
        )}
        <label className="check-label" style={{ fontSize: 14 }}>
          <input
            type="checkbox"
            checked={visual.show_title}
            onChange={(e) => onChange({ ...visual, show_title: e.target.checked })}
          />
          Show Title
        </label>
        <select
          style={{ width: 108 }}
          value={visual.adjustments.crop_mode}
          onChange={(e) =>
            onChange({
              ...visual,
              adjustments: { ...visual.adjustments, crop_mode: e.target.value as CropMode },
            })
          }
          title="Crop / Fit Mode"
        >
          <option value="contain">Contain</option>
          <option value="cover">Cover</option>
          <option value="stretch">Stretch</option>
        </select>
        <select
          style={{ width: 112 }}
          value={visual.adjustments.dither}
          onChange={(e) =>
            onChange({
              ...visual,
              adjustments: { ...visual.adjustments, dither: e.target.value as DitherAlgorithm },
            })
          }
          title="1-bit OLED Dithering"
        >
          <option value="floyd_steinberg">Floyd-St.</option>
          <option value="atkinson">Atkinson</option>
          <option value="threshold">Threshold</option>
          <option value="none">None</option>
        </select>
      </div>
    </div>
  );
};

const ENCODER_HOLD_LABELS: Record<Exclude<EncoderHoldMode, "auto">, string> = {
  none: "Off (Instant Press)",
  rgb_brightness: "RGB Brightness",
  rgb_speed: "RGB Speed",
  rgb_hue: "RGB Hue",
  rgb_saturation: "RGB Saturation",
  rgb_mode: "RGB Mode",
  oled_brightness: "OLED Brightness",
  oled_mode: "OLED Mode",
  system_volume: "System Volume",
  media_track: "Media Prev / Next",
  page: "Switch Page",
  profile: "Switch Profile",
  sound_volume: "Soundboard Volume",
};

function resolveAutoEncoderHoldLabel(action: ActionInstance): string {
  const cmd = action.settings?.command;
  switch (action.action_uuid) {
    case "builtin.hardware_rgb":
      if (cmd === "set_mode" || cmd === "cycle_mode") return "RGB Mode";
      if (cmd === "speed_delta") return "RGB Speed";
      if (cmd === "hue_delta") return "RGB Hue";
      if (cmd === "sat_delta") return "RGB Saturation";
      return "RGB Brightness";
    case "builtin.hardware_oled":
      return cmd === "cycle_mode" ? "OLED Mode" : "OLED Brightness";
    case "builtin.media":
      return cmd === "play_pause" || cmd === "next" || cmd === "prev"
        ? "Media Prev / Next"
        : "System Volume";
    case "builtin.switch_page":
      return "Switch Page";
    case "builtin.switch_profile":
      return "Switch Profile";
    case "builtin.soundboard":
      return action.settings?.stop_all ? "Off" : "Soundboard Volume";
    default:
      return "Off";
  }
}

const EncoderHoldSelector: React.FC<{
  action: ActionInstance;
  onChange: (mode: EncoderHoldMode) => void;
}> = ({ action, onChange }) => {
  const val: EncoderHoldMode = action.encoder_hold ?? "auto";
  const autoLbl = resolveAutoEncoderHoldLabel(action);
  const active = val === "auto" ? autoLbl !== "Off" : val !== "none";
  return (
    <div
      className="card-box row"
      style={{ justifyContent: "space-between", gap: 10, padding: "7px 10px" }}
    >
      <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
        <span style={{ fontSize: 14, color: active ? "var(--oled-blue)" : "var(--muted)" }}>
          Hold Key + Turn EC11 Encoder
        </span>
        <span style={{ fontSize: 12, color: "var(--muted)" }}>
          {active
            ? "Hold this key and twist the knob to adjust live (skips click on release)"
            : "Pick any parameter to adjust with EC11 while holding this key"}
        </span>
      </div>
      <select
        style={{ width: 210 }}
        value={val}
        onChange={(e) => onChange(e.target.value as EncoderHoldMode)}
      >
        <option value="auto">Auto ({autoLbl})</option>
        {(Object.keys(ENCODER_HOLD_LABELS) as Exclude<EncoderHoldMode, "auto">[]).map((k) => (
          <option key={k} value={k}>
            {ENCODER_HOLD_LABELS[k]}
          </option>
        ))}
      </select>
    </div>
  );
};

const ActionSettingsForm: React.FC<{
  action: ActionInstance;
  snap: FullUiSnapshot;
  multiTab: "steps_a" | "steps_b";
  setMultiTab: (t: "steps_a" | "steps_b") => void;
  onChange: (next: ActionInstance) => void;
  onImportMedia: (path: string) => Promise<string>;
  onAddPage: () => void;
  onToast: (msg: string, isErr?: boolean) => void;
}> = ({ action, snap, multiTab, setMultiTab, onChange, onImportMedia, onAddPage, onToast }) => {
  const s = action.settings || {};
  const patch = (obj: Record<string, any>) => onChange({ ...action, settings: { ...s, ...obj } });

  switch (action.action_uuid) {
    case "builtin.hotkey":
      return (
        <div className="card-box">
          <div className="field">
            <label>Key Combination</label>
            <HotkeyRecorder value={s.combo || ""} onChange={(combo) => patch({ combo })} />
          </div>
          <div style={{ fontSize: 13, color: "var(--muted)", marginTop: 6 }}>
            On macOS, grant Accessibility permission in System Settings to synthesize global hotkeys.
          </div>
        </div>
      );

    case "builtin.text":
      return (
        <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
          <div className="field">
            <label>Text to Type</label>
            <textarea
              rows={2}
              value={s.text || ""}
              onChange={(e) => patch({ text: e.target.value })}
            />
          </div>
          <div className="row">
            <label style={{ fontSize: 15, color: "var(--muted)" }}>
              Delay (ms/char):
              <input
                type="number"
                min={0}
                max={200}
                style={{ width: 68, marginLeft: 6 }}
                value={s.delay_ms ?? 10}
                onChange={(e) => patch({ delay_ms: Number(e.target.value) || 0 })}
              />
            </label>
            <label className="check-label">
              <input
                type="checkbox"
                checked={!!s.press_enter}
                onChange={(e) => patch({ press_enter: e.target.checked })}
              />
              Press Enter at end
            </label>
          </div>
        </div>
      );

    case "builtin.open_app":
      return (
        <div className="card-box form-grid">
          <div className="field">
            <label>App / Executable Path</label>
            <input type="text" value={s.path || ""} onChange={(e) => patch({ path: e.target.value })} />
          </div>
          <div className="field">
            <label>Arguments</label>
            <input type="text" value={s.args || ""} onChange={(e) => patch({ args: e.target.value })} />
          </div>
          <div className="field">
            <label>Working Dir</label>
            <input type="text" value={s.cwd || ""} onChange={(e) => patch({ cwd: e.target.value })} />
          </div>
        </div>
      );

    case "builtin.open_url":
      return (
        <div className="card-box field">
          <label>URL / File / Folder Path</label>
          <input type="text" value={s.url || ""} onChange={(e) => patch({ url: e.target.value })} />
        </div>
      );

    case "builtin.shell":
      return (
        <div className="card-box field">
          <label>Background Shell Command</label>
          <textarea
            rows={2}
            value={s.command || ""}
            onChange={(e) => patch({ command: e.target.value })}
            placeholder="e.g. git status"
          />
        </div>
      );

    case "builtin.media": {
      const MEDIA_LABELS: Record<string, string> = {
        play_pause: "Play / Pause",
        next: "Next Track",
        prev: "Previous Track",
        mute: "Mute Toggle",
        vol_up: "Volume Up",
        vol_down: "Volume Down",
      };
      return (
        <div className="card-box field">
          <label>Media Command</label>
          <select
            value={s.command || "play_pause"}
            onChange={(e) => {
              const cmd = e.target.value;
              onChange({
                ...action,
                name: MEDIA_LABELS[cmd] ?? action.name,
                settings: { ...s, command: cmd },
              });
            }}
          >
            <option value="play_pause">Play / Pause</option>
            <option value="next">Next Track</option>
            <option value="prev">Previous Track</option>
            <option value="mute">Mute / Unmute</option>
            <option value="vol_up">Volume Up</option>
            <option value="vol_down">Volume Down</option>
          </select>
        </div>
      );
    }

    case "builtin.soundboard":
      return (
        <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
          <div className="row">
            <label className="check-label">
              <input
                type="checkbox"
                checked={!!s.stop_all}
                onChange={(e) => patch({ stop_all: e.target.checked })}
              />
              Stop All Sounds Mode
            </label>
            <button
              className="small"
              onClick={async () => {
                const p = await open({
                  multiple: false,
                  filters: [{ name: "Audio", extensions: ["wav", "mp3", "ogg", "flac"] }],
                });
                if (typeof p === "string") {
                  const saved = await onImportMedia(p);
                  patch({ path: saved, stop_all: false });
                }
              }}
            >
              Pick Audio
            </button>
            <button
              className="small ok"
              onClick={() => (s.stop_all ? api.stopAllAudio() : s.path && api.testPlayAudio(s.path, s.volume ?? 0.85))}
            >
              {s.stop_all ? "Stop All" : "▶ Play"}
            </button>
          </div>
          {!s.stop_all && (
            <div className="row">
              <input type="text" style={{ flex: 1 }} value={s.path || ""} onChange={(e) => patch({ path: e.target.value })} placeholder="Audio file path" />
              <label style={{ fontSize: 14, color: "var(--muted)" }}>
                Vol {Math.round((s.volume ?? 0.85) * 100)}%
                <input
                  type="range"
                  min={0.1}
                  max={1.5}
                  step={0.05}
                  style={{ width: 90, marginLeft: 6 }}
                  value={s.volume ?? 0.85}
                  onChange={(e) => patch({ volume: Number(e.target.value) })}
                />
              </label>
            </div>
          )}
        </div>
      );

    case "builtin.switch_profile":
      return (
        <div className="card-box field">
          <label>Target Profile</label>
          <select value={s.profile_id || ""} onChange={(e) => patch({ profile_id: e.target.value })}>
            <option value="">-- Choose Profile --</option>
            {snap.state.profiles.map((p) => (
              <option key={p.id} value={p.id}>{p.name}</option>
            ))}
          </select>
        </div>
      );

    case "builtin.switch_page": {
      const pageCount = snap.active_profile.pages.length;
      const curPage = snap.active_page_index + 1;
      const isLastWithNext = (s.mode || "next") === "next" && curPage >= pageCount;
      return (
        <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
          <div className="form-grid">
            <div className="field">
              <label>Navigation Mode</label>
              <select value={s.mode || "next"} onChange={(e) => patch({ mode: e.target.value })}>
                <option value="next">Next Page</option>
                <option value="prev">Previous Page</option>
                <option value="specific">Specific Page</option>
              </select>
            </div>
            {s.mode === "specific" && (
              <div className="field">
                <label>Target Page</label>
                <select value={s.page ?? 0} onChange={(e) => patch({ page: Number(e.target.value) })}>
                  {snap.active_profile.pages.map((p, i) => (
                    <option key={p.id} value={i}>{i + 1}: {p.name}</option>
                  ))}
                </select>
              </div>
            )}
          </div>
          <div className="row" style={{ justifyContent: "space-between", fontSize: 14, color: "var(--muted)" }}>
            <span>
              Pages in profile: {pageCount} (on {curPage}/{pageCount})
            </span>
            <button type="button" className="small ok" onClick={onAddPage}>
              + ADD PAGE {pageCount + 1}
            </button>
          </div>
          {isLastWithNext && (
            <div style={{ fontSize: 14, color: "var(--oled-yellow)" }}>
              Last page ({pageCount}/{pageCount}): &quot;Next Page&quot; wraps back to Page 1 until Page {pageCount + 1} is created.
            </div>
          )}
        </div>
      );
    }

    case "builtin.webhook":
      return (
        <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 6 }}>
          <div className="row">
            <select style={{ width: 92 }} value={s.method || "GET"} onChange={(e) => patch({ method: e.target.value })}>
              <option value="GET">GET</option>
              <option value="POST">POST</option>
              <option value="PUT">PUT</option>
              <option value="DELETE">DELETE</option>
            </select>
            <input style={{ flex: 1 }} type="text" value={s.url || ""} onChange={(e) => patch({ url: e.target.value })} placeholder="http://..." />
            <button
              className="small ok"
              onClick={async () => {
                try {
                  const res = await api.testWebhook(s);
                  onToast(`Webhook: ${res}`);
                } catch (e) {
                  onToast(String(e), true);
                }
              }}
            >
              TEST
            </button>
          </div>
          {s.method && s.method !== "GET" && (
            <textarea rows={2} value={s.body || ""} onChange={(e) => patch({ body: e.target.value })} placeholder='{"key":"value"}' />
          )}
        </div>
      );

    case "builtin.hardware_oled":
      return (
        <div className="card-box form-grid">
          <div className="field">
            <label>OLED Command</label>
            <select value={s.command || "cycle_mode"} onChange={(e) => patch({ command: e.target.value })}>
              <option value="cycle_mode">Cycle Mode</option>
              <option value="brightness_delta">Brightness +/-</option>
              <option value="toggle_flip">Toggle Flip 180°</option>
            </select>
          </div>
          {(s.command === "brightness_delta" || s.command === "cycle_mode" || !s.command) && (
            <div className="field">
              <label>{s.command === "brightness_delta" ? "Delta (+/- step)" : "Direction (1 / -1)"}</label>
              <input
                type="number"
                value={s.delta ?? (s.command === "brightness_delta" ? 15 : 1)}
                onChange={(e) => patch({ delta: Number(e.target.value) })}
              />
            </div>
          )}
        </div>
      );

    case "builtin.hardware_rgb": {
      const cmd = s.command || "toggle";
      const needsDelta =
        cmd === "brightness_delta" ||
        cmd === "speed_delta" ||
        cmd === "hue_delta" ||
        cmd === "sat_delta" ||
        cmd === "cycle_mode";
      return (
        <div className="card-box form-grid">
          <div className="field">
            <label>RGB Command</label>
            <select value={cmd} onChange={(e) => patch({ command: e.target.value })}>
              <option value="toggle">Toggle On / Off</option>
              <option value="set_mode">Set Mode</option>
              <option value="cycle_mode">Cycle Mode</option>
              <option value="brightness_delta">Brightness +/-</option>
              <option value="speed_delta">Speed +/-</option>
              <option value="hue_delta">Hue +/-</option>
              <option value="sat_delta">Saturation +/-</option>
            </select>
          </div>
          {cmd === "set_mode" && (
            <div className="field">
              <label>Mode</label>
              <select value={s.mode || "breathing"} onChange={(e) => patch({ mode: e.target.value })}>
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
          )}
          {needsDelta && (
            <div className="field">
              <label>
                {cmd === "cycle_mode" ? "Direction (1 / -1)" : "Delta (+/- step)"}
              </label>
              <input
                type="number"
                value={
                  s.delta ??
                  (cmd === "brightness_delta"
                    ? 15
                    : cmd === "hue_delta"
                      ? 8
                      : cmd === "sat_delta"
                        ? 10
                        : 1)
                }
                onChange={(e) => patch({ delta: Number(e.target.value) })}
              />
            </div>
          )}
        </div>
      );
    }

    case "builtin.multi_action":
    case "builtin.multi_action_switch": {
      const isSwitch = action.action_uuid === "builtin.multi_action_switch";
      const listKey = isSwitch ? multiTab : "steps";
      const steps: any[] = Array.isArray(s[listKey]) ? s[listKey] : [];
      const setSteps = (next: any[]) => patch({ [listKey]: next });
      return (
        <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 6, maxHeight: 195, overflowY: "auto" }}>
          <div className="row" style={{ justifyContent: "space-between" }}>
            <div className="row">
              {isSwitch && (
                <>
                  <button className={`small ${multiTab === "steps_a" ? "primary" : ""}`} onClick={() => setMultiTab("steps_a")}>State 0</button>
                  <button className={`small ${multiTab === "steps_b" ? "primary" : ""}`} onClick={() => setMultiTab("steps_b")}>State 1</button>
                </>
              )}
              <button className="small" onClick={() => setSteps([...steps, { delay_ms: 250 }])}>+ Delay</button>
              <button className="small" onClick={() => setSteps([...steps, { action_uuid: "builtin.hotkey", settings: { combo: "CmdOrCtrl+C" } }])}>+ Hotkey</button>
              <button className="small" onClick={() => setSteps([...steps, { action_uuid: "builtin.open_url", settings: { url: "https://" } }])}>+ URL</button>
            </div>
          </div>
          {steps.map((st, idx) => (
            <div key={idx} className="row" style={{ gap: 6 }}>
              {st.delay_ms !== undefined ? (
                <>
                  <span style={{ fontSize: 14, color: "var(--oled-yellow)", width: 70 }}>DELAY</span>
                  <input
                    type="number"
                    style={{ width: 90 }}
                    value={st.delay_ms}
                    onChange={(e) => {
                      const copy = [...steps];
                      copy[idx] = { delay_ms: Number(e.target.value) || 0 };
                      setSteps(copy);
                    }}
                  />
                  <span style={{ fontSize: 13, color: "var(--muted)" }}>ms</span>
                </>
              ) : (
                <>
                  <select
                    style={{ width: 120 }}
                    value={st.action_uuid}
                    onChange={(e) => {
                      const copy = [...steps];
                      copy[idx] = { action_uuid: e.target.value, settings: {} };
                      setSteps(copy);
                    }}
                  >
                    <option value="builtin.hotkey">Hotkey</option>
                    <option value="builtin.text">Text</option>
                    <option value="builtin.open_url">Open URL</option>
                    <option value="builtin.shell">Shell</option>
                    <option value="builtin.media">Media</option>
                    <option value="builtin.hardware_rgb">RGB</option>
                  </select>
                  <input
                    type="text"
                    style={{ flex: 1 }}
                    value={
                      st.settings?.combo ??
                      st.settings?.text ??
                      st.settings?.url ??
                      st.settings?.command ??
                      ""
                    }
                    onChange={(e) => {
                      const copy = [...steps];
                      const k =
                        st.action_uuid === "builtin.hotkey"
                          ? "combo"
                          : st.action_uuid === "builtin.text"
                          ? "text"
                          : st.action_uuid === "builtin.open_url"
                          ? "url"
                          : "command";
                      copy[idx] = { ...st, settings: { ...st.settings, [k]: e.target.value } };
                      setSteps(copy);
                    }}
                  />
                </>
              )}
              <button
                className="small danger"
                onClick={() => setSteps(steps.filter((_, i) => i !== idx))}
              >
                X
              </button>
            </div>
          ))}
        </div>
      );
    }

    default:
      return (
        <div className="card-box" style={{ color: "var(--muted)" }}>
          Ready to execute ({action.action_uuid}).
        </div>
      );
  }
};
