import { describe, expect, it } from 'vitest';
import { scrollToShow } from './keepInView';

const view = { top: 100, bottom: 500 };

describe('scrollToShow', () => {
  it('leaves a box that already shows', () => {
    expect(scrollToShow({ top: 100, bottom: 500 }, view)).toBe(0);
    expect(scrollToShow({ top: 200, bottom: 300 }, view)).toBe(0);
  });

  it('brings a box in from below and from above', () => {
    expect(scrollToShow({ top: 480, bottom: 540 }, view)).toBe(48);
    expect(scrollToShow({ top: 60, bottom: 120 }, view)).toBe(-48);
  });

  it('shows the preferred end of a box taller than the view', () => {
    const tall = { top: 300, bottom: 900 };
    expect(scrollToShow(tall, view)).toBe(192);
    expect(scrollToShow(tall, view, 'bottom')).toBe(408);
  });
});
