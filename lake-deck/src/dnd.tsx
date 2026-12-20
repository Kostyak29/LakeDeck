import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import { PANEL_LABELS, type DockSide, type PanelDropZone, type PanelId } from "./layout";

export type DragItem =
  | {
      kind: "action";
      payload: string;
      name: string;
      glyph: string;
      bgColor: string;
      supportsEncoder: boolean;
    }
  | {
      kind: "slot";
      fromIndex: number;
      label: string;
      previewSrc: string;
    }
  | {
      kind: "panel";
      panelId: PanelId;
      label: string;
    };

interface DndHandlers {
  onDropAction: (slotIndex: number, payload: string) => void;
  onSwapSlots: (from: number, to: number) => void;
  onDropEncoderAction: (payload: string) => void;
  onDropPanel: (src: PanelId, zone: PanelDropZone) => void;
}

interface DndContextValue {
  activeDrag: DragItem | null;
  hoverSlot: number | null;
  hoverEncoder: boolean;
  hoverPanelZone: PanelDropZone | null;
  startActionDrag: (
    e: React.PointerEvent,
    data: Omit<Extract<DragItem, { kind: "action" }>, "kind">
  ) => void;
  startSlotDrag: (
    e: React.PointerEvent,
    data: Omit<Extract<DragItem, { kind: "slot" }>, "kind">
  ) => void;
  startPanelDrag: (e: React.PointerEvent, panelId: PanelId) => void;
  wasRecentDrag: () => boolean;
}

const DndContext = createContext<DndContextValue | null>(null);

export function useDnd(): DndContextValue {
  const ctx = useContext(DndContext);
  if (!ctx) throw new Error("useDnd must be used inside <DndProvider>");
  return ctx;
}

interface PendingDrag {
  item: DragItem;
  startX: number;
  startY: number;
  active: boolean;
}

const ACTIVATION_PX = 6;

function hitTestActionOrSlot(
  x: number,
  y: number,
  item: DragItem
): { slot: number | null; encoder: boolean } {
  const els = document.elementsFromPoint(x, y);
  let slot: number | null = null;
  let encoder = false;
  for (const el of els) {
    if (slot === null && el instanceof HTMLElement && el.dataset.dropSlot !== undefined) {
      const n = Number(el.dataset.dropSlot);
      if (Number.isInteger(n)) slot = n;
    }
    if (
      !encoder &&
      item.kind === "action" &&
      item.supportsEncoder &&
      el instanceof HTMLElement &&
      el.dataset.dropEncoder === "true"
    ) {
      encoder = true;
    }
    if (slot !== null || encoder) break;
  }
  return { slot, encoder };
}

function hitTestPanelZone(x: number, y: number, src: PanelId): PanelDropZone | null {
  const root = document.querySelector<HTMLElement>("[data-workspace-root='true']");
  if (!root) return null;
  const r = root.getBoundingClientRect();
  if (x < r.left || x > r.right || y < r.top || y > r.bottom) return null;

  const bandX = Math.max(64, Math.min(120, r.width * 0.16));
  const bandY = Math.max(64, Math.min(120, r.height * 0.16));

  const dLeft = x - r.left;
  const dRight = r.right - x;
  const dTop = y - r.top;
  const dBottom = r.bottom - y;

  const allEdges: { side: DockSide; dist: number; band: number }[] = [
    { side: "left", dist: dLeft, band: bandX },
    { side: "right", dist: dRight, band: bandX },
    { side: "top", dist: dTop, band: bandY },
    { side: "bottom", dist: dBottom, band: bandY },
  ];
  const edgeCandidates = allEdges.filter((c) => c.dist < c.band);

  if (edgeCandidates.length > 0) {
    edgeCandidates.sort((a, b) => a.dist - b.dist);
    return { kind: "dock", side: edgeCandidates[0].side };
  }

  const els = document.elementsFromPoint(x, y);
  for (const el of els) {
    if (el instanceof HTMLElement && el.dataset.panelId) {
      const target = el.dataset.panelId as PanelId;
      if (target !== src) {
        return { kind: "swap", target };
      }
      return null;
    }
  }
  return null;
}

export const DndProvider: React.FC<DndHandlers & { children: React.ReactNode }> = ({
  onDropAction,
  onSwapSlots,
  onDropEncoderAction,
  onDropPanel,
  children,
}) => {
  const handlersRef = useRef<DndHandlers>({
    onDropAction,
    onSwapSlots,
    onDropEncoderAction,
    onDropPanel,
  });
  handlersRef.current = {
    onDropAction,
    onSwapSlots,
    onDropEncoderAction,
    onDropPanel,
  };

  const pendingRef = useRef<PendingDrag | null>(null);
  const lastDragEndRef = useRef(0);
  const [activeDrag, setActiveDrag] = useState<DragItem | null>(null);
  const [pointer, setPointer] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [hoverSlot, setHoverSlot] = useState<number | null>(null);
  const [hoverEncoder, setHoverEncoder] = useState(false);
  const [hoverPanelZone, setHoverPanelZone] = useState<PanelDropZone | null>(null);

  const hoverSlotRef = useRef<number | null>(null);
  const hoverEncoderRef = useRef(false);
  const hoverPanelZoneRef = useRef<PanelDropZone | null>(null);

  const resetVisuals = useCallback(() => {
    setActiveDrag(null);
    setHoverSlot(null);
    setHoverEncoder(false);
    setHoverPanelZone(null);
    hoverSlotRef.current = null;
    hoverEncoderRef.current = false;
    hoverPanelZoneRef.current = null;
    document.body.classList.remove("is-dragging");
  }, []);

  const beginPending = useCallback((e: React.PointerEvent, item: DragItem) => {
    if (e.button !== 0) return;
    pendingRef.current = {
      item,
      startX: e.clientX,
      startY: e.clientY,
      active: false,
    };
  }, []);

  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      const p = pendingRef.current;
      if (!p) return;
      if (!p.active) {
        if (Math.hypot(e.clientX - p.startX, e.clientY - p.startY) < ACTIVATION_PX) {
          return;
        }
        p.active = true;
        document.body.classList.add("is-dragging");
        setActiveDrag(p.item);
      }

      setPointer({ x: e.clientX, y: e.clientY });

      if (p.item.kind === "panel") {
        const zone = hitTestPanelZone(e.clientX, e.clientY, p.item.panelId);
        hoverPanelZoneRef.current = zone;
        setHoverPanelZone(zone);
      } else {
        const { slot, encoder } = hitTestActionOrSlot(e.clientX, e.clientY, p.item);
        hoverSlotRef.current = slot;
        hoverEncoderRef.current = encoder;
        setHoverSlot(slot);
        setHoverEncoder(encoder);
      }
    };

    const onUp = () => {
      const p = pendingRef.current;
      pendingRef.current = null;
      if (!p || !p.active) return;

      lastDragEndRef.current = performance.now();
      const h = handlersRef.current;
      const slot = hoverSlotRef.current;
      const enc = hoverEncoderRef.current;
      const zone = hoverPanelZoneRef.current;
      resetVisuals();

      if (p.item.kind === "action") {
        if (enc) {
          h.onDropEncoderAction(p.item.payload);
        } else if (slot !== null) {
          h.onDropAction(slot, p.item.payload);
        }
      } else if (p.item.kind === "slot") {
        if (slot !== null && slot !== p.item.fromIndex) {
          h.onSwapSlots(p.item.fromIndex, slot);
        }
      } else if (p.item.kind === "panel" && zone) {
        h.onDropPanel(p.item.panelId, zone);
      }
    };

    const onCancel = () => {
      if (!pendingRef.current) return;
      pendingRef.current = null;
      resetVisuals();
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && pendingRef.current) {
        pendingRef.current = null;
        resetVisuals();
      }
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("keydown", onKeyDown);
      document.body.classList.remove("is-dragging");
    };
  }, [resetVisuals]);

  const startActionDrag = useCallback(
    (e: React.PointerEvent, data: Omit<Extract<DragItem, { kind: "action" }>, "kind">) => {
      beginPending(e, { kind: "action", ...data });
    },
    [beginPending]
  );

  const startSlotDrag = useCallback(
    (e: React.PointerEvent, data: Omit<Extract<DragItem, { kind: "slot" }>, "kind">) => {
      beginPending(e, { kind: "slot", ...data });
    },
    [beginPending]
  );

  const startPanelDrag = useCallback(
    (e: React.PointerEvent, panelId: PanelId) => {
      e.preventDefault();
      beginPending(e, { kind: "panel", panelId, label: PANEL_LABELS[panelId] });
    },
    [beginPending]
  );

  const wasRecentDrag = useCallback(() => {
    return performance.now() - lastDragEndRef.current < 160;
  }, []);

  const panelHint =
    activeDrag?.kind === "panel" && hoverPanelZone
      ? hoverPanelZone.kind === "dock"
        ? `DOCK ${hoverPanelZone.side.toUpperCase()}`
        : `SWAP WITH ${PANEL_LABELS[hoverPanelZone.target]}`
      : null;

  return (
    <DndContext.Provider
      value={{
        activeDrag,
        hoverSlot,
        hoverEncoder,
        hoverPanelZone,
        startActionDrag,
        startSlotDrag,
        startPanelDrag,
        wasRecentDrag,
      }}
    >
      {children}

      {activeDrag && (
        <div
          className="dnd-ghost"
          style={{ left: pointer.x + 14, top: pointer.y + 14 }}
        >
          {activeDrag.kind === "slot" && (
            <div className="dnd-ghost-slot">
              <img src={activeDrag.previewSrc} alt={activeDrag.label} />
              <span>{activeDrag.label}</span>
            </div>
          )}
          {activeDrag.kind === "action" && (
            <div className="dnd-ghost-pill">
              <span
                className="action-glyph"
                style={{ background: activeDrag.bgColor, width: 24, height: 24, fontSize: 7 }}
              >
                {activeDrag.glyph}
              </span>
              <span>{activeDrag.name}</span>
            </div>
          )}
          {activeDrag.kind === "panel" && (
            <div className="dnd-ghost-pill panel">
              <span style={{ color: "var(--oled-yellow)" }}>⋮⋮</span>
              <span>{activeDrag.label}</span>
              {panelHint && (
                <span className="dnd-ghost-hint">{panelHint}</span>
              )}
            </div>
          )}
        </div>
      )}
    </DndContext.Provider>
  );
};
