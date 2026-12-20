import React, { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import type {
  AppSettings,
  DeviceModePreference,
  FirmwareFlashReport,
  FirmwareZipPreview,
  FullUiSnapshot,
  OtaCheckResult,
} from "../types";
import { api } from "../api";

export type SettingsTab = "general" | "device" | "firmware" | "updates" | "system";

interface Props {
  snap: FullUiSnapshot;
  initialTab?: SettingsTab;
  initialOtaResult?: OtaCheckResult | null;
  onOtaResult?: (r: OtaCheckResult | null) => void;
  onClose: () => void;
  onSave: (settings: AppSettings) => void;
  onModeChange: (mode: DeviceModePreference) => void;
  onSnapshot: (s: FullUiSnapshot) => void;
  onToast: (msg: string, isErr?: boolean) => void;
}

export const SettingsModal: React.FC<Props> = ({
  snap,
  initialTab = "general",
  initialOtaResult = null,
  onOtaResult,
  onClose,
  onSave,
  onModeChange,
  onSnapshot,
  onToast,
}) => {
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [draft, setDraft] = useState<AppSettings>({ ...snap.state.settings });
  const [udev, setUdev] = useState<string>("");
  const [fwPreview, setFwPreview] = useState<FirmwareZipPreview | null>(null);
  const [fwReport, setFwReport] = useState<FirmwareFlashReport | null>(null);
  const [fwBusy, setFwBusy] = useState(false);
  const [otaBusy, setOtaBusy] = useState(false);
  const [otaResult, setOtaResult] = useState<OtaCheckResult | null>(initialOtaResult);
  const [otaError, setOtaError] = useState<string | null>(null);
  const [otaStatus, setOtaStatus] = useState<string | null>(null);

  useEffect(() => {
    if (initialOtaResult && !otaResult) {
      setOtaResult(initialOtaResult);
    }
  }, [initialOtaResult, otaResult]);

  const storeOtaResult = (res: OtaCheckResult | null) => {
    setOtaResult(res);
    onOtaResult?.(res);
  };

  const handleCheckOta = async (): Promise<OtaCheckResult | null> => {
    const repo = (draft.github_repo ?? "").trim();
    if (!repo) {
      setOtaError("Enter GitHub repository (e.g. owner/repo) first.");
      return null;
    }
    setOtaBusy(true);
    setOtaError(null);
    setOtaStatus("Checking latest GitHub release…");
    try {
      await onSave(draft);
      const res = await api.checkGithubUpdates(repo);
      storeOtaResult(res);
      if (res.app_update_available || res.fw_update_available) {
        setOtaStatus(`Update available: ${res.latest_tag}`);
        onToast(`Update found: ${res.latest_tag}`);
      } else {
        setOtaStatus(`Everything is up to date (${res.latest_tag})`);
        onToast(`Up to date (${res.latest_tag})`);
      }
      return res;
    } catch (e) {
      const msg = String(e);
      setOtaError(msg);
      setOtaStatus(null);
      onToast(msg, true);
      return null;
    } finally {
      setOtaBusy(false);
    }
  };

  const handleOtaUpdateAll = async () => {
    const repo = (draft.github_repo ?? "").trim();
    if (!repo) {
      setOtaError("Enter GitHub repository (e.g. owner/repo) first.");
      return;
    }
    setOtaBusy(true);
    setOtaError(null);
    setFwReport(null);
    try {
      let res = otaResult;
      if (!res || res.repo.toLowerCase() !== repo.toLowerCase().replace(/^https?:\/\/github\.com\//i, "").replace(/\.git$/i, "").replace(/\/+$/, "")) {
        setOtaStatus("Checking GitHub release…");
        await onSave(draft);
        res = await api.checkGithubUpdates(repo);
        storeOtaResult(res);
      }

      const needFw = Boolean(res.fw_asset && res.fw_update_available);
      const needApp = Boolean(res.app_asset && res.app_update_available);
      const padConnected = snap.device.rp2040_storage.available;

      if (!needFw && !needApp) {
        const msg = `Everything is up to date (${res.latest_tag}).`;
        setOtaStatus(msg);
        onToast(msg);
        return;
      }

      const summary: string[] = [];

      // Step 1: flash RP2040 firmware FIRST (before installer possibly closes/restarts app)
      if (needFw && res.fw_asset) {
        if (padConnected) {
          setOtaStatus("1/2 Flashing RP2040 firmware…");
          const rep = await api.otaUpdateFirmware(
            res.fw_asset.download_url,
            res.fw_asset.name
          );
          setFwReport(rep);
          summary.push(`FW → ${res.latest_tag}`);
          onSnapshot(await api.getSnapshot());
        } else {
          summary.push("FW skipped (plug in RP2040 via USB)");
        }
      }

      // Step 2: download & launch desktop app installer
      if (needApp && res.app_asset) {
        setOtaStatus(needFw ? "2/2 Downloading & opening app installer…" : "Downloading & opening app installer…");
        await api.otaDownloadAppUpdate(
          res.app_asset.download_url,
          res.app_asset.name
        );
        summary.push(`App installer launched (${res.app_asset.name})`);
      }

      const doneMsg = `OTA complete: ${summary.join(" • ")}`;
      setOtaStatus(doneMsg);
      onToast(doneMsg);
    } catch (e) {
      const msg = String(e);
      setOtaError(msg);
      setOtaStatus(null);
      onToast(msg, true);
    } finally {
      setOtaBusy(false);
    }
  };

  const handleOtaFirmware = async () => {
    if (!otaResult?.fw_asset) return;
    setOtaBusy(true);
    setOtaError(null);
    try {
      const rep = await api.otaUpdateFirmware(
        otaResult.fw_asset.download_url,
        otaResult.fw_asset.name
      );
      setFwReport(rep);
      onToast(rep.message);
      onSnapshot(await api.getSnapshot());
    } catch (e) {
      const msg = String(e);
      setOtaError(msg);
      onToast(msg, true);
    } finally {
      setOtaBusy(false);
    }
  };

  const handleOtaApp = async () => {
    if (!otaResult?.app_asset) return;
    setOtaBusy(true);
    setOtaError(null);
    try {
      const msg = await api.otaDownloadAppUpdate(
        otaResult.app_asset.download_url,
        otaResult.app_asset.name
      );
      onToast(msg);
    } catch (e) {
      const msg = String(e);
      setOtaError(msg);
      onToast(msg, true);
    } finally {
      setOtaBusy(false);
    }
  };

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab]);

  useEffect(() => {
    api.getUdevRules().then(setUdev).catch(() => {});
  }, []);

  const handlePickFw = async () => {
    const picked = await open({
      multiple: false,
      filters: [{ name: "Firmware ZIP", extensions: ["zip"] }],
    });
    if (typeof picked !== "string") return;
    setFwReport(null);
    setFwBusy(true);
    try {
      const prev = await api.previewFirmwareZip(picked);
      setFwPreview(prev);
      if (!prev.valid) onToast(prev.message, true);
    } catch (e) {
      setFwPreview(null);
      onToast(String(e), true);
    } finally {
      setFwBusy(false);
    }
  };

  const handleFlashFw = async () => {
    if (!fwPreview || !fwPreview.valid) return;
    setFwBusy(true);
    try {
      const rep = await api.flashFirmwareZip(fwPreview.archive_path);
      setFwReport(rep);
      onToast(rep.message);
      onSnapshot(await api.getSnapshot());
    } catch (e) {
      onToast(String(e), true);
    } finally {
      setFwBusy(false);
    }
  };

  const rs = snap.device.rp2040_storage;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-box" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <span className="modal-title">SETTINGS & SYSTEM</span>
          <button className="small" onClick={onClose}>CLOSE</button>
        </div>

        <div className="modal-tabs">
          <button className={`tab-btn ${tab === "general" ? "active" : ""}`} onClick={() => setTab("general")}>
            GENERAL
          </button>
          <button className={`tab-btn ${tab === "device" ? "active" : ""}`} onClick={() => setTab("device")}>
            DEVICE & RP2040
          </button>
          <button className={`tab-btn ${tab === "firmware" ? "active" : ""}`} onClick={() => setTab("firmware")}>
            FIRMWARE (ZIP)
          </button>
          <button className={`tab-btn ${tab === "updates" ? "active" : ""}`} onClick={() => setTab("updates")}>
            UPDATES (OTA)
          </button>
          <button className={`tab-btn ${tab === "system" ? "active" : ""}`} onClick={() => setTab("system")}>
            SYSTEM & API
          </button>
        </div>

        <div className="modal-body">
          {tab === "general" && (
            <>
              <div className="card-box form-grid">
                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={draft.minimize_to_tray}
                    onChange={(e) => setDraft({ ...draft, minimize_to_tray: e.target.checked })}
                  />
                  Minimize to Tray on Close
                </label>
                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={draft.autostart}
                    onChange={(e) => setDraft({ ...draft, autostart: e.target.checked })}
                  />
                  Launch at System Startup
                </label>
                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={draft.start_minimized}
                    onChange={(e) => setDraft({ ...draft, start_minimized: e.target.checked })}
                  />
                  Start Minimized to Tray
                </label>
                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={draft.auto_switch_profiles}
                    onChange={(e) => setDraft({ ...draft, auto_switch_profiles: e.target.checked })}
                  />
                  Auto-Switch Profiles by App
                </label>
              </div>
              <div className="card-box form-grid">
                <div className="field">
                  <label>OLED GIF FPS Limit (5–30)</label>
                  <input
                    type="number"
                    min={5}
                    max={30}
                    value={draft.oled_fps_limit}
                    onChange={(e) =>
                      setDraft({ ...draft, oled_fps_limit: Math.max(5, Math.min(30, Number(e.target.value) || 15)) })
                    }
                  />
                </div>
                <div className="field">
                  <label>Long Press Threshold (ms)</label>
                  <input
                    type="number"
                    min={200}
                    max={2000}
                    value={draft.long_press_ms}
                    onChange={(e) => setDraft({ ...draft, long_press_ms: Number(e.target.value) || 450 })}
                  />
                </div>
              </div>
            </>
          )}

          {tab === "device" && (
            <>
              <div className="card-box form-grid">
                <div className="field">
                  <label>Device Transport Mode</label>
                  <select
                    value={draft.preferred_device_mode}
                    onChange={(e) => {
                      const mode = e.target.value as DeviceModePreference;
                      setDraft({ ...draft, preferred_device_mode: mode });
                      onModeChange(mode);
                    }}
                  >
                    <option value="auto">Auto (USB / Simulator)</option>
                    <option value="virtual">Simulator Only</option>
                    <option value="real_only">USB Hardware Only</option>
                  </select>
                </div>
                <div className="field">
                  <label>WS2812B LED Count (default 24)</label>
                  <input
                    type="number"
                    min={1}
                    max={64}
                    value={draft.led_count}
                    onChange={(e) => setDraft({ ...draft, led_count: Number(e.target.value) || 24 })}
                  />
                </div>
                <div className="field">
                  <label>Serial Port Override</label>
                  <div className="row" style={{ gap: 4, flexWrap: "nowrap" }}>
                    <select
                      value={draft.serial_port_override || ""}
                      onChange={(e) =>
                        setDraft({ ...draft, serial_port_override: e.target.value || null })
                      }
                    >
                      <option value="">Auto Detect (LakeDeck)</option>
                      {snap.available_ports.map((p) => (
                        <option key={p} value={p}>{p}</option>
                      ))}
                    </select>
                    <button
                      className="small"
                      title="Refresh Serial Ports"
                      onClick={async () => {
                        await api.refreshSerialPorts();
                        onSnapshot(await api.getSnapshot());
                      }}
                    >
                      ↻
                    </button>
                  </div>
                </div>
              </div>

              <div className="card-box">
                <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                  <span style={{ fontSize: 15, color: "var(--ok)" }}>
                    RP2040 On-Board Flash Storage
                  </span>
                  <div className="row">
                    <button
                      className="small"
                      disabled={fwBusy || !(snap.device.real_connected || rs.available)}
                      onClick={async () => {
                        setFwBusy(true);
                        try {
                          onToast(await api.rebootMacropad());
                        } catch (e) {
                          onToast(String(e), true);
                        } finally {
                          setFwBusy(false);
                        }
                      }}
                      title="Soft reboot RP2040 (auto-falls back to REPL Ctrl-C/Ctrl-D if frozen)"
                    >
                      {fwBusy ? "Rebooting…" : "↻ Reboot Pad"}
                    </button>
                    <button
                      className="small ok"
                      disabled={!rs.available}
                      onClick={async () => {
                        try {
                          onToast(await api.syncCircuitpy());
                          onSnapshot(await api.getSnapshot());
                        } catch (e) {
                          onToast(String(e), true);
                        }
                      }}
                    >
                      Save All to RP2040
                    </button>
                    <button
                      className="small"
                      disabled={!rs.has_saved_state}
                      onClick={async () => {
                        try {
                          onSnapshot(await api.loadFromRp2040());
                          onToast("Loaded ALL settings from RP2040!");
                        } catch (e) {
                          onToast(String(e), true);
                        }
                      }}
                    >
                      Load from RP2040
                    </button>
                  </div>
                </div>
                {rs.available ? (() => {
                  const totalKb = Math.max(1, Math.round(rs.total_bytes / 1024));
                  const freeKb = Math.round(rs.free_bytes / 1024);
                  const usedKb = Math.max(0, totalKb - freeKb);
                  const pct = Math.min(100, Math.round((usedKb / totalKb) * 100));
                  const lastStr = rs.last_sync_ms
                    ? new Date(rs.last_sync_ms).toLocaleTimeString()
                    : "Pending / Auto";
                  return (
                    <div style={{ fontSize: 14, color: "var(--muted)" }}>
                      Mount: <code>{rs.mount_path}</code> • State:{" "}
                      <strong style={{ color: rs.has_saved_state ? "var(--ok)" : "var(--warn)" }}>
                        {rs.has_saved_state ? "lake_state.json OK" : "Not yet saved"}
                      </strong>{" "}
                      • Assets: {rs.assets_count} • Last Sync: {lastStr}
                      <div style={{ marginTop: 6, height: 10, background: "#0d0c14", border: "1px solid var(--border)", borderRadius: 4, overflow: "hidden" }}>
                        <div style={{ width: `${pct}%`, height: "100%", background: pct > 85 ? "var(--danger)" : "var(--ok)" }} />
                      </div>
                      <div style={{ fontSize: 13, marginTop: 3 }}>
                        Used: {usedKb} KB / {totalKb} KB ({freeKb} KB free) — auto-saved 2s after edits (zero reboot)
                      </div>
                    </div>
                  );
                })() : (
                  <div style={{ fontSize: 14, color: "var(--muted)" }}>
                    RP2040 flash (CIRCUITPY) not mounted. Edits are mirrored locally until connected.
                  </div>
                )}
              </div>
            </>
          )}

          {tab === "firmware" && (
            <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div className="row" style={{ justifyContent: "space-between" }}>
                <div>
                  <div style={{ fontSize: 16, color: "var(--oled-yellow)" }}>
                    Update RP2040 Firmware via .zip
                  </div>
                  <div style={{ fontSize: 14, color: "var(--muted)" }}>
                    Current: <strong>v{snap.device.info.fw_major}.{snap.device.info.fw_minor}</strong>{" "}
                    • CIRCUITPY:{" "}
                    <strong style={{ color: rs.available ? "var(--ok)" : "var(--danger)" }}>
                      {rs.available ? rs.mount_path : "Not Mounted"}
                    </strong>
                  </div>
                </div>
                <button className="small primary" disabled={fwBusy} onClick={handlePickFw}>
                  Choose Firmware .zip
                </button>
              </div>

              <div style={{ fontSize: 13, color: "var(--muted)" }}>
                Safety: <code>lake_state.json</code>, <code>config.json</code>, <code>oled.bmp</code>, and{" "}
                <code>lake_assets/</code> are always preserved. Existing <code>.py</code> scripts are automatically
                backed up into <code>backups/</code> before flashing.
              </div>

              {fwPreview && (
                <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                  <div
                    style={{
                      fontSize: 14,
                      color: fwPreview.valid ? "var(--ok)" : "var(--danger)",
                    }}
                  >
                    {fwPreview.message}
                    {fwPreview.stripped_prefix ? ` (prefix stripped: ${fwPreview.stripped_prefix}/)` : ""}
                  </div>
                  <div className="fw-file-list">
                    {fwPreview.files.map((f) => (
                      <div key={f.path}>
                        {f.path} <span style={{ color: "var(--muted)" }}>({(f.size_bytes / 1024).toFixed(1)} KB)</span>
                      </div>
                    ))}
                    {fwPreview.skipped_protected.length > 0 && (
                      <div style={{ color: "var(--oled-yellow)", marginTop: 4 }}>
                        Protected (skipped): {fwPreview.skipped_protected.join(", ")}
                      </div>
                    )}
                  </div>
                  <div className="row" style={{ justifyContent: "flex-end" }}>
                    <button
                      className="primary"
                      disabled={!fwPreview.valid || !rs.available || fwBusy}
                      onClick={handleFlashFw}
                    >
                      {fwBusy ? "FLASHING…" : "FLASH FIRMWARE TO RP2040"}
                    </button>
                  </div>
                </div>
              )}

              {fwReport && (
                <div className="card-box" style={{ borderColor: "var(--ok)", fontSize: 14, color: "var(--ok)" }}>
                  <div>{fwReport.message}</div>
                  {fwReport.backup_path && (
                    <div style={{ fontSize: 12, color: "var(--muted)", marginTop: 3, wordBreak: "break-all" }}>
                      Backup: {fwReport.backup_path}
                    </div>
                  )}
                </div>
              )}
            </div>
          )}

          {tab === "updates" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                <div className="row" style={{ justifyContent: "space-between", alignItems: "flex-end", gap: 8 }}>
                  <div className="field" style={{ flex: 1 }}>
                    <label>GitHub Releases Repository (owner/repo or URL)</label>
                    <input
                      type="text"
                      placeholder="Kostyak29/LakeDeck"
                      value={draft.github_repo ?? ""}
                      onChange={(e) => setDraft({ ...draft, github_repo: e.target.value })}
                    />
                  </div>
                  <button
                    type="button"
                    className="small"
                    disabled={otaBusy}
                    onClick={handleCheckOta}
                  >
                    {otaBusy ? "CHECKING…" : "CHECK GITHUB"}
                  </button>
                  <button
                    type="button"
                    className="primary"
                    disabled={otaBusy || !(draft.github_repo ?? "").trim()}
                    onClick={handleOtaUpdateAll}
                    title="Checks GitHub, flashes newer RP2040 firmware first, then downloads & launches the new desktop app installer"
                  >
                    {otaBusy
                      ? "UPDATING…"
                      : otaResult && (otaResult.app_update_available || otaResult.fw_update_available)
                        ? `UPDATE ALL (${otaResult.latest_tag})`
                        : "UPDATE ALL (APP + FW)"}
                  </button>
                </div>
                {otaStatus && !otaError && (
                  <div style={{ fontSize: 13, color: "var(--ok)" }}>{otaStatus}</div>
                )}
                <div className="row" style={{ justifyContent: "space-between", fontSize: 13, color: "var(--muted)" }}>
                  <span>
                    App: <strong>v{snap.app_version ?? "1.0.0"}</strong> • Pad FW:{" "}
                    <strong>
                      {snap.device.real_connected && !snap.device.info.is_virtual
                        ? `v${snap.device.info.fw_major}.${snap.device.info.fw_minor}`
                        : "Disconnected"}
                    </strong>
                  </span>
                  <label className="check-label" style={{ fontSize: 14 }}>
                    <input
                      type="checkbox"
                      checked={draft.auto_check_updates ?? true}
                      onChange={(e) =>
                        setDraft({ ...draft, auto_check_updates: e.target.checked })
                      }
                    />
                    Auto-check on startup
                  </label>
                </div>
              </div>

              {otaError && (
                <div className="card-box" style={{ borderColor: "var(--danger)", color: "var(--danger)", fontSize: 14 }}>
                  {otaError}
                </div>
              )}

              {otaResult && (
                <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                  <div className="card-box" style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                    <div className="row" style={{ justifyContent: "space-between" }}>
                      <strong style={{ color: "var(--oled-yellow)", fontSize: 16 }}>
                        Latest Release: {otaResult.release_name} ({otaResult.latest_tag})
                      </strong>
                      <button
                        type="button"
                        className="small"
                        onClick={() => openUrl(otaResult.release_url).catch(() => {})}
                      >
                        OPEN GITHUB ↗
                      </button>
                    </div>
                    {otaResult.notes && (
                      <pre className="log-pre" style={{ maxHeight: 110, whiteSpace: "pre-wrap" }}>
                        {otaResult.notes}
                      </pre>
                    )}
                  </div>

                  <div className="card-box row" style={{ justifyContent: "space-between" }}>
                    <div>
                      <div style={{ fontSize: 15, color: "var(--oled-blue)" }}>
                        Desktop App (v{otaResult.current_app_version} → v{otaResult.latest_version})
                      </div>
                      <div style={{ fontSize: 13, color: "var(--muted)" }}>
                        {otaResult.app_asset
                          ? `${otaResult.app_asset.name} (${(otaResult.app_asset.size_bytes / (1024 * 1024)).toFixed(1)} MB)`
                          : "No matching OS installer asset found in this release."}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={otaResult.app_update_available ? "ok" : "small"}
                      disabled={!otaResult.app_asset || otaBusy}
                      onClick={handleOtaApp}
                    >
                      {otaResult.app_update_available ? "DOWNLOAD & INSTALL" : "RE-DOWNLOAD"}
                    </button>
                  </div>

                  <div className="card-box row" style={{ justifyContent: "space-between" }}>
                    <div>
                      <div style={{ fontSize: 15, color: "var(--ok)" }}>
                        RP2040 Firmware ({otaResult.current_fw_version ? `v${otaResult.current_fw_version}` : "not connected"})
                      </div>
                      <div style={{ fontSize: 13, color: "var(--muted)" }}>
                        {otaResult.fw_asset
                          ? `${otaResult.fw_asset.name} (${(otaResult.fw_asset.size_bytes / 1024).toFixed(1)} KB)`
                          : "No firmware .zip asset found in this release."}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={otaResult.fw_update_available ? "ok" : "small"}
                      disabled={!otaResult.fw_asset || !rs.available || otaBusy}
                      onClick={handleOtaFirmware}
                    >
                      {otaResult.fw_update_available ? "OTA FLASH FW" : "FLASH RELEASE FW"}
                    </button>
                  </div>
                </div>
              )}

              {fwReport && (
                <div className="card-box" style={{ borderColor: "var(--ok)", fontSize: 14, color: "var(--ok)" }}>
                  <div>{fwReport.message}</div>
                </div>
              )}
            </div>
          )}

          {tab === "system" && (
            <>
              <div className="card-box">
                <div style={{ fontSize: 15, color: "var(--oled-blue)", marginBottom: 4 }}>
                  Data Dir & Local Control API
                </div>
                <div style={{ fontSize: 14, color: "var(--muted)", userSelect: "text" }}>
                  Config: <code>{snap.data_dir}/state.json</code> ({snap.backups.length} auto-backups)
                  <br />
                  CLI API: <code>http://127.0.0.1:{snap.http_port}/api/v1/status</code>
                </div>
              </div>

              <div className="card-box">
                <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                  <span style={{ fontSize: 15, color: "var(--oled-yellow)" }}>
                    Linux udev rules (non-root USB access)
                  </span>
                  <button
                    className="small"
                    onClick={() => {
                      navigator.clipboard.writeText(udev);
                      onToast("Copied udev rules!");
                    }}
                  >
                    COPY
                  </button>
                </div>
                <pre className="log-pre">{udev}</pre>
              </div>
            </>
          )}

          <div className="row" style={{ justifyContent: "flex-end" }}>
            <button onClick={onClose}>Cancel</button>
            <button
              className="primary"
              onClick={() => {
                onSave(draft);
                onClose();
              }}
            >
              Save Settings
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
