import { describe, expect, it } from 'vitest';
import { computeInlineDiff, computeNoteDiff, computeTitleDiff } from './noteDiff';

describe('computeNoteDiff', () => {
  it('returns empty ops when revisions match (including CRLF normalization)', () => {
    expect(computeNoteDiff('Line 1\r\nLine 2', 'Line 1\nLine 2')).toEqual({
      ops: [],
      addedWords: 0,
      removedWords: 0,
    });
  });

  it('refines edited lines to inline word changes', () => {
    const prev = 'The quick brown fox jumps over the lazy dog.\n';
    const curr = 'The quick red fox leaps over the lazy dog.\n';
    const res = computeNoteDiff(prev, curr);
    expect(res.removedWords).toBe(2);
    expect(res.addedWords).toBe(2);
    expect(res.ops).toEqual([
      { kind: 'del', at: 10, text: 'brown' },
      { kind: 'add', from: 10, to: 13 },
      { kind: 'del', at: 18, text: 'jumps' },
      { kind: 'add', from: 18, to: 23 },
    ]);
    expect(curr.slice(10, 13)).toBe('red');
    expect(curr.slice(18, 23)).toBe('leaps');
  });

  it('keeps wholly rewritten multi-line sections as block del + add', () => {
    const prev = 'Alpha beta gamma.\nDelta epsilon zeta.\n';
    const curr = 'One two three four.\nFive six seven eight.\n';
    const res = computeNoteDiff(prev, curr);
    expect(res.ops).toEqual([
      { kind: 'del', at: 0, text: prev },
      { kind: 'add', from: 0, to: curr.length },
    ]);
  });

  it('records pure paragraph deletions and additions at exact offsets', () => {
    const prev = 'First.\n\nRemoved.\n\nThird.';
    const curr = 'First.\n\nThird.';
    const res = computeNoteDiff(prev, curr);
    expect(res.ops).toEqual([{ kind: 'del', at: 8, text: 'Removed.\n\n' }]);

    const added = computeNoteDiff('First.\n\nThird.', 'First.\n\nInserted.\n\nThird.');
    expect(added.ops).toEqual([{ kind: 'add', from: 8, to: 19 }]);
  });
});

describe('computeTitleDiff', () => {
  it('returns empty when unchanged and word parts when edited', () => {
    expect(computeTitleDiff('Same', 'Same')).toEqual([]);
    const parts = computeTitleDiff('Draft Notes', 'Final Notes');
    expect(parts.some((p) => p.removed && p.text === 'Draft')).toBe(true);
    expect(parts.some((p) => p.added && p.text === 'Final')).toBe(true);
  });
});

describe('computeInlineDiff', () => {
  it('returns empty when normalized text matches', () => {
    expect(computeInlineDiff('a\r\nb', 'a\nb')).toEqual([]);
  });

  it('produces word-level parts for prose edits', () => {
    const parts = computeInlineDiff('The quick brown fox', 'The quick red fox');
    expect(parts.some((p) => p.removed && p.text === 'brown')).toBe(true);
    expect(parts.some((p) => p.added && p.text === 'red')).toBe(true);
    expect(parts.some((p) => !p.added && !p.removed && p.text.includes('quick'))).toBe(true);
  });

  it('falls back to old-then-new blocks for wholly rewritten multi-line passages', () => {
    const parts = computeInlineDiff('Alpha beta.\nGamma delta.', 'One two.\nThree four.');
    expect(parts).toEqual([
      { text: 'Alpha beta.\nGamma delta.', removed: true },
      { text: '\n' },
      { text: 'One two.\nThree four.', added: true },
    ]);
  });
});
