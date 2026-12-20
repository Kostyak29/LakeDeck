import React from "react";

export const PanelArrow: React.FC<{ dir: string; size?: number }> = ({
  dir,
  size = 10,
}) => {
  const points =
    dir === "▶"
      ? "2.5,1 8.5,5 2.5,9"
      : dir === "◀"
        ? "7.5,1 1.5,5 7.5,9"
        : dir === "▲"
          ? "1,7.5 5,1.5 9,7.5"
          : "1,2.5 5,8.5 9,2.5";

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 10 10"
      aria-hidden="true"
      style={{ display: "block", flexShrink: 0 }}
    >
      <polygon points={points} fill="currentColor" />
    </svg>
  );
};

export function handleCollapsibleHeaderClick(
  e: React.MouseEvent,
  onToggleCollapse?: () => void
): void {
  if (!onToggleCollapse) return;
  const target = e.target as HTMLElement | null;
  if (target?.closest("button, input, select, textarea, a, .panel-grip")) {
    return;
  }
  onToggleCollapse();
}
