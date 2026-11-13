import { describe, expect, it } from 'vitest';
import { dropIndex, moveToIndex } from './ranking';

describe('dropIndex', () => {
  // Three cards, centres at 50, 150, 250.
  const mids = [50, 150, 250];

  it('keeps an item in place when dropped near where it was', () => {
    expect(dropIndex(mids, 1, 140)).toBe(1);
    expect(dropIndex(mids, 1, 160)).toBe(1);
  });

  it('moves it to the front or the back', () => {
    expect(dropIndex(mids, 2, 10)).toBe(0);
    expect(dropIndex(mids, 0, 900)).toBe(2);
  });

  it('lands between neighbours', () => {
    expect(dropIndex(mids, 0, 160)).toBe(1);
    expect(dropIndex(mids, 2, 120)).toBe(1);
  });
});

describe('moveToIndex', () => {
  it('moves an item to a place', () => {
    expect(moveToIndex(['a', 'b', 'c'], 0, 2)).toEqual(['b', 'c', 'a']);
    expect(moveToIndex(['a', 'b', 'c'], 2, 0)).toEqual(['c', 'a', 'b']);
  });

  it('ignores a no-op or out-of-range move', () => {
    const ids = ['a', 'b'];
    expect(moveToIndex(ids, 1, 1)).toBe(ids);
    expect(moveToIndex(ids, 5, 0)).toBe(ids);
  });
});
