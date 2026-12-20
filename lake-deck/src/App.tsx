import React, { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import type {
  ActionInstance,
  EncoderConfig,
  FullUiSnapshot,
  OledConfig,
  OledFrameEvent,
  OtaCheckResult,
  RgbConfig,
  SelectionTarget,
  SlotConfig,
  VisualConfig,
} from "./types";
import { defaultVisual } from "./types";
import { TopBar } from "./components/TopBar";
import { DeviceCanvas } from "./components/DeviceCanvas";
import { ActionsSidebar } from "./components/ActionsSidebar";
import { PropertyInspector } from "./components/PropertyInspector";
import { PluginsModal } from "./components/PluginsModal";
import { SettingsModal, type SettingsTab } from "./components/SettingsModal";
import { DialogModal, type DialogState } from "./components/DialogModal";
import { DndProvider, useDnd } from "./dnd";
import {
  applyPanelDrop,
  clampDockSize,
  clampMainRatio,
  COLLAPSED_PANEL_SIZE,
  DEFAULT_LAYOUT,
  loadWorkspaceLayout,
  PANEL_LABELS,
  saveWorkspaceLayout,
  type DockSide,
  type PanelId,
  type WorkspaceLayout,
} from "./layout";

const PanelGrip: React.FC<{ panelId: PanelId }> = ({ panelId }) => {
  const dnd = useDnd();
  return (
    <span
      className="panel-grip"
      title={`Drag to move or swap ${PANEL_LABELS[panelId]}`}
      onPointerDown={(e) => dnd.startPanelDrag(e, panelId)}
    >
      ⋮⋮
    </span>
  );
};

const PanelDropOverlay: React.FC<{ rootRef: React.RefObject<HTMLDivElement | null> }> = ({
  rootRef,
}) => {
  const dnd = useDnd();
  if (dnd.activeDrag?.kind !== "panel" || !dnd.hoverPanelZone) return null;
  const zone = dnd.hoverPanelZone;

  if (zone.kind === "dock") {
    const style: React.CSSProperties =
      zone.side === "left"
        ? { left: 6, top: 6, bottom: 6, width: "24%" }
        : zone.side === "right"
          ? { right: 6, top: 6, bottom: 6, width: "24%" }
          : zone.side === "top"
            ? { left: 6, right: 6, top: 6, height: "28%" }
            : { left: 6, right: 6, bottom: 6, height: "28%" };
    return (
      <div className="panel-drop-indicator" style={style}>
        <span>DOCK {zone.side.toUpperCase()}</span>
      </div>
    );
  }

  const root = rootRef.current;
  const targetEl = root?.querySelector<HTMLElement>(`[data-panel-id="${zone.target}"]`);
  if (!root || !targetEl) return null;
  const rr = root.getBoundingClientRect();
  const tr = targetEl.getBoundingClientRect();
  return (
    <div
      className="panel-drop-indicator swap"
      style={{
        left: tr.left - rr.left + 4,
        top: tr.top - rr.top + 4,
        width: Math.max(0, tr.width - 8),
        height: Math.max(0, tr.height - 8),
      }}
    >
      <span>SWAP WITH {PANEL_LABELS[zone.target]}</span>
    </div>
  );
};

export const App: React.FC = () => {
  const [snap, setSnap] = useState<FullUiSnapshot | null>(null);
  const [selection, setSelection] = useState<SelectionTarget>({ kind: "slot", index: 0 });
  const [oledFrame, setOledFrame] = useState<OledFrameEvent | null>(null);
  const [pressedKey, setPressedKey] = useState<number | null>(null);
  const [encoderPressed, setEncoderPressed] = useState(false);
  const [knobAngle, setKnobAngle] = useState(0);
  const [clipboardSlot, setClipboardSlot] = useState<SlotConfig | null>(null);
  const [showPlugins, setShowPlugins] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("general");
  const [otaResult, setOtaResult] = useState<OtaCheckResult | null>(null);
  const [rebootBusy, setRebootBusy] = useState(false);
  const otaCheckedRef = useRef(false);
  const [toast, setToast] = useState<{ msg: string; err: boolean } | null>(null);
  const [dialog, setDialog] = useState<DialogState | null>(null);
  const [layout, setLayout] = useState<WorkspaceLayout>(loadWorkspaceLayout);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const mainRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    saveWorkspaceLayout(layout);
  }, [layout]);

  const showToast = useCallback((msg: string, err = false) => {
    setToast({ msg, err });
    setTimeout(() => setToast((cur) => (cur?.msg === msg ? null : cur)), 3200);
  }, []);

  useEffect(() => {
    if (!snap || otaCheckedRef.current) return;
    const repo = (snap.state.settings.github_repo ?? "").trim();
    if (!repo || snap.state.settings.auto_check_updates === false) return;
    otaCheckedRef.current = true;
    api
      .checkGithubUpdates(repo)
      .then((res) => {
        setOtaResult(res);
        if (res.app_update_available || res.fw_update_available) {
          showToast(`Update available: ${res.latest_tag} (Settings → Updates)`);
        }
      })
      .catch(() => {});
  }, [snap, showToast]);

  const refreshingRef = useRef(false);
  const refreshQueuedRef = useRef(false);
  const timersRef = useRef<Record<string, number>>({});
  const lastRunRef = useRef<Record<string, number>>({});

  const scheduleIpc = useCallback((key: string, delayMs: number, fn: () => Promise<void>) => {
    const prev = timersRef.current[key];
    if (prev !== undefined) window.clearTimeout(prev);
    timersRef.current[key] = window.setTimeout(() => {
      delete timersRef.current[key];
      fn().catch((e) => showToast(String(e), true));
    }, delayMs);
  }, [showToast]);

  const throttleIpc = useCallback((key: string, intervalMs: number, fn: () => Promise<void>) => {
    const now = performance.now();
    const last = lastRunRef.current[key] ?? 0;
    const elapsed = now - last;
    if (elapsed >= intervalMs) {
      const prev = timersRef.current[key];
      if (prev !== undefined) {
        window.clearTimeout(prev);
        delete timersRef.current[key];
      }
      lastRunRef.current[key] = now;
      fn().catch((e) => showToast(String(e), true));
    } else {
      const prev = timersRef.current[key];
      if (prev !== undefined) window.clearTimeout(prev);
      timersRef.current[key] = window.setTimeout(() => {
        delete timersRef.current[key];
        lastRunRef.current[key] = performance.now();
        fn().catch((e) => showToast(String(e), true));
      }, intervalMs - elapsed);
    }
  }, [showToast]);

  const refresh = useCallback(async () => {
    if (refreshingRef.current) {
      refreshQueuedRef.current = true;
      return;
    }
    refreshingRef.current = true;
    try {
      const next = await api.getSnapshot();
      setSnap(next);
      setOledFrame((prev) =>
        prev ?? {
          frame_b64: next.oled_frame_b64,
          flip: next.device.flip,
          brightness: next.device.brightness,
          sleeping: next.device.sleeping,
        }
      );
    } catch (e) {
      showToast(String(e), true);
    } finally {
      refreshingRef.current = false;
      if (refreshQueuedRef.current) {
        refreshQueuedRef.current = false;
        refresh();
      }
    }
  }, [showToast]);

  const handleBrightness = useCallback((b: number) => {
    setSnap((cur) =>
      cur
        ? {
            ...cur,
            device: { ...cur.device, brightness: b },
            active_profile: { ...cur.active_profile, oled: { ...cur.active_profile.oled, brightness: b } },
          }
        : cur
    );
    throttleIpc("brightness", 20, () => api.setOledBrightnessLive(b));
  }, [throttleIpc]);

  const handleUpdateRgb = useCallback((rgb: RgbConfig) => {
    setSnap((cur) =>
      cur ? { ...cur, active_profile: { ...cur.active_profile, rgb } } : cur
    );
    throttleIpc("rgb", 20, () => api.updateRgbLive(rgb));
  }, [throttleIpc]);

  const handleUpdateOled = useCallback((oled: OledConfig) => {
    setSnap((cur) =>
      cur
        ? {
            ...cur,
            device: { ...cur.device, brightness: oled.brightness, flip: oled.flip },
            active_profile: { ...cur.active_profile, oled },
          }
        : cur
    );
    throttleIpc("oled", 25, () => api.updateOledLive(oled));
  }, [throttleIpc]);

  const handleUpdateAction = useCallback((ctx: string, act: ActionInstance) => {
    setSnap((cur) => {
      if (!cur) return cur;
      const slots = cur.effective_slots.map((hs) =>
        hs.slot.kind === "action" && hs.slot.action.id === ctx
          ? { ...hs, slot: { kind: "action" as const, action: act } }
          : hs
      );
      return { ...cur, effective_slots: slots };
    });
    scheduleIpc(`act:${ctx}`, 40, async () => {
      const next = await api.updateActionSettings(ctx, act);
      if (timersRef.current[`act:${ctx}`] === undefined) setSnap(next);
    });
  }, [scheduleIpc]);

  const handleUpdateFolder = useCallback((idx: number, name: string, vis: VisualConfig) => {
    setSnap((cur) => {
      if (!cur) return cur;
      const slots = cur.effective_slots.map((hs) =>
        hs.index === idx && hs.slot.kind === "folder"
          ? { ...hs, slot: { kind: "folder" as const, folder: { ...hs.slot.folder, name, visual: vis } } }
          : hs
      );
      return { ...cur, effective_slots: slots };
    });
    scheduleIpc(`folder:${idx}`, 40, async () => {
      const next = await api.updateFolderVisual(idx, name, vis);
      if (timersRef.current[`folder:${idx}`] === undefined) setSnap(next);
    });
  }, [scheduleIpc]);

  const handleUpdateEncoder = useCallback((encoder: EncoderConfig) => {
    setSnap((cur) =>
      cur ? { ...cur, active_profile: { ...cur.active_profile, encoder } } : cur
    );
    scheduleIpc("encoder", 40, async () => {
      const next = await api.updateEncoderConfig(encoder);
      if (timersRef.current["encoder"] === undefined) setSnap(next);
    });
  }, [scheduleIpc]);

  useEffect(() => {
    refresh();
    const unsubs: Promise<() => void>[] = [];
    unsubs.push(listen("state-updated", () => refresh()));
    unsubs.push(
      listen<FullUiSnapshot["device"]>("device-status-changed", (e) => {
        setSnap((cur) => (cur ? { ...cur, device: e.payload } : cur));
      })
    );
    unsubs.push(listen<OledFrameEvent>("oled-frame-updated", (e) => setOledFrame(e.payload)));
    unsubs.push(
      listen<{ kind: string; index: number; delta: number; message?: string }>(
        "hardware-input-feedback",
        (e) => {
          const p = e.payload;
          if (p.kind === "key_down") setPressedKey(p.index);
          else if (p.kind === "key_up") setPressedKey((cur) => (cur === p.index ? null : cur));
          else if (p.kind === "enc_rotate") setKnobAngle((a) => a + p.delta * 20);
          else if (p.kind === "enc_down") setEncoderPressed(true);
          else if (p.kind === "enc_up") setEncoderPressed(false);
          else if (p.kind === "toast" && p.message) showToast(p.message, true);
        }
      )
    );
    // Support dropping .streamDeckPlugin files anywhere on window
    unsubs.push(
      listen<{ paths?: string[] }>("tauri://drag-drop", async (ev) => {
        const paths = ev.payload?.paths || [];
        for (const p of paths) {
          if (p.toLowerCase().endsWith(".streamdeckplugin") || p.toLowerCase().endsWith(".zip")) {
            try {
              const next = await api.installPlugin(p);
              setSnap(next);
              showToast(`Installed plugin: ${p.split(/[\\/]/).pop()}`);
            } catch (e) {
              showToast(String(e), true);
            }
          }
        }
      })
    );
    return () => {
      unsubs.forEach((p) => p.then((f) => f()));
    };
  }, [refresh, showToast]);

  const instantiateFromPayload = useCallback(
    async (slotIndex: number, raw: string) => {
      try {
        const data = JSON.parse(raw);
        if (data.source === "builtin") {
          const d = data.descriptor;
          if (d.uuid === "builtin.folder") {
            setSnap(await api.createFolderSlot(slotIndex, "FOLDER"));
            return;
          }
          const shortTitle = d.name.split(" ")[0].slice(0, 6).toUpperCase();
          const vis = defaultVisual(shortTitle, d.bg_color);
          const act: ActionInstance = {
            id: crypto.randomUUID(),
            action_uuid: d.uuid,
            plugin_uuid: null,
            name: d.name,
            controller: "Keypad",
            states: [vis, { ...vis }],
            active_state: 0,
            settings: { ...d.default_settings },
            long_press: null,
          };
          setSnap(await api.setSlotAction(slotIndex, act));
          setSelection({ kind: "slot", index: slotIndex });
        } else if (data.source === "plugin") {
          const ma = data.action;
          const shortTitle = ma.Name.split(" ")[0].slice(0, 6).toUpperCase();
          const vis = defaultVisual(shortTitle, "#2d1f4f");
          const act: ActionInstance = {
            id: crypto.randomUUID(),
            action_uuid: ma.UUID,
            plugin_uuid: data.plugin_uuid,
            name: ma.Name,
            controller: (ma.Controllers || []).includes("Encoder") && !(ma.Controllers || []).includes("Keypad")
              ? "Encoder"
              : "Keypad",
            states: [vis, { ...vis }],
            active_state: 0,
            settings: {},
            long_press: null,
          };
          if (selection.kind === "encoder" && (ma.Controllers || []).includes("Encoder") && snap) {
            setSnap(
              await api.updateEncoderConfig({
                ...snap.active_profile.encoder,
                plugin_action: { ...act, controller: "Encoder" },
              })
            );
          } else {
            setSnap(await api.setSlotAction(slotIndex, act));
            setSelection({ kind: "slot", index: slotIndex });
          }
        }
      } catch (e) {
        showToast(String(e), true);
      }
    },
    [selection, snap, showToast]
  );

  const handleContextAction = useCallback(
    async (slotIndex: number, cmd: string) => {
      if (!snap) return;
      const hs = snap.effective_slots[slotIndex];
      try {
        if (cmd === "test") {
          await api.triggerSlotTest(slotIndex);
        } else if (cmd === "copy" && hs) {
          setClipboardSlot(hs.slot);
          showToast(`Copied K${slotIndex + 1}`);
        } else if (cmd === "paste" && clipboardSlot) {
          if (clipboardSlot.kind === "action") {
            const clone = { ...clipboardSlot.action, id: crypto.randomUUID() };
            setSnap(await api.setSlotAction(slotIndex, clone));
          } else if (clipboardSlot.kind === "folder") {
            setSnap(await api.createFolderSlot(slotIndex, clipboardSlot.folder.name));
          }
        } else if (cmd === "sticky") {
          setSnap(await api.toggleStickySlot(slotIndex));
        } else if (cmd === "folder") {
          setDialog({
            kind: "form",
            title: "CREATE FOLDER",
            fields: [{ key: "name", label: "Folder Name", value: "FOLDER" }],
            confirmLabel: "Create",
            onSubmit: async (vals) => {
              setDialog(null);
              try {
                const name = (vals.name || "").trim() || "FOLDER";
                setSnap(await api.createFolderSlot(slotIndex, name));
              } catch (e) {
                showToast(String(e), true);
              }
            },
          });
        } else if (cmd === "toggle_state" && hs?.slot.kind === "action") {
          const a = hs.slot.action;
          setSnap(await api.updateActionSettings(a.id, { ...a, active_state: a.active_state === 0 ? 1 : 0 }));
        } else if (cmd === "delete") {
          setSnap(await api.clearSlot(slotIndex));
        }
      } catch (e) {
        showToast(String(e), true);
      }
    },
    [snap, clipboardSlot, showToast]
  );

  const handleDropEncoderAction = useCallback(
    async (raw: string) => {
      if (!snap) return;
      try {
        const data = JSON.parse(raw);
        if (data.source === "plugin") {
          const ma = data.action;
          const shortTitle = ma.Name.split(" ")[0].slice(0, 6).toUpperCase();
          const vis = defaultVisual(shortTitle, "#2d1f4f");
          const act: ActionInstance = {
            id: crypto.randomUUID(),
            action_uuid: ma.UUID,
            plugin_uuid: data.plugin_uuid,
            name: ma.Name,
            controller: "Encoder",
            states: [vis, { ...vis }],
            active_state: 0,
            settings: {},
            long_press: null,
          };
          setSnap(
            await api.updateEncoderConfig({
              ...snap.active_profile.encoder,
              plugin_action: act,
            })
          );
          setSelection({ kind: "encoder" });
          showToast(`Assigned ${ma.Name} to EC11 Encoder`);
        } else if (data.source === "builtin") {
          const d = data.descriptor;
          const shortTitle = d.name.split(" ")[0].slice(0, 6).toUpperCase();
          const vis = defaultVisual(shortTitle, d.bg_color);
          const act: ActionInstance = {
            id: crypto.randomUUID(),
            action_uuid: d.uuid,
            plugin_uuid: null,
            name: d.name,
            controller: "Encoder",
            states: [vis, { ...vis }],
            active_state: 0,
            settings: { ...d.default_settings },
            long_press: null,
          };
          setSnap(
            await api.updateEncoderConfig({
              ...snap.active_profile.encoder,
              press: act,
            })
          );
          setSelection({ kind: "encoder" });
          showToast(`Assigned ${d.name} to EC11 Press`);
        }
      } catch (e) {
        showToast(String(e), true);
      }
    },
    [snap, showToast]
  );

  const startDockResize = useCallback(
    (e: React.PointerEvent) => {
      e.preventDefault();
      const startX = e.clientX;
      const startY = e.clientY;
      const startSize = layout.dockSize;
      const side = layout.dockSide;
      document.body.classList.add("is-resizing");

      const onMove = (ev: PointerEvent) => {
        const dx = ev.clientX - startX;
        const dy = ev.clientY - startY;
        const raw =
          side === "left"
            ? startSize + dx
            : side === "right"
              ? startSize - dx
              : side === "top"
                ? startSize + dy
                : startSize - dy;
        setLayout((cur) => ({ ...cur, dockSize: clampDockSize(raw, cur.dockSide) }));
      };
      const onUp = () => {
        document.body.classList.remove("is-resizing");
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
      };
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    },
    [layout.dockSize, layout.dockSide]
  );

  const startMainResize = useCallback(
    (e: React.PointerEvent) => {
      e.preventDefault();
      const mainEl = mainRef.current;
      if (!mainEl) return;
      const rect = mainEl.getBoundingClientRect();
      const startX = e.clientX;
      const startY = e.clientY;
      const startRatio = layout.mainRatio;
      const dir = layout.mainDir;
      document.body.classList.add("is-resizing");

      const onMove = (ev: PointerEvent) => {
        const delta =
          dir === "horizontal"
            ? (ev.clientX - startX) / Math.max(1, rect.width)
            : (ev.clientY - startY) / Math.max(1, rect.height);
        setLayout((cur) => ({ ...cur, mainRatio: clampMainRatio(startRatio + delta) }));
      };
      const onUp = () => {
        document.body.classList.remove("is-resizing");
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
      };
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    },
    [layout.mainRatio, layout.mainDir]
  );

  const handleSwapSlots = useCallback(
    async (f: number, t: number) => {
      try {
        setSnap(await api.swapSlots(f, t));
      } catch (e) {
        showToast(String(e), true);
      }
    },
    [showToast]
  );

  const handleAddPage = useCallback(async () => {
    if (!snap) return;
    const nextNum = snap.active_profile.pages.length + 1;
    const name = `PAGE ${nextNum}`;
    try {
      setSnap(await api.addPage(name));
      showToast(`Created ${name} (${nextNum} pages total)`);
    } catch (e) {
      showToast(String(e), true);
    }
  }, [snap, showToast]);

  const handleRenamePage = useCallback(
    (idx: number, currentName: string) => {
      setDialog({
        kind: "form",
        title: "RENAME PAGE",
        fields: [{ key: "name", label: "Page Name", value: currentName }],
        confirmLabel: "Rename",
        onSubmit: async (vals) => {
          setDialog(null);
          const name = (vals.name || "").trim();
          if (!name) return;
          try {
            setSnap(await api.renamePage(idx, name));
            showToast(`Renamed page to ${name}`);
          } catch (e) {
            showToast(String(e), true);
          }
        },
      });
    },
    [showToast]
  );

  const togglePanelCollapsed = useCallback((id: "sidebar" | "inspector") => {
    setLayout((cur) => ({
      ...cur,
      collapsed: { ...cur.collapsed, [id]: !cur.collapsed[id] },
    }));
  }, []);

  if (!snap) {
    return (
      <div style={{ display: "flex", alignItems: "center", justifyContent: "center", height: "100vh", fontFamily: "var(--font-display)", fontSize: 12, color: "var(--accent-bright)" }}>
        BOOTING LAKE DECK...
      </div>
    );
  }

  return (
    <div className="app-shell">
      <TopBar
        snap={snap}
        otaUpdateTag={
          otaResult && (otaResult.app_update_available || otaResult.fw_update_available)
            ? otaResult.latest_tag
            : null
        }
        onBrightness={handleBrightness}
        onSwitchProfile={async (id) => setSnap(await api.switchProfile(id))}
        onCreateProfile={() => {
          setDialog({
            kind: "form",
            title: "NEW PROFILE",
            fields: [{ key: "name", label: "Profile Name", value: "Custom Profile" }],
            confirmLabel: "Create",
            onSubmit: async (vals) => {
              setDialog(null);
              try {
                const name = (vals.name || "").trim() || "Custom Profile";
                setSnap(await api.createProfile(name));
                showToast(`Created profile: ${name}`);
              } catch (e) {
                showToast(String(e), true);
              }
            },
          });
        }}
        onDuplicateProfile={async () => setSnap(await api.duplicateProfile(snap.active_profile.id))}
        onDeleteProfile={() => {
          const targetId = snap.active_profile.id;
          const targetName = snap.active_profile.name;
          setDialog({
            kind: "confirm",
            title: "DELETE PROFILE",
            message: `Delete profile "${targetName}"?`,
            confirmLabel: "Delete",
            danger: true,
            onConfirm: async () => {
              setDialog(null);
              try {
                setSnap(await api.deleteProfile(targetId));
                showToast(`Deleted profile: ${targetName}`);
              } catch (e) {
                showToast(String(e), true);
              }
            },
          });
        }}
        onEditProfileMeta={() => {
          const targetId = snap.active_profile.id;
          setDialog({
            kind: "form",
            title: "PROFILE & AUTO-SWITCH",
            fields: [
              { key: "name", label: "Profile Name", value: snap.active_profile.name },
              {
                key: "apps",
                label: "Linked Apps (comma separated, e.g. Code, Figma, OBS)",
                value: snap.active_profile.linked_apps.join(", "),
                placeholder: "Code, Figma, OBS",
              },
            ],
            confirmLabel: "Save",
            onSubmit: async (vals) => {
              setDialog(null);
              try {
                const name = (vals.name || "").trim() || snap.active_profile.name;
                const parsed = (vals.apps || "")
                  .split(",")
                  .map((x) => x.trim())
                  .filter(Boolean);
                setSnap(await api.updateProfileMeta(targetId, name, parsed));
                showToast("Profile updated!");
              } catch (e) {
                showToast(String(e), true);
              }
            },
          });
        }}
        onExportProfile={async (dest) => {
          try {
            showToast(await api.exportProfile(snap.active_profile.id, dest));
          } catch (e) {
            showToast(String(e), true);
          }
        }}
        onImportProfile={async (src) => {
          try {
            setSnap(await api.importProfile(src));
            showToast("Profile imported!");
          } catch (e) {
            showToast(String(e), true);
          }
        }}
        onSyncCircuitPy={async () => {
          try {
            showToast(await api.syncCircuitpy());
          } catch (e) {
            showToast(String(e), true);
          }
        }}
        rebootBusy={rebootBusy}
        onRebootPad={async () => {
          if (rebootBusy) return;
          setRebootBusy(true);
          try {
            showToast(await api.rebootMacropad());
          } catch (e) {
            showToast(String(e), true);
          } finally {
            setRebootBusy(false);
          }
        }}
        onOpenPlugins={() => setShowPlugins(true)}
        onOpenSettings={(tab) => {
          setSettingsTab(tab ?? "general");
          setShowSettings(true);
        }}
        onResetLayout={() => {
          setLayout({ ...DEFAULT_LAYOUT });
          showToast("Panel layout reset!");
        }}
      />

      <DndProvider
        onDropAction={instantiateFromPayload}
        onSwapSlots={handleSwapSlots}
        onDropEncoderAction={handleDropEncoderAction}
        onDropPanel={(src, zone) => setLayout((cur) => applyPanelDrop(cur, src, zone))}
      >
        {(() => {
          const isDockHoriz = layout.dockSide === "left" || layout.dockSide === "right";
          const isMainHoriz = layout.mainDir === "horizontal";

          const getPanelEdge = (id: PanelId): DockSide => {
            if (layout.dockPanel === id) return layout.dockSide;
            if (layout.mainFirst === id) return isMainHoriz ? "left" : "top";
            return isMainHoriz ? "right" : "bottom";
          };

          const getArrows = (edge: DockSide) => {
            if (edge === "right") return { collapse: "▶", expand: "◀", vertical: true };
            if (edge === "left") return { collapse: "◀", expand: "▶", vertical: true };
            if (edge === "bottom") return { collapse: "▼", expand: "▲", vertical: false };
            return { collapse: "▲", expand: "▼", vertical: false };
          };

          const isCollapsed = (id: PanelId) =>
            id !== "canvas" && layout.collapsed[id];

          const inspectorSummary = (() => {
            if (selection.kind === "oled_rgb") return "OLED / RGB STUDIO";
            if (selection.kind === "encoder") return "EC11 ENCODER";
            const hs = snap.effective_slots[selection.index];
            if (!hs || hs.slot.kind === "empty") return `K${selection.index + 1}: EMPTY`;
            if (hs.slot.kind === "folder") return `K${selection.index + 1}: FOLDER ${hs.slot.folder.name}`;
            return `K${selection.index + 1}: ${hs.slot.action.name.toUpperCase()}`;
          })();

          const renderPanel = (id: PanelId, isWideDock: boolean) => {
            const grip = <PanelGrip panelId={id} />;
            const edge = getPanelEdge(id);
            const arrows = getArrows(edge);
            let content: React.ReactNode;
            if (id === "canvas") {
              content = (
                <DeviceCanvas
                  snap={snap}
                  selection={selection}
                  oledFrame={oledFrame}
                  pressedKey={pressedKey}
                  encoderPressed={encoderPressed}
                  knobAngle={knobAngle}
                  onSelect={setSelection}
                  onEnterFolder={async (fid) => setSnap(await api.enterFolder(fid))}
                  onExitFolder={async () => setSnap(await api.exitFolder())}
                  onSwitchPage={async (idx) => setSnap(await api.switchPage(idx))}
                  onAddPage={handleAddPage}
                  onRenamePage={handleRenamePage}
                  onDeletePage={async (idx) => setSnap(await api.deletePage(idx))}
                  onSimulateKey={async (idx) => {
                    await api.triggerSlotTest(idx);
                  }}
                  onSimulateEncoderRotate={async (d) => {
                    await api.simulateEncoderRotate(d);
                  }}
                  onSimulateEncoderPress={async () => {
                    await api.simulateEncoderPress(true);
                    setTimeout(() => api.simulateEncoderPress(false), 80);
                  }}
                  onContextAction={handleContextAction}
                  panelDragHandle={grip}
                />
              );
            } else if (id === "inspector") {
              content = (
                <PropertyInspector
                  snap={snap}
                  selection={selection}
                  onUpdateAction={handleUpdateAction}
                  onUpdateFolder={handleUpdateFolder}
                  onUpdateEncoder={handleUpdateEncoder}
                  onUpdateOled={handleUpdateOled}
                  onUpdateRgb={handleUpdateRgb}
                  onUpdateWallpaper={async (wp) => setSnap(await api.updatePageWallpaper(wp))}
                  onClearSlot={async (idx) => setSnap(await api.clearSlot(idx))}
                  onTestSlot={async (idx) => {
                    await api.triggerSlotTest(idx);
                  }}
                  onImportMedia={(p) => api.importMediaFile(p)}
                  onAddPage={handleAddPage}
                  onToast={showToast}
                  panelDragHandle={grip}
                  collapsed={layout.collapsed.inspector}
                  onToggleCollapse={() => togglePanelCollapsed("inspector")}
                  collapseArrow={arrows.collapse}
                  expandArrow={arrows.expand}
                  verticalStrip={arrows.vertical}
                  summaryLabel={inspectorSummary}
                />
              );
            } else {
              content = (
                <ActionsSidebar
                  builtinActions={snap.builtin_actions}
                  plugins={snap.plugins}
                  onQuickAssign={(payload) => {
                    if (selection.kind === "slot") {
                      instantiateFromPayload(selection.index, payload);
                    } else if (selection.kind === "encoder") {
                      handleDropEncoderAction(payload);
                    }
                  }}
                  panelDragHandle={grip}
                  collapsed={layout.collapsed.sidebar}
                  onToggleCollapse={() => togglePanelCollapsed("sidebar")}
                  collapseArrow={arrows.collapse}
                  expandArrow={arrows.expand}
                  verticalStrip={arrows.vertical}
                />
              );
            }
            return (
              <div
                className="workspace-pane"
                data-panel-id={id}
                data-wide={isWideDock ? "true" : "false"}
                data-collapsed={isCollapsed(id) ? "true" : "false"}
              >
                {content}
              </div>
            );
          };

          const dockCollapsed = isCollapsed(layout.dockPanel);
          const dockNode = (
            <div
              className="workspace-dock"
              style={
                isDockHoriz
                  ? { width: dockCollapsed ? COLLAPSED_PANEL_SIZE : layout.dockSize, flexShrink: 0 }
                  : { height: dockCollapsed ? COLLAPSED_PANEL_SIZE : layout.dockSize, flexShrink: 0 }
              }
            >
              {renderPanel(layout.dockPanel, !isDockHoriz && layout.dockPanel === "sidebar")}
            </div>
          );

          const dockSplit = !dockCollapsed ? (
            <div
              className={`split-handle ${isDockHoriz ? "vertical" : "horizontal"}`}
              onPointerDown={startDockResize}
              title="Drag to resize panel"
            />
          ) : null;

          const firstCollapsed = isCollapsed(layout.mainFirst);
          const secondCollapsed = isCollapsed(layout.mainSecond);
          const slotStyle = (collapsedSelf: boolean, collapsedOther: boolean, ratio: number): React.CSSProperties =>
            collapsedSelf
              ? { flexGrow: 0, flexShrink: 0, flexBasis: COLLAPSED_PANEL_SIZE }
              : collapsedOther
                ? { flexGrow: 1, flexShrink: 1, flexBasis: 0 }
                : { flexGrow: ratio, flexBasis: 0 };

          const mainNode = (
            <div
              ref={mainRef}
              className="workspace-main"
              style={{ flexDirection: isMainHoriz ? "row" : "column" }}
            >
              <div
                className="workspace-slot"
                style={slotStyle(firstCollapsed, secondCollapsed, layout.mainRatio)}
              >
                {renderPanel(layout.mainFirst, !isMainHoriz && layout.mainFirst === "sidebar")}
              </div>
              {!firstCollapsed && !secondCollapsed && (
                <div
                  className={`split-handle ${isMainHoriz ? "vertical" : "horizontal"}`}
                  onPointerDown={startMainResize}
                  title="Drag to resize panels"
                />
              )}
              <div
                className="workspace-slot"
                style={slotStyle(secondCollapsed, firstCollapsed, 1 - layout.mainRatio)}
              >
                {renderPanel(layout.mainSecond, !isMainHoriz && layout.mainSecond === "sidebar")}
              </div>
            </div>
          );

          const first =
            layout.dockSide === "left" || layout.dockSide === "top" ? dockNode : mainNode;
          const second =
            layout.dockSide === "left" || layout.dockSide === "top" ? mainNode : dockNode;

          return (
            <div
              ref={rootRef}
              className="workspace-root"
              data-workspace-root="true"
              style={{ flexDirection: isDockHoriz ? "row" : "column" }}
            >
              {first}
              {dockSplit}
              {second}
              <PanelDropOverlay rootRef={rootRef} />
            </div>
          );
        })()}
      </DndProvider>

      {showPlugins && (
        <PluginsModal
          snap={snap}
          onClose={() => setShowPlugins(false)}
          onSnapshot={setSnap}
          onToast={showToast}
        />
      )}

      {showSettings && (
        <SettingsModal
          snap={snap}
          initialTab={settingsTab}
          initialOtaResult={otaResult}
          onOtaResult={setOtaResult}
          onClose={() => setShowSettings(false)}
          onSnapshot={setSnap}
          onModeChange={async (m) => setSnap(await api.setDeviceMode(m))}
          onSave={async (st) => {
            setSnap(await api.updateAppSettings(st));
            showToast("Settings saved!");
          }}
          onToast={showToast}
        />
      )}

      {dialog && (
        <DialogModal dialog={dialog} onCancel={() => setDialog(null)} />
      )}

      {toast && (
        <div className={`toast ${toast.err ? "err" : ""}`}>{toast.msg}</div>
      )}
    </div>
  );
};
