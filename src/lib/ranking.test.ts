import { describe, expect, it } from 'vitest';
import { moveRanked } from './ranking';

describe('moveRanked', () => {
  const ids = ['a', 'b', 'c'];

  it('moves an item up and down', () => {
    expect(moveRanked(ids, 1, -1)).toEqual(['b', 'a', 'c']);
    expect(moveRanked(ids, 1, 1)).toEqual(['a', 'c', 'b']);
  });

  it('leaves the order alone at the edges and out of range', () => {
    expect(moveRanked(ids, 0, -1)).toEqual(ids);
    expect(moveRanked(ids, 2, 1)).toEqual(ids);
    expect(moveRanked(ids, 9, -1)).toEqual(ids);
  });

  it('does not change what it was given', () => {
    moveRanked(ids, 2, -1);
    expect(ids).toEqual(['a', 'b', 'c']);
  });
});
