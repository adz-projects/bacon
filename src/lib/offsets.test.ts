import { describe, expect, it } from 'vitest';
import { fromByteOffset, toByteOffset } from './offsets';

describe('offset conversion', () => {
  it('is identity for ASCII', () => {
    const doc = 'hello world';
    expect(toByteOffset(doc, 6)).toBe(6);
    expect(fromByteOffset(doc, 6)).toBe(6);
  });

  it('round-trips across multi-byte characters', () => {
    const doc = 'héllo wörld — 日本語';
    for (let pos = 0; pos <= doc.length; pos++) {
      const bytes = toByteOffset(doc, pos);
      expect(fromByteOffset(doc, bytes)).toBe(pos);
    }
  });

  it('counts bytes not code units', () => {
    const doc = '日本';
    expect(toByteOffset(doc, 1)).toBe(3);
    expect(fromByteOffset(doc, 3)).toBe(1);
  });
});
