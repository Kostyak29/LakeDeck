import React, { useMemo, useState } from "react";
import type { BuiltinActionDescriptor, InstalledPlugin } from "../types";
import { useDnd } from "../dnd";
import { PanelArrow, handleCollapsibleHeaderClick } from "./PanelArrow";

interface Props {
  builtinActions: BuiltinActionDescriptor[];
  plugins: InstalledPlugin[];
  onQuickAssign: (payload: string) => void;
  panelDragHandle?: React.ReactNode;
  collapsed?: boolean;
  onToggleCollapse?: () => void;
  collapseArrow?: string;
  expandArrow?: string;
  verticalStrip?: boolean;
}

interface SidebarEntry {
  key: string;
  name: string;
  tooltip: string;
  glyph: string;
  bgColor: string;
  supportsEncoder: boolean;
  dragPayload: string;
}

export const ActionsSidebar: React.FC<Props> = ({
  builtinActions,
  plugins,
  onQuickAssign,
  panelDragHandle,
  collapsed: isPanelCollapsed = false,
  onToggleCollapse,
  collapseArrow = "▶",
  expandArrow = "◀",
  verticalStrip = true,
}) => {
  const dnd = useDnd();
  const [search, setSearch] = useState("");
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});

  const categories = useMemo(() => {
    const q = search.trim().toLowerCase();
    const map = new Map<string, SidebarEntry[]>();

    for (const a of builtinActions) {
      if (
        q &&
        !a.name.toLowerCase().includes(q) &&
        !a.category.toLowerCase().includes(q) &&
        !a.tooltip.toLowerCase().includes(q)
      ) {
        continue;
      }
      const list = map.get(a.category) ?? [];
      list.push({
        key: a.uuid,
        name: a.name,
        tooltip: a.tooltip,
        glyph: a.icon_glyph,
        bgColor: a.bg_color,
        supportsEncoder: !!a.supports_encoder,
        dragPayload: JSON.stringify({
          source: "builtin",
          descriptor: a,
        }),
      });
      map.set(a.category, list);
    }

    for (const p of plugins) {
      const cat = p.manifest.Category || p.manifest.Name;
      for (const ma of p.manifest.Actions) {
        if (
          q &&
          !ma.Name.toLowerCase().includes(q) &&
          !cat.toLowerCase().includes(q) &&
          !(ma.Tooltip || "").toLowerCase().includes(q)
        ) {
          continue;
        }
        const list = map.get(cat) ?? [];
        list.push({
          key: `${p.uuid}:${ma.UUID}`,
          name: ma.Name,
          tooltip: ma.Tooltip || p.manifest.Name,
          glyph: "PLG",
          bgColor: "#2e204f",
          supportsEncoder: (ma.Controllers || []).includes("Encoder"),
          dragPayload: JSON.stringify({
            source: "plugin",
            plugin_uuid: p.uuid,
            action: ma,
          }),
        });
        map.set(cat, list);
      }
    }

    return Array.from(map.entries());
  }, [builtinActions, plugins, search]);

  if (isPanelCollapsed) {
    return (
      <button
        type="button"
        className={`panel-collapsed-tab ${verticalStrip ? "vertical" : "horizontal"}`}
        onClick={onToggleCollapse}
        title="Show Actions panel"
      >
        <span className="panel-collapsed-arrow">
          <PanelArrow dir={expandArrow} />
        </span>
        <span className="panel-collapsed-label">ACTIONS</span>
      </button>
    );
  }

  return (
    <aside className="sidebar">
      <div className="sidebar-header">
        <div
          className={`row ${onToggleCollapse ? "collapsible-header" : ""}`}
          style={{ gap: 6, justifyContent: "space-between", flexWrap: "nowrap" }}
          onClick={(e) => handleCollapsibleHeaderClick(e, onToggleCollapse)}
          title={onToggleCollapse ? "Click header to hide Actions panel" : undefined}
        >
          <div className="row" style={{ gap: 6, flexWrap: "nowrap", minWidth: 0 }}>
            {panelDragHandle}
            <div className="section-title" style={{ fontSize: 10, color: "var(--accent-bright)" }}>
              ACTIONS
            </div>
          </div>
          {onToggleCollapse && (
            <button
              type="button"
              className="small panel-collapse-btn"
              onClick={onToggleCollapse}
              title="Hide Actions panel"
              aria-label="Hide Actions panel"
            >
              <PanelArrow dir={collapseArrow} />
            </button>
          )}
        </div>
        <input
          type="text"
          placeholder="Search actions & plugins..."
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
      </div>

      <div className="sidebar-list">
        {categories.map(([cat, items]) => {
          const isCollapsed = !!collapsed[cat];
          return (
            <div key={cat} className="cat-group">
              <button
                className="cat-header"
                onClick={() => setCollapsed((prev) => ({ ...prev, [cat]: !prev[cat] }))}
              >
                <span>{cat.toUpperCase()}</span>
                <span>{isCollapsed ? "+" : "-"}</span>
              </button>
              {!isCollapsed && (
                <div className="cat-items">
                  {items.map((item) => (
                    <div
                      key={item.key}
                      className="action-item"
                      onPointerDown={(e) => {
                        dnd.startActionDrag(e, {
                          payload: item.dragPayload,
                          name: item.name,
                          glyph: item.glyph,
                          bgColor: item.bgColor,
                          supportsEncoder: item.supportsEncoder,
                        });
                      }}
                      onDoubleClick={() => onQuickAssign(item.dragPayload)}
                      title={`${item.tooltip} (Drag to key or double-click to assign)`}
                    >
                      <div className="action-glyph" style={{ background: item.bgColor }}>
                        {item.glyph}
                      </div>
                      <div className="action-meta">
                        <span className="action-name">{item.name}</span>
                        <span className="action-tip">{item.tooltip}</span>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </div>
          );
        })}
        {categories.length === 0 && (
          <div style={{ color: "var(--muted)", textAlign: "center", padding: 18 }}>
            No matching actions
          </div>
        )}
      </div>
    </aside>
  );
};
