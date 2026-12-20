import React, { useEffect, useRef, useState } from "react";
import type {
  FullUiSnapshot,
  OledFrameEvent,
  SelectionTarget,
} from "../types";
import { useDnd } from "../dnd";

interface Props {
  snap: FullUiSnapshot;
  selection: SelectionTarget;
  oledFrame: OledFrameEvent | null;
  pressedKey: number | null;
  encoderPressed: boolean;
  knobAngle: number;
  onSelect: (target: SelectionTarget) => void;
  onEnterFolder: (folderId: string) => void;
  onExitFolder: () => void;
  onSwitchPage: (idx: number) => void;
  onAddPage: () => void;
  onRenamePage: (idx: number, currentName: string) => void;
  onDeletePage: (idx: number) => void;
  onSimulateKey: (idx: number) => void;
  onSimulateEncoderRotate: (delta: number) => void;
  onSimulateEncoderPress: () => void;
  onContextAction: (slotIndex: number, action: string) => void;
  panelDragHandle?: React.ReactNode;
}

function drawDualZoneOled(canvas: HTMLCanvasElement | null, evt: OledFrameEvent | null) {
  if (!canvas) return;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  ctx.fillStyle = "#05060a";
  ctx.fillRect(0, 0, 128, 64);

  if (!evt || evt.sleeping) {
    ctx.fillStyle = "rgba(155,109,255,0.45)";
    ctx.font = "8px monospace";
    ctx.fillText("OLED SLEEPING", 30, 35);
    return;
  }

  let bytes: Uint8Array;
  try {
    const bin = atob(evt.frame_b64);
    bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  } catch {
    return;
  }
  if (bytes.length < 1024) return;

  const alpha = Math.max(0.2, Math.min(1, evt.brightness / 100));
  const imgData = ctx.createImageData(128, 64);
  const px = imgData.data;
  for (let i = 0; i < px.length; i += 4) {
    px[i] = 5;
    px[i + 1] = 6;
    px[i + 2] = 10;
    px[i + 3] = 255;
  }
  const yr = Math.round(255 * alpha + 5 * (1 - alpha));
  const yg = Math.round(216 * alpha + 6 * (1 - alpha));
  const yb = Math.round(77 * alpha + 10 * (1 - alpha));
  const br = Math.round(79 * alpha + 5 * (1 - alpha));
  const bg = Math.round(212 * alpha + 6 * (1 - alpha));
  const bb = Math.round(255 * alpha + 10 * (1 - alpha));

  for (let y = 0; y < 64; y++) {
    const srcY = evt.flip ? 63 - y : y;
    const isYellow = y < 16;
    const r = isYellow ? yr : br;
    const g = isYellow ? yg : bg;
    const b = isYellow ? yb : bb;
    const pageOffset = (srcY >> 3) * 128;
    const bit = 1 << (srcY & 7);
    const rowOffset = y * 512;
    for (let x = 0; x < 128; x++) {
      const srcX = evt.flip ? 127 - x : x;
      if ((bytes[pageOffset + srcX] & bit) !== 0) {
        const idx = rowOffset + x * 4;
        px[idx] = r;
        px[idx + 1] = g;
        px[idx + 2] = b;
      }
    }
  }
  ctx.putImageData(imgData, 0, 0);
}

export const DeviceCanvas: React.FC<Props> = ({
  snap,
  selection,
  oledFrame,
  pressedKey,
  encoderPressed,
  knobAngle,
  onSelect,
  onEnterFolder,
  onExitFolder,
  onSwitchPage,
  onAddPage,
  onRenamePage,
  onDeletePage,
  onSimulateKey,
  onSimulateEncoderRotate,
  onSimulateEncoderPress,
  onContextAction,
  panelDragHandle,
}) => {
  const dnd = useDnd();
  const oledRef = useRef<HTMLCanvasElement | null>(null);
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; slot: number } | null>(null);

  useEffect(() => {
    drawDualZoneOled(oledRef.current, oledFrame);
  }, [oledFrame]);

  useEffect(() => {
    const close = () => setCtxMenu(null);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, []);

  const { active_profile, active_page_index, breadcrumb, effective_slots } = snap;
  const rgb = active_profile.rgb;
  const glowColor = rgb.enabled ? `${rgb.color_hex}55` : "rgba(0,0,0,0)";

  return (
    <section className="canvas-area">
      <div className="breadcrumb-bar">
        <div className="row">
          {panelDragHandle}
          <span style={{ color: "var(--accent-bright)" }}>{active_profile.name}</span>
          <span>/</span>
          <span>{active_profile.pages[active_page_index]?.name ?? "PAGE"}</span>
          {breadcrumb.map(([fid, name], idx) => (
            <React.Fragment key={fid}>
              <span>/</span>
              <span style={{ color: "var(--oled-yellow)" }}>
                [{name}]
              </span>
              {idx === breadcrumb.length - 1 && (
                <button className="small" onClick={onExitFolder}>
                  &lt;- BACK
                </button>
              )}
            </React.Fragment>
          ))}
        </div>
        <span style={{ fontSize: 14, color: "var(--muted)" }}>
          Drag actions • Shift+Click or Right-Click to test/menu
        </span>
      </div>

      <div className="canvas-stage">
      <div
        className="macropad-chassis"
        style={{ ["--rgb-glow" as any]: glowColor }}
      >
        {/* LEFT: Physical 3x3 Direct-Pin Switches */}
        <div className="key-grid">
          {effective_slots.map((hs) => {
            const isSelected = selection.kind === "slot" && selection.index === hs.index;
            const isOver = dnd.hoverSlot === hs.index;
            const isDragSrc =
              dnd.activeDrag?.kind === "slot" && dnd.activeDrag.fromIndex === hs.index;
            const isPressed = pressedKey === hs.index;
            return (
              <div
                key={hs.index}
                data-drop-slot={hs.index}
                className={`key-slot ${isSelected ? "selected" : ""} ${isOver ? "drag-over" : ""} ${isDragSrc ? "dragging-source" : ""} ${isPressed ? "pressed" : ""}`}
                onPointerDown={(e) => {
                  if (!hs.is_auto_back && hs.slot.kind !== "empty") {
                    dnd.startSlotDrag(e, {
                      fromIndex: hs.index,
                      label: `K${hs.index + 1}`,
                      previewSrc: hs.animated_gif_url || hs.preview_data_uri,
                    });
                  }
                }}
                onClick={(e) => {
                  if (dnd.wasRecentDrag()) return;
                  if (e.shiftKey) {
                    onSimulateKey(hs.index);
                  } else {
                    onSelect({ kind: "slot", index: hs.index });
                  }
                }}
                onDoubleClick={() => {
                  if (hs.slot.kind === "folder") {
                    onEnterFolder(hs.slot.folder.id);
                  } else if (hs.is_auto_back) {
                    onExitFolder();
                  } else {
                    onSimulateKey(hs.index);
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  onSelect({ kind: "slot", index: hs.index });
                  setCtxMenu({ x: e.clientX, y: e.clientY, slot: hs.index });
                }}
              >
                <img
                  src={hs.animated_gif_url || hs.preview_data_uri}
                  alt={`K${hs.index + 1}`}
                />
                {hs.animated_gif_url &&
                  hs.slot.kind === "action" &&
                  hs.slot.action.states[hs.slot.action.active_state]?.show_title &&
                  hs.slot.action.states[hs.slot.action.active_state]?.title && (
                    <span
                      style={{
                        position: "absolute",
                        left: 2,
                        right: 2,
                        bottom: 4,
                        textAlign: "center",
                        fontFamily:
                          hs.slot.action.states[hs.slot.action.active_state].font === "Press Start 2P"
                            ? "var(--font-display)"
                            : "var(--font-ui)",
                        fontSize:
                          hs.slot.action.states[hs.slot.action.active_state].font === "Press Start 2P"
                            ? 9
                            : 15,
                        color: hs.slot.action.states[hs.slot.action.active_state].text_color || "#fff",
                        textShadow: `1px 1px 0 ${hs.slot.action.states[hs.slot.action.active_state].stroke_color || "#000"}, -1px -1px 0 ${hs.slot.action.states[hs.slot.action.active_state].stroke_color || "#000"}`,
                        pointerEvents: "none",
                      }}
                    >
                      {hs.slot.action.states[hs.slot.action.active_state].title}
                    </span>
                  )}
                {hs.slot.kind === "empty" && (
                  <span className="slot-empty-label">DROP</span>
                )}
                <span className="slot-num">K{hs.index + 1}</span>
                <div className="slot-badges">
                  {hs.is_sticky && <span className="mini-badge sticky">PIN</span>}
                  {hs.slot.kind === "folder" && <span className="mini-badge folder">DIR</span>}
                  {hs.is_auto_back && <span className="mini-badge folder">&lt;-</span>}
                  {hs.badge === "ok" && <span className="mini-badge ok">OK</span>}
                  {hs.badge === "alert" && <span className="mini-badge alert">!</span>}
                </div>
              </div>
            );
          })}
        </div>

        {/* RIGHT: EC11 Rotary Encoder (top) + Dual-Zone SSD1315 OLED (bottom) */}
        <div className="hw-right-col">
          <div
            data-drop-encoder="true"
            className={`encoder-card ${selection.kind === "encoder" ? "selected" : ""} ${encoderPressed ? "pressed" : ""} ${dnd.hoverEncoder ? "drag-over" : ""}`}
            onClick={() => onSelect({ kind: "encoder" })}
            onWheel={(e) => {
              e.preventDefault();
              onSimulateEncoderRotate(e.deltaY < 0 ? 1 : -1);
            }}
            title="Click to configure EC11 encoder • Scroll wheel to simulate rotation"
          >
            <div style={{ fontSize: 13, color: "var(--muted)" }}>EC11 ENCODER</div>
            <div
              className="knob-visual"
              style={{
                transform: `rotate(${knobAngle}deg)${encoderPressed ? " scale(0.9)" : ""}`,
              }}
            />
            <div className="row" style={{ gap: 4 }}>
              <button
                className="small"
                onClick={(e) => {
                  e.stopPropagation();
                  onSimulateEncoderRotate(-1);
                }}
              >
                -
              </button>
              <button
                className="small"
                onClick={(e) => {
                  e.stopPropagation();
                  onSimulateEncoderPress();
                }}
              >
                PRESS
              </button>
              <button
                className="small"
                onClick={(e) => {
                  e.stopPropagation();
                  onSimulateEncoderRotate(1);
                }}
              >
                +
              </button>
            </div>
            <div style={{ fontSize: 13, color: "var(--accent-bright)" }}>
              {active_profile.encoder.plugin_action
                ? active_profile.encoder.plugin_action.name
                : active_profile.encoder.label}
            </div>
          </div>

          <div
            className={`oled-card ${selection.kind === "oled_rgb" ? "selected" : ""}`}
            onClick={() => onSelect({ kind: "oled_rgb" })}
            title="Click to open OLED / Wallpaper / RGB Studio"
          >
            <canvas
              ref={oledRef}
              width={128}
              height={64}
              className="oled-canvas"
            />
            <div className="oled-meta">
              <span style={{ color: rgb.enabled ? rgb.color_hex : "var(--muted)" }}>
                ● {snap.state.settings.led_count} LED
              </span>
            </div>
          </div>
        </div>
      </div>
      </div>

      {/* Pages Strip */}
      <div className="pages-bar">
        {active_profile.pages.map((p, idx) => (
          <button
            key={p.id}
            className={`small ${idx === active_page_index ? "primary" : ""}`}
            onClick={() => onSwitchPage(idx)}
            onDoubleClick={() => onRenamePage(idx, p.name)}
            title="Click to switch • Double-click to rename"
          >
            {idx + 1}: {p.name}
          </button>
        ))}
        <button
          className="small ok"
          onClick={onAddPage}
          title={`Add Page ${active_profile.pages.length + 1}`}
        >
          + PAGE
        </button>
        {active_profile.pages.length > 1 && (
          <button
            className="small danger"
            onClick={() => onDeletePage(active_page_index)}
            title="Delete Current Page"
          >
            DEL PG
          </button>
        )}
        <button
          className={`small ${selection.kind === "oled_rgb" ? "active" : ""}`}
          onClick={() => onSelect({ kind: "oled_rgb" })}
        >
          STUDIO
        </button>
      </div>

      {ctxMenu && (
        <div
          className="context-menu"
          style={{ left: ctxMenu.x, top: ctxMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          <button onClick={() => { onContextAction(ctxMenu.slot, "test"); setCtxMenu(null); }}>
            ▶ Test Press
          </button>
          <button onClick={() => { onContextAction(ctxMenu.slot, "copy"); setCtxMenu(null); }}>
            Copy Slot
          </button>
          <button onClick={() => { onContextAction(ctxMenu.slot, "paste"); setCtxMenu(null); }}>
            Paste Slot
          </button>
          <button onClick={() => { onContextAction(ctxMenu.slot, "sticky"); setCtxMenu(null); }}>
            Toggle Sticky Pin
          </button>
          <button onClick={() => { onContextAction(ctxMenu.slot, "folder"); setCtxMenu(null); }}>
            Create Folder
          </button>
          <button onClick={() => { onContextAction(ctxMenu.slot, "toggle_state"); setCtxMenu(null); }}>
            Toggle State 0 / 1
          </button>
          <button
            style={{ color: "var(--danger)" }}
            onClick={() => { onContextAction(ctxMenu.slot, "delete"); setCtxMenu(null); }}
          >
            Clear Slot
          </button>
        </div>
      )}
    </section>
  );
};
