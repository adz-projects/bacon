// Whole-page zoom: the webview scales text and chrome together, like a
// browser's Ctrl+±. The column keeps its measure — the page changes, not the
// font. Android's webview does not implement setZoom, so it is gated there.
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { isAndroid } from './platform';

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

/** Apply a level to this window's webview (a no-op on Android). */
export function applyZoom(z: number): void {
  if (isAndroid()) return;
  void getCurrentWebview()
    .setZoom(clampZoom(z))
    .catch(() => {});
}
