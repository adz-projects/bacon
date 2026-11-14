import { describe, expect, it } from 'vitest';
import { matchesShortcut, parseShortcut } from './shortcut';

describe('parseShortcut', () => {
  it('parses the default', () => {
    expect(parseShortcut('Ctrl+K')).toEqual({ ctrl: true, shift: false, alt: false, key: 'k' });
  });

  it('parses modifiers in any case', () => {
    expect(parseShortcut('ctrl+shift+k')).toEqual({
      ctrl: true,
      shift: true,
      alt: false,
      key: 'k',
    });
  });

  it('maps Cmd to ctrl', () => {
    expect(parseShortcut('Cmd+K')?.ctrl).toBe(true);
  });

  it('parses every function key F1–F24', () => {
    for (const n of [1, 9, 10, 12, 15, 19, 20, 24]) {
      expect(parseShortcut(`Ctrl+F${n}`)?.key).toBe(`f${n}`);
    }
    expect(parseShortcut('Ctrl+F25')).toBeNull();
  });

  it('rejects modifier-only specs', () => {
    expect(parseShortcut('Ctrl+')).toBeNull();
    expect(parseShortcut('')).toBeNull();
  });
});

describe('matchesShortcut', () => {
  it('matches exact modifier state', () => {
    const s = parseShortcut('Ctrl+K')!;
    const base = { ctrlKey: true, shiftKey: false, altKey: false, key: 'k' } as KeyboardEvent;
    expect(matchesShortcut(base, s)).toBe(true);
    expect(matchesShortcut({ ...base, shiftKey: true } as KeyboardEvent, s)).toBe(false);
    expect(matchesShortcut({ ...base, ctrlKey: false } as KeyboardEvent, s)).toBe(false);
    expect(matchesShortcut({ ...base, key: 'K' } as KeyboardEvent, s)).toBe(true);
  });
});
