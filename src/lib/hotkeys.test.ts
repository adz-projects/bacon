import { describe, expect, it } from 'vitest';
import { HOTKEY_ACTIONS, findConflict, resolveBindings } from './hotkeys';
import {
  baseKey,
  canonicalShortcut,
  matchesShortcut,
  parseShortcut,
  shortcutFromEvent,
  toCodeMirrorKey,
} from './shortcut';

const press = (init: Partial<KeyboardEventInit> & { key: string; code?: string }) =>
  ({
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    code: '',
    ...init,
  }) as KeyboardEvent;

describe('shortcut spelling', () => {
  it('writes one canonical form whatever order or case it was given', () => {
    expect(canonicalShortcut('shift+ctrl+k')).toBe('Ctrl+Shift+K');
    expect(canonicalShortcut('Cmd+Alt+m')).toBe('Ctrl+Alt+M');
    expect(canonicalShortcut('Ctrl+Alt+Shift+C')).toBe('Ctrl+Alt+Shift+C');
    expect(canonicalShortcut('ctrl+f5')).toBe('Ctrl+F5');
    expect(canonicalShortcut('Ctrl+')).toBeNull();
    expect(canonicalShortcut('')).toBeNull();
  });

  it('translates to the editor keymap', () => {
    expect(toCodeMirrorKey('Ctrl+B')).toBe('Mod-b');
    expect(toCodeMirrorKey('Ctrl+Alt+Shift+C')).toBe('Mod-Alt-Shift-c');
    expect(toCodeMirrorKey('Ctrl+Shift+7')).toBe('Mod-Shift-7');
    expect(toCodeMirrorKey('Ctrl+Enter')).toBe('Mod-Enter');
    expect(toCodeMirrorKey('Alt+F2')).toBe('Alt-F2');
  });
});

describe('reading a key press', () => {
  it('uses the physical key, so Shift+7 is 7 and Alt+K is k', () => {
    expect(baseKey({ key: '&', code: 'Digit7' })).toBe('7');
    expect(baseKey({ key: '˚', code: 'KeyK' })).toBe('k');
    expect(baseKey({ key: 'k', code: '' })).toBe('k'); // no code: the key itself
  });

  it('matches shortcuts with those rules', () => {
    const s = parseShortcut('Ctrl+Shift+7')!;
    expect(
      matchesShortcut(press({ key: '&', code: 'Digit7', ctrlKey: true, shiftKey: true }), s)
    ).toBe(true);
    expect(matchesShortcut(press({ key: '7', code: 'Digit7', ctrlKey: true }), s)).toBe(false);
  });

  it('records a new binding from a press', () => {
    expect(shortcutFromEvent(press({ key: 'b', code: 'KeyB', ctrlKey: true }))).toBe('Ctrl+B');
    expect(
      shortcutFromEvent(press({ key: '&', code: 'Digit7', ctrlKey: true, shiftKey: true }))
    ).toBe('Ctrl+Shift+7');
    expect(shortcutFromEvent(press({ key: 'F9', code: 'F9' }))).toBe('F9');
    expect(shortcutFromEvent(press({ key: 'm', code: 'KeyM', altKey: true, ctrlKey: true }))).toBe(
      'Ctrl+Alt+M'
    );
  });

  it('refuses a press that would just be typing, and bare modifiers', () => {
    expect(shortcutFromEvent(press({ key: 'a', code: 'KeyA' }))).toBeNull();
    expect(shortcutFromEvent(press({ key: 'A', code: 'KeyA', shiftKey: true }))).toBeNull();
    expect(
      shortcutFromEvent(press({ key: 'Control', code: 'ControlLeft', ctrlKey: true }))
    ).toBeNull();
  });
});

describe('bindings', () => {
  it('start at the defaults, and every default is unique and valid', () => {
    const b = resolveBindings(null);
    expect(b.ask).toBe('Ctrl+K');
    expect(b.bold).toBe('Ctrl+B');
    const seen = new Set<string>();
    for (const a of HOTKEY_ACTIONS) {
      const spec = canonicalShortcut(a.default);
      expect(spec, a.id).toBe(a.default);
      expect(seen.has(spec!), `${a.id} duplicates another default`).toBe(false);
      seen.add(spec!);
      expect(findConflict(b, a.id, a.default), a.id).toBeNull();
    }
  });

  it('take the user’s changes, with a blank meaning "default"', () => {
    const b = resolveBindings({
      ask_shortcut: 'shift+ctrl+space',
      hotkeys: { bold: 'Ctrl+Alt+B', italic: '', link: 'nonsense+' },
    });
    expect(b.ask).toBe('Ctrl+Shift+Space');
    expect(b.bold).toBe('Ctrl+Alt+B');
    expect(b.italic).toBe('Ctrl+I'); // blank → default
    expect(b.link).toBe('Ctrl+Shift+U'); // unreadable → default
  });

  it('refuse a shortcut another action or the editor already uses', () => {
    const b = resolveBindings(null);
    expect(findConflict(b, 'bold', 'Ctrl+I')).toBe('Italic');
    expect(findConflict(b, 'bold', 'ctrl+k')).toBe('Ask your library');
    expect(findConflict(b, 'bold', 'Ctrl+Z')).toBe('Undo');
    expect(findConflict(b, 'bold', 'Ctrl+B')).toBeNull(); // its own
    expect(findConflict(b, 'bold', 'Ctrl+Alt+B')).toBeNull();
  });
});
