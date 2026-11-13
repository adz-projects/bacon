export interface Shortcut {
  ctrl: boolean;
  shift: boolean;
  alt: boolean;
  key: string;
}

/** Parse a config string like "Ctrl+K" or "Ctrl+Shift+K". Cmd maps to ctrl
    so the same setting works on both platforms. */
export function parseShortcut(spec: string): Shortcut | null {
  const parts = spec
    .split('+')
    .map((p) => p.trim().toLowerCase())
    .filter(Boolean);
  if (parts.length === 0) return null;
  const key = parts[parts.length - 1];
  if (!key || key === 'ctrl' || key === 'shift' || key === 'alt' || key === 'cmd') return null;
  return {
    ctrl: parts.includes('ctrl') || parts.includes('cmd'),
    shift: parts.includes('shift'),
    alt: parts.includes('alt'),
    key,
  };
}

export function matchesShortcut(e: KeyboardEvent, shortcut: Shortcut): boolean {
  return (
    e.ctrlKey === shortcut.ctrl &&
    e.shiftKey === shortcut.shift &&
    e.altKey === shortcut.alt &&
    e.key.toLowerCase() === shortcut.key
  );
}
