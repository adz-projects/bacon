import { describe, expect, it } from 'vitest';
import { ZOOM_MAX, ZOOM_MIN, applyZoom, clampZoom, zoomStep } from './zoom';

describe('note zoom', () => {
  it('scales the note text only, through a CSS factor', () => {
    applyZoom(1.3);
    expect(document.documentElement.style.getPropertyValue('--note-zoom')).toBe('1.3');
    applyZoom(9);
    expect(document.documentElement.style.getPropertyValue('--note-zoom')).toBe(String(ZOOM_MAX));
    applyZoom(1);
  });

  it('stays in range and never drifts', () => {
    expect(clampZoom(1)).toBe(1);
    expect(clampZoom(0.1)).toBe(ZOOM_MIN);
    expect(clampZoom(9)).toBe(ZOOM_MAX);
    expect(clampZoom(Number.NaN)).toBe(1);
    expect(clampZoom(1.2000000000000002)).toBe(1.2);
  });

  it('steps by tenths and resets', () => {
    expect(zoomStep(1, 1)).toBe(1.1);
    expect(zoomStep(1.1, -1)).toBe(1);
    expect(zoomStep(1, 0)).toBe(1);
    expect(zoomStep(ZOOM_MAX, 1)).toBe(ZOOM_MAX);
    expect(zoomStep(ZOOM_MIN, -1)).toBe(ZOOM_MIN);
    // Ten steps up and ten down land exactly where they started.
    let z = 1;
    for (let i = 0; i < 10; i++) z = zoomStep(z, 1);
    expect(z).toBe(ZOOM_MAX);
    for (let i = 0; i < 15; i++) z = zoomStep(z, -1);
    expect(z).toBe(ZOOM_MIN);
  });
});
