import { describe, expect, it } from 'vitest';
import { isNearBottom, nextStickyState } from './stickyScroll';

describe('stickyScroll', () => {
  it('treats positions within the threshold of the bottom as near-bottom', () => {
    expect(isNearBottom({ scrollTop: 600, scrollHeight: 1000, clientHeight: 400 })).toBe(true);
    expect(isNearBottom({ scrollTop: 560, scrollHeight: 1000, clientHeight: 400 })).toBe(true);
    expect(isNearBottom({ scrollTop: 559, scrollHeight: 1000, clientHeight: 400 })).toBe(false);
  });

  it('disengages immediately on upward scroll even within the threshold', () => {
    expect(
      nextStickyState(true, 600, { scrollTop: 590, scrollHeight: 1000, clientHeight: 400 })
    ).toBe(false);
  });

  it('stays disengaged while reading higher in the transcript', () => {
    expect(
      nextStickyState(false, 200, { scrollTop: 300, scrollHeight: 1000, clientHeight: 400 })
    ).toBe(false);
  });

  it('re-engages once the reader scrolls back to the bottom', () => {
    expect(
      nextStickyState(false, 300, { scrollTop: 580, scrollHeight: 1000, clientHeight: 400 })
    ).toBe(true);
  });

  it('preserves sticky state when content grows before an async scroll event fires', () => {
    expect(
      nextStickyState(true, 600, { scrollTop: 600, scrollHeight: 1200, clientHeight: 400 })
    ).toBe(true);
    expect(
      nextStickyState(false, 200, { scrollTop: 200, scrollHeight: 1200, clientHeight: 400 })
    ).toBe(false);
  });
});
