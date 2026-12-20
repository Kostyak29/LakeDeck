import React, { useEffect, useState } from "react";
import { save, open } from "@tauri-apps/plugin-dialog";
import type { FullUiSnapshot } from "../types";

interface Props {
  snap: FullUiSnapshot;
  otaUpdateTag?: string | null;
  onBrightness: (b: number) => void;
  onSwitchProfile: (id: string) => void;
  onCreateProfile: () => void;
  onDuplicateProfile: () => void;
  onDeleteProfile: () => void;
  onEditProfileMeta: () => void;
  onExportProfile: (destPath: string) => void;
  onImportProfile: (srcPath: string) => void;
  onSyncCircuitPy: () => void;
  onRebootPad: () => void;
  rebootBusy?: boolean;
  onOpenPlugins: () => void;
  onOpenSettings: (tab?: "general" | "device" | "firmware" | "updates" | "system") => void;
  onResetLayout: () => void;
}

export const TopBar: React.FC<Props> = ({
  snap,
  otaUpdateTag = null,
  onBrightness,
  onSwitchProfile,
  onCreateProfile,
  onDuplicateProfile,
  onDeleteProfile,
  onEditProfileMeta,
  onExportProfile,
  onImportProfile,
  onSyncCircuitPy,
  onRebootPad,
  rebootBusy = false,
  onOpenPlugins,
  onOpenSettings,
  onResetLayout,
}) => {
  const { device, active_profile, state } = snap;
  const isUsb = device.active_transport === "usb_cdc" && device.real_connected;
  const [menuOpen, setMenuOpen] = useState(false);

  useEffect(() => {
    const close = () => setMenuOpen(false);
    window.addEventListener("click", close);
    return () => window.removeEventListener("click", close);
  }, []);

  const handleExport = async () => {
    setMenuOpen(false);
    const dest = await save({
      defaultPath: `${active_profile.name.replace(/\s+/g, "_")}.lakeprofile`,
      filters: [{ name: "LAKE Profile", extensions: ["lakeprofile", "zip"] }],
    });
    if (dest) onExportProfile(dest);
  };

  const handleImport = async () => {
    setMenuOpen(false);
    const src = await open({
      multiple: false,
      filters: [{ name: "LAKE Profile", extensions: ["lakeprofile", "zip"] }],
    });
    if (typeof src === "string") onImportProfile(src);
  };

  return (
    <header className="topbar">
      <div className="topbar-group">
        <div className="brand">
          <img src="/logo.png" alt="LAKE" className="brand-logo" />
          <span>LAKE DECK</span>
        </div>

        <button
          className={`status-pill clickable ${isUsb ? "usb" : "sim"}`}
          onClick={() => onOpenSettings("device")}
          title="Open Device & RP2040 settings"
        >
          {isUsb
            ? `USB v${device.info.fw_major}.${device.info.fw_minor}`
            : "VIRTUAL SIM"}
        </button>

        {device.rp2040_storage.available && (
          <button
            className="small ok"
            onClick={onSyncCircuitPy}
            title="Auto-saved to RP2040 flash (lake_state.json + config.json + oled.bmp) — click to force sync"
          >
            SYNC {Math.round(device.rp2040_storage.free_bytes / 1024)}KB
          </button>
        )}

        {(isUsb || device.rp2040_storage.available) && (
          <button
            className="small"
            disabled={rebootBusy}
            onClick={onRebootPad}
            title="Reboot RP2040 Macropad (USB CDC soft reboot; auto-falls back to REPL Ctrl-C/Ctrl-D if frozen)"
            aria-label="Reboot Macropad"
            style={{ padding: "3px 8px" }}
          >
            {rebootBusy ? "…" : "↻"}
          </button>
        )}

        <div className="row" style={{ gap: 5 }} title={`OLED Brightness: ${device.brightness}%`}>
          <span style={{ fontSize: 13, color: "var(--muted)" }}>OLED</span>
          <input
            type="range"
            min={5}
            max={100}
            value={device.brightness}
            style={{ width: 64 }}
            onChange={(e) => onBrightness(Number(e.target.value))}
          />
        </div>
      </div>

      <div className="topbar-group">
        <select
          style={{ width: 176 }}
          value={active_profile.id}
          onChange={(e) => onSwitchProfile(e.target.value)}
          title="Active Profile"
        >
          {state.profiles.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>

        <div className="popover-wrap" onClick={(e) => e.stopPropagation()}>
          <button
            className={`small ${menuOpen ? "active" : ""}`}
            onClick={() => setMenuOpen((o) => !o)}
            title="Profile Actions"
            style={{ padding: "3px 10px" }}
          >
            ⋯
          </button>
          {menuOpen && (
            <div className="popover-menu">
              <button onClick={() => { setMenuOpen(false); onCreateProfile(); }}>
                + New Profile
              </button>
              <button onClick={() => { setMenuOpen(false); onDuplicateProfile(); }}>
                Duplicate Profile
              </button>
              <button onClick={() => { setMenuOpen(false); onEditProfileMeta(); }}>
                Rename / Auto-Switch
              </button>
              <div className="popover-sep" />
              <button onClick={handleExport}>Export Archive…</button>
              <button onClick={handleImport}>Import Archive…</button>
              {state.profiles.length > 1 && (
                <>
                  <div className="popover-sep" />
                  <button
                    style={{ color: "var(--danger)" }}
                    onClick={() => { setMenuOpen(false); onDeleteProfile(); }}
                  >
                    Delete Profile
                  </button>
                </>
              )}
            </div>
          )}
        </div>
      </div>

      <div className="topbar-group">
        {otaUpdateTag && (
          <button
            className="small"
            style={{ borderColor: "var(--oled-yellow)", color: "var(--oled-yellow)" }}
            onClick={() => onOpenSettings("updates")}
            title="New App / Firmware update available — open OTA updater"
          >
            UPDATE {otaUpdateTag}
          </button>
        )}
        <button className="small" onClick={onOpenPlugins}>
          PLUGINS ({snap.plugins.length})
        </button>
        <button className="small" onClick={onResetLayout} title="Reset panel layout">
          ⊞
        </button>
        <button className="small" onClick={() => onOpenSettings("general")}>
          SETTINGS
        </button>
      </div>
    </header>
  );
};
