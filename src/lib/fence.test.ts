import { describe, expect, it } from 'vitest';
import { fenceBlockAt, unfenceChanges } from './markdown';

/** Apply `unfenceChanges` for the block at `lineIndex` to plain text. */
function unfence(text: string, lineIndex: number): string {
  const lines = text.split('\n');
  const starts: number[] = [];
  let at = 0;
  for (const line of lines) {
    starts.push(at);
    at += line.length + 1;
  }
  const block = fenceBlockAt(lines.length, (i) => lines[i], lineIndex);
  if (!block) return text;
  const changes = unfenceChanges(
    block,
    lines.length,
    (i) => starts[i],
    (i) => starts[i] + lines[i].length
  );
  for (let i = 1; i < changes.length; i++) {
    expect(changes[i].from).toBeGreaterThanOrEqual(changes[i - 1].to);
  }
  let out = text;
  for (const c of [...changes].sort((a, b) => b.from - a.from)) {
    expect(c.from).toBeGreaterThanOrEqual(0);
    expect(c.to).toBeLessThanOrEqual(text.length);
    out = out.slice(0, c.from) + out.slice(c.to);
  }
  return out;
}

describe('unfencing a code block', () => {
  const doc = ['before', '```', 'code', '```', 'after'].join('\n');
  const unwrapped = ['before', 'code', 'after'].join('\n');

  it('works from inside the block', () => {
    expect(unfence(doc, 2)).toBe(unwrapped);
  });

  it('works with the cursor on either fence', () => {
    expect(unfence(doc, 1)).toBe(unwrapped);
    expect(unfence(doc, 3)).toBe(unwrapped);
  });

  it('works when the closing fence ends the document', () => {
    const atEnd = ['```', 'code', '```'].join('\n');
    expect(unfence(atEnd, 2)).toBe('code');
    expect(unfence(atEnd, 0)).toBe('code');
  });

  it('handles an empty block and an unclosed one', () => {
    expect(unfence(['a', '```', '```', 'b'].join('\n'), 1)).toBe('a\nb');
    expect(unfence(['a', '```', '```'].join('\n'), 2)).toBe('a');
    expect(unfence(['a', '```', 'code'].join('\n'), 2)).toBe('a\ncode');
  });

  it('pairs fences from the top', () => {
    const two = ['```', 'one', '```', 'between', '```', 'two', '```'].join('\n');
    expect(fenceBlockAt(7, (i) => two.split('\n')[i], 3)).toBeNull();
    expect(fenceBlockAt(7, (i) => two.split('\n')[i], 4)).toEqual({ open: 4, close: 6 });
    expect(fenceBlockAt(7, (i) => two.split('\n')[i], 2)).toEqual({ open: 0, close: 2 });
  });
});
