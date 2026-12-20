import React, { useEffect, useState } from "react";

interface Props {
  value: string;
  onChange: (combo: string) => void;
}

export const HotkeyRecorder: React.FC<Props> = ({ value, onChange }) => {
  const [recording, setRecording] = useState(false);

  useEffect(() => {
    if (!recording) return;
    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      const key = e.key;
      if (["Control", "Shift", "Alt", "Meta"].includes(key)) return;
      const parts: string[] = [];
      if (e.metaKey || e.ctrlKey) parts.push("CmdOrCtrl");
      if (e.altKey) parts.push("Alt");
      if (e.shiftKey) parts.push("Shift");
      const norm =
        key === " "
          ? "Space"
          : key === "/"
          ? "Slash"
          : key.length === 1
          ? key.toUpperCase()
          : key;
      parts.push(norm);
      onChange(parts.join("+"));
      setRecording(false);
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [recording, onChange]);

  return (
    <div className="row">
      <input
        type="text"
        value={value}
        style={{ flex: 1 }}
        onChange={(e) => onChange(e.target.value)}
        placeholder="e.g. CmdOrCtrl+Shift+P"
      />
      <button
        className={recording ? "primary" : ""}
        onClick={() => setRecording((r) => !r)}
      >
        {recording ? "PRESS KEYS..." : "RECORD"}
      </button>
    </div>
  );
};
