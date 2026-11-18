import { describe, expect, it } from 'vitest';
import { clickSelect, EMPTY_SELECTION, pruneSelection } from './listSelection';

const order = ['a', 'b', 'c', 'd', 'e'];
const plain = { shift: false, toggle: false };
const ctrl = { shift: false, toggle: true };
const shift = { shift: true, toggle: false };

describe('list selection', () => {
  it('a plain click selects just that row', () => {
    const s = clickSelect(order, clickSelect(order, EMPTY_SELECTION, 'a', plain), 'c', plain);
    expect([...s.selected]).toEqual(['c']);
  });

  it('ctrl+click adds and removes rows', () => {
    let s = clickSelect(order, EMPTY_SELECTION, 'a', plain);
    s = clickSelect(order, s, 'c', ctrl);
    expect([...s.selected].sort()).toEqual(['a', 'c']);
    s = clickSelect(order, s, 'a', ctrl);
    expect([...s.selected]).toEqual(['c']);
  });

  it('shift+click selects the run from the anchor, either direction', () => {
    let s = clickSelect(order, EMPTY_SELECTION, 'b', plain);
    s = clickSelect(order, s, 'd', shift);
    expect([...s.selected]).toEqual(['b', 'c', 'd']);
    s = clickSelect(order, s, 'a', shift);
    expect([...s.selected]).toEqual(['a', 'b']);
  });

  it('forgets rows that left the list', () => {
    let s = clickSelect(order, EMPTY_SELECTION, 'b', plain);
    s = clickSelect(order, s, 'd', shift);
    const pruned = pruneSelection(['a', 'c', 'e'], s);
    expect([...pruned.selected]).toEqual(['c']);
    expect(pruned.anchor).toBeNull();
  });
});
