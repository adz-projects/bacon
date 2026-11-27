// Note zoom (Ctrl+= / Ctrl+- / Ctrl+0): only the note's text grows or
// shrinks - the open note or source, its title and body - while the rest of
// the window (lists, panes, chat, controls) stays as it is. It is a CSS
// factor (`--note-zoom`, base.css) on the editor's font, not the webview's
// page zoom, so it works the same on every platform.

export const ZOOM_MIN = 0.5;
export const ZOOM_MAX = 2;
export const ZOOM_STEP = 0.1;

/** Zoom within range, rounded to two decimals so steps never drift. */
export function clampZoom(z: number): number {
  if (!Number.isFinite(z)) return 1;
  return Math.round(Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, z)) * 100) / 100;
}

/** The next level: +1 zooms in, -1 out, 0 resets to 100%. */
export function zoomStep(current: number, direction: 1 | -1 | 0): number {
  if (direction === 0) return 1;
  return clampZoom(current + direction * ZOOM_STEP);
}

/** Apply a level to the note text in this window. */
export function applyZoom(z: number): void {
  document.documentElement.style.setProperty('--note-zoom', String(clampZoom(z)));
}
