import React, { useEffect, useRef, useState } from "react";

export interface DialogField {
  key: string;
  label: string;
  value: string;
  placeholder?: string;
}

export type DialogState =
  | {
      kind: "form";
      title: string;
      fields: DialogField[];
      confirmLabel: string;
      onSubmit: (values: Record<string, string>) => void;
    }
  | {
      kind: "confirm";
      title: string;
      message: string;
      confirmLabel: string;
      danger?: boolean;
      onConfirm: () => void;
    };

interface Props {
  dialog: DialogState;
  onCancel: () => void;
}

export const DialogModal: React.FC<Props> = ({ dialog, onCancel }) => {
  const [values, setValues] = useState<Record<string, string>>(() => {
    if (dialog.kind !== "form") return {};
    const init: Record<string, string> = {};
    for (const f of dialog.fields) init[f.key] = f.value;
    return init;
  });
  const firstInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (dialog.kind === "form") {
      const init: Record<string, string> = {};
      for (const f of dialog.fields) init[f.key] = f.value;
      setValues(init);
      const t = window.setTimeout(() => {
        firstInputRef.current?.focus();
        firstInputRef.current?.select();
      }, 15);
      return () => window.clearTimeout(t);
    }
    return undefined;
  }, [dialog]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onCancel();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onCancel]);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (dialog.kind === "form") {
      dialog.onSubmit(values);
    } else {
      dialog.onConfirm();
    }
  };

  return (
    <div className="modal-backdrop" style={{ zIndex: 1100 }} onClick={onCancel}>
      <form
        className="modal-box"
        style={{ maxWidth: 440 }}
        onClick={(e) => e.stopPropagation()}
        onSubmit={handleSubmit}
      >
        <div className="modal-header">
          <span className="modal-title">{dialog.title}</span>
          <button type="button" className="small" onClick={onCancel}>
            X
          </button>
        </div>

        <div className="modal-body">
          {dialog.kind === "form" ? (
            dialog.fields.map((f, idx) => (
              <div className="field" key={f.key}>
                <label>{f.label}</label>
                <input
                  ref={idx === 0 ? firstInputRef : undefined}
                  type="text"
                  value={values[f.key] ?? ""}
                  placeholder={f.placeholder}
                  onChange={(e) =>
                    setValues((cur) => ({ ...cur, [f.key]: e.target.value }))
                  }
                />
              </div>
            ))
          ) : (
            <div style={{ fontSize: 17, color: "var(--text)" }}>{dialog.message}</div>
          )}

          <div className="row" style={{ justifyContent: "flex-end", marginTop: 4 }}>
            <button type="button" onClick={onCancel}>
              Cancel
            </button>
            <button
              type="submit"
              className={dialog.kind === "confirm" && dialog.danger ? "danger" : "primary"}
              autoFocus={dialog.kind === "confirm"}
            >
              {dialog.confirmLabel}
            </button>
          </div>
        </div>
      </form>
    </div>
  );
};
