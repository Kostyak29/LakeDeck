import React, { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import type { FullUiSnapshot } from "../types";
import { api } from "../api";

interface Props {
  snap: FullUiSnapshot;
  onClose: () => void;
  onSnapshot: (s: FullUiSnapshot) => void;
  onToast: (msg: string, isErr?: boolean) => void;
}

export const PluginsModal: React.FC<Props> = ({ snap, onClose, onSnapshot, onToast }) => {
  const [logText, setLogText] = useState<string | null>(null);
  const [logTitle, setLogTitle] = useState<string>("");

  const handleInstallFile = async () => {
    const file = await open({
      multiple: false,
      filters: [{ name: "Stream Deck Plugin", extensions: ["streamDeckPlugin", "zip"] }],
    });
    if (typeof file === "string") {
      try {
        const next = await api.installPlugin(file);
        onSnapshot(next);
        onToast("Plugin installed & started!");
      } catch (e) {
        onToast(String(e), true);
      }
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-box" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <span className="modal-title">PLUGINS (ELGATO SDK v2 / OPENACTION)</span>
          <button className="small" onClick={onClose}>CLOSE</button>
        </div>
        <div className="modal-body">
          <div className="row" style={{ justifyContent: "space-between" }}>
            <div style={{ fontSize: 15, color: "var(--muted)" }}>
              WebSocket: <code>ws://127.0.0.1:{snap.ws_port}</code> • HTTP: <code>http://127.0.0.1:{snap.http_port}</code>
            </div>
            <button className="primary" onClick={handleInstallFile}>
              Install .streamDeckPlugin
            </button>
          </div>

          <div style={{ fontSize: 14, color: "var(--muted)" }}>
            Tip: Drag & drop any <code>.streamDeckPlugin</code> archive directly onto the LAKE Deck window.
          </div>

          {snap.plugins.length === 0 ? (
            <div className="card-box" style={{ textAlign: "center", color: "var(--muted)" }}>
              No third-party plugins installed yet. Try installing <code>sample-plugins/com.lake.counter.streamDeckPlugin</code>!
            </div>
          ) : (
            snap.plugins.map((p) => (
              <div key={p.uuid} className="card-box" style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 10 }}>
                <div>
                  <div className="row">
                    <strong style={{ color: "var(--accent-bright)" }}>{p.manifest.Name}</strong>
                    <span className={`status-pill ${p.running ? "usb" : ""}`}>
                      {p.running ? "RUNNING" : p.enabled ? "STOPPED" : "DISABLED"}
                    </span>
                    <span style={{ fontSize: 14, color: "var(--muted)" }}>v{p.manifest.Version}</span>
                  </div>
                  <div style={{ fontSize: 14, color: "var(--muted)" }}>
                    {p.uuid} • {p.manifest.Actions.length} action(s) • by {p.manifest.Author || "Unknown"}
                  </div>
                </div>
                <div className="row">
                  <button
                    className="small"
                    onClick={async () => {
                      const txt = await api.readPluginLog(p.uuid);
                      setLogTitle(`${p.uuid}.log`);
                      setLogText(txt);
                    }}
                  >
                    LOG
                  </button>
                  <button
                    className="small"
                    onClick={async () => {
                      try {
                        onSnapshot(await api.setPluginEnabled(p.uuid, !p.enabled));
                      } catch (e) {
                        onToast(String(e), true);
                      }
                    }}
                  >
                    {p.enabled ? "DISABLE" : "ENABLE"}
                  </button>
                  <button
                    className="small danger"
                    onClick={async () => {
                      onSnapshot(await api.uninstallPlugin(p.uuid));
                      onToast("Plugin uninstalled");
                    }}
                  >
                    REMOVE
                  </button>
                </div>
              </div>
            ))
          )}

          {logText !== null && (
            <div className="card-box">
              <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                <span style={{ color: "var(--oled-yellow)" }}>{logTitle}</span>
                <button className="small" onClick={() => setLogText(null)}>Hide</button>
              </div>
              <pre className="log-pre">{logText}</pre>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
