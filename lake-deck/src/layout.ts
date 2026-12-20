export type PanelId = "canvas" | "inspector" | "sidebar";
export type DockSide = "left" | "right" | "top" | "bottom";
export type PanelDropZone =
  | { kind: "swap"; target: PanelId }
  | { kind: "dock"; side: DockSide };

export interface WorkspaceLayout {
  dockPanel: PanelId;
  dockSide: DockSide;
  mainFirst: PanelId;
  mainSecond: PanelId;
  mainDir: "vertical" | "horizontal";
  dockSize: number; // px (220..520 for left/right, 200..440 for top/bottom)
  mainRatio: number; // 0.25..0.75 share of mainFirst
  collapsed: {
    sidebar: boolean;
    inspector: boolean;
  };
}

export const COLLAPSED_PANEL_SIZE = 34;

export const DEFAULT_LAYOUT: WorkspaceLayout = {
  dockPanel: "sidebar",
  dockSide: "right",
  mainFirst: "canvas",
  mainSecond: "inspector",
  mainDir: "vertical",
  dockSize: 296,
  mainRatio: 0.62,
  collapsed: {
    sidebar: true,
    inspector: true,
  },
};

export const PANEL_LABELS: Record<PanelId, string> = {
  canvas: "MACROPAD",
  inspector: "INSPECTOR",
  sidebar: "ACTIONS",
};

const STORAGE_KEY = "lake-deck-workspace-layout-v1";
const ALL_PANELS: PanelId[] = ["canvas", "inspector", "sidebar"];

function isPanelId(v: unknown): v is PanelId {
  return v === "canvas" || v === "inspector" || v === "sidebar";
}

function isDockSide(v: unknown): v is DockSide {
  return v === "left" || v === "right" || v === "top" || v === "bottom";
}

export function clampDockSize(size: number, side: DockSide): number {
  const isHoriz = side === "left" || side === "right";
  const min = isHoriz ? 220 : 200;
  const max = isHoriz ? 520 : 440;
  if (!Number.isFinite(size)) return isHoriz ? 296 : 260;
  return Math.max(min, Math.min(max, Math.round(size)));
}

export function clampMainRatio(ratio: number): number {
  if (!Number.isFinite(ratio)) return 0.58;
  return Math.max(0.25, Math.min(0.75, ratio));
}

export function loadWorkspaceLayout(): WorkspaceLayout {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return { ...DEFAULT_LAYOUT };
    const parsed = JSON.parse(raw) as Partial<WorkspaceLayout>;
    if (
      !isPanelId(parsed.dockPanel) ||
      !isPanelId(parsed.mainFirst) ||
      !isPanelId(parsed.mainSecond) ||
      !isDockSide(parsed.dockSide)
    ) {
      return { ...DEFAULT_LAYOUT };
    }
    const unique = new Set([parsed.dockPanel, parsed.mainFirst, parsed.mainSecond]);
    if (unique.size !== ALL_PANELS.length) {
      return { ...DEFAULT_LAYOUT };
    }
    const mainDir =
      parsed.mainDir === "horizontal" || parsed.mainDir === "vertical"
        ? parsed.mainDir
        : parsed.dockSide === "left" || parsed.dockSide === "right"
          ? "vertical"
          : "horizontal";
    const collapsed = {
      sidebar:
        typeof parsed.collapsed?.sidebar === "boolean"
          ? parsed.collapsed.sidebar
          : DEFAULT_LAYOUT.collapsed.sidebar,
      inspector:
        typeof parsed.collapsed?.inspector === "boolean"
          ? parsed.collapsed.inspector
          : DEFAULT_LAYOUT.collapsed.inspector,
    };
    return {
      dockPanel: parsed.dockPanel,
      dockSide: parsed.dockSide,
      mainFirst: parsed.mainFirst,
      mainSecond: parsed.mainSecond,
      mainDir,
      dockSize: clampDockSize(parsed.dockSize ?? DEFAULT_LAYOUT.dockSize, parsed.dockSide),
      mainRatio: clampMainRatio(parsed.mainRatio ?? DEFAULT_LAYOUT.mainRatio),
      collapsed,
    };
  } catch {
    return { ...DEFAULT_LAYOUT };
  }
}

export function saveWorkspaceLayout(layout: WorkspaceLayout): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(layout));
  } catch {
    // ignore storage quota errors
  }
}

export function applyPanelDrop(
  layout: WorkspaceLayout,
  src: PanelId,
  zone: PanelDropZone
): WorkspaceLayout {
  if (zone.kind === "swap") {
    if (src === zone.target) return layout;
    const swap = (p: PanelId): PanelId =>
      p === src ? zone.target : p === zone.target ? src : p;
    return {
      ...layout,
      dockPanel: swap(layout.dockPanel),
      mainFirst: swap(layout.mainFirst),
      mainSecond: swap(layout.mainSecond),
    };
  }

  const ordered = [layout.dockPanel, layout.mainFirst, layout.mainSecond];
  const others = ordered.filter((p) => p !== src);
  const nextIsHoriz = zone.side === "left" || zone.side === "right";
  const prevIsHoriz = layout.dockSide === "left" || layout.dockSide === "right";
  const nextDockSize =
    nextIsHoriz === prevIsHoriz
      ? clampDockSize(layout.dockSize, zone.side)
      : nextIsHoriz
        ? 296
        : 260;

  return {
    dockPanel: src,
    dockSide: zone.side,
    mainFirst: others[0],
    mainSecond: others[1],
    mainDir: nextIsHoriz ? "vertical" : "horizontal",
    dockSize: nextDockSize,
    mainRatio: layout.mainRatio,
    collapsed: layout.collapsed,
  };
}
