// Where the sidebar's row menu sits, and which taps only close the phone drawer.

// A question opened from the drawer sits above it. Its buttons take the tap.
const DRAWER_KEEP = ".side, .sheets-toggle, .bar, [data-row-menu], .settings, .confirm, .confirm-scrim, .removal-ask, .item-sheet, .toast";

export function placeRowMenu(x, y, size, frame, anchor) {
  const margin = 8;
  const width = Math.max(0, size?.width || 0);
  const height = Math.max(0, size?.height || 0);
  let left = x;
  let top = y;
  if (left + width > frame.width - margin) left = frame.width - width - margin;
  if (left < margin) left = margin;
  if (top + height > frame.height - margin) {
    const anchorTop = anchor && Number.isFinite(anchor.top) ? anchor.top : y;
    const above = anchorTop - height - 4;
    top = above >= margin ? above : Math.max(margin, frame.height - height - margin);
  }
  if (top < margin) top = margin;
  return { left: Math.round(left), top: Math.round(top) };
}

export function swallowDrawerTap(node, { drawer, narrow }) {
  if (!drawer || !narrow) return false;
  const target = node && typeof node.closest === "function"
    ? node
    : node?.parentElement && typeof node.parentElement.closest === "function"
      ? node.parentElement
      : null;
  if (!target) return false;
  if (target.closest(DRAWER_KEEP)) return false;
  return true;
}

export function part(tag, className, ...children) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.append(...children);
  return node;
}

export function command(label, run, className = "") {
  const button = part("button", className, label);
  button.type = "button";
  button.addEventListener("click", run);
  return button;
}

export function itemIcon(kind) {
  const paths = {
    folder: "M2 5h8l2 3h10v12H2Z",
    page: "M5 2h9l5 5v15H5ZM14 2v6h5M8 12h8M8 16h5",
    rename: "m4 16 12-12 4 4L8 20l-5 1ZM13 7l4 4",
    move: "M3 15v5h18v-5M6 15v-3q0-5 5-5h7M14 3l4 4-4 4",
    settings: "M2 7h4m4 0h12M2 17h12m4 0h4M6 5h4v4H6ZM14 15h4v4h-4Z",
    add: "M12 4v16M4 12h16",
  };
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", "item-icon");
  const path = document.createElementNS(svg.namespaceURI, "path");
  path.setAttribute("d", paths[kind]);
  svg.append(path);
  return svg;
}

export function itemLabel(kind, name, detail) {
  return part("span", "item-label", itemIcon(kind),
    part("span", "", part("strong", "", name), part("small", "", detail)));
}

export function segments(label, choices, selected, change) {
  const group = part("div", "item-segments");
  group.setAttribute("role", "group");
  group.setAttribute("aria-label", label);
  for (const [value, text] of choices) {
    const button = command(text, () => {
      for (const other of group.children) other.setAttribute("aria-pressed", String(other === button));
      change(value);
    });
    button.setAttribute("aria-pressed", String(value === selected));
    group.append(button);
  }
  return group;
}
