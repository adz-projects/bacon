export interface Shortcut {
  ctrl: boolean;
  shift: boolean;
  alt: boolean;
  key: string;
}

const KEY_NAMES = new Set([
  'enter',
  'tab',
  'space',
  'backspace',
  'delete',
  'arrowup',
  'arrowdown',
  'arrowleft',
  'arrowright',
  'home',
  'end',
  'pageup',
  'pagedown',
]);

/** A single character, a function key, or one of the named keys. */
function isKeyName(key: string): boolean {
  return [...key].length === 1 || /^f([1-9]|1[0-9]|2[0-4])$/.test(key) || KEY_NAMES.has(key);
}

/** Parse a config string like "Ctrl+K" or "Ctrl+Shift+K". Cmd maps to ctrl
    so the same setting works on both platforms. */
export function parseShortcut(spec: string): Shortcut | null {
  const parts = spec
    .split('+')
    .map((p) => p.trim().toLowerCase())
    .filter(Boolean);
  if (parts.length === 0) return null;
  const key = parts[parts.length - 1];
  if (!key || key === 'ctrl' || key === 'shift' || key === 'alt' || key === 'cmd') return null;
  if (!isKeyName(key)) return null;
  return {
    ctrl: parts.includes('ctrl') || parts.includes('cmd'),
    shift: parts.includes('shift'),
    alt: parts.includes('alt'),
    key,
  };
}

const PUNCTUATION: Record<string, string> = {
  Comma: ',',
  Period: '.',
  Slash: '/',
  Semicolon: ';',
  Quote: "'",
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Minus: '-',
  Equal: '=',
  Backquote: '`',
};

const NAMED: Record<string, string> = {
  Enter: 'enter',
  Tab: 'tab',
  Space: 'space',
  Backspace: 'backspace',
  Delete: 'delete',
  ArrowUp: 'arrowup',
  ArrowDown: 'arrowdown',
  ArrowLeft: 'arrowleft',
  ArrowRight: 'arrowright',
  Home: 'home',
  End: 'end',
  PageUp: 'pageup',
  PageDown: 'pagedown',
};

/** The key a press means, lower-cased, independent of Shift/Alt (so
    Shift+7 is "7", not "&", and Alt+K is "k", not a symbol). */
export function baseKey(e: Pick<KeyboardEvent, 'key' | 'code'>): string {
  const code = e.code ?? '';
  const letter = code.match(/^Key([A-Z])$/);
  if (letter) return letter[1].toLowerCase();
  const digit = code.match(/^Digit(\d)$/);
  if (digit) return digit[1];
  if (/^F\d{1,2}$/.test(code)) return code.toLowerCase();
  if (PUNCTUATION[code]) return PUNCTUATION[code];
  if (NAMED[code]) return NAMED[code];
  return e.key.toLowerCase();
}

export function matchesShortcut(e: KeyboardEvent, shortcut: Shortcut): boolean {
  return (
    (e.ctrlKey || e.metaKey) === shortcut.ctrl &&
    e.shiftKey === shortcut.shift &&
    e.altKey === shortcut.alt &&
    baseKey(e) === shortcut.key
  );
}

const DISPLAY: Record<string, string> = {
  enter: 'Enter',
  tab: 'Tab',
  space: 'Space',
  backspace: 'Backspace',
  delete: 'Delete',
  arrowup: 'Up',
  arrowdown: 'Down',
  arrowleft: 'Left',
  arrowright: 'Right',
  home: 'Home',
  end: 'End',
  pageup: 'PageUp',
  pagedown: 'PageDown',
};

/** The one spelling of a shortcut — `Ctrl+Alt+Shift+K` — used for display,
    storage and comparing two shortcuts. */
export function canonicalShortcut(spec: string): string | null {
  const s = parseShortcut(spec);
  if (!s) return null;
  const key =
    DISPLAY[s.key] ?? (/^f\d{1,2}$/.test(s.key) ? s.key.toUpperCase() : s.key.toUpperCase());
  return [s.ctrl && 'Ctrl', s.alt && 'Alt', s.shift && 'Shift', key].filter(Boolean).join('+');
}

/** The shortcut a key press spells, for recording a new binding. Null for a
    bare modifier, and for a press that would just be typing (a plain letter,
    or Shift+letter): a binding needs Ctrl or Alt, or to be a function key. */
export function shortcutFromEvent(
  e: Pick<KeyboardEvent, 'key' | 'code' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>
): string | null {
  if (['Control', 'Shift', 'Alt', 'Meta', 'AltGraph'].includes(e.key)) return null;
  const key = baseKey(e);
  const ctrl = e.ctrlKey || e.metaKey;
  if (!ctrl && !e.altKey && !/^f\d{1,2}$/.test(key)) return null;
  return canonicalShortcut(
    [ctrl && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', key].filter(Boolean).join('+')
  );
}

/** A shortcut as CodeMirror's keymap spells it (`Mod` is Ctrl, or Cmd on a Mac). */
export function toCodeMirrorKey(spec: string): string | null {
  const s = parseShortcut(spec);
  if (!s) return null;
  const named: Record<string, string> = {
    enter: 'Enter',
    tab: 'Tab',
    space: 'Space',
    backspace: 'Backspace',
    delete: 'Delete',
    arrowup: 'ArrowUp',
    arrowdown: 'ArrowDown',
    arrowleft: 'ArrowLeft',
    arrowright: 'ArrowRight',
    home: 'Home',
    end: 'End',
    pageup: 'PageUp',
    pagedown: 'PageDown',
  };
  const key = named[s.key] ?? (/^f\d{1,2}$/.test(s.key) ? s.key.toUpperCase() : s.key);
  return [s.ctrl && 'Mod', s.alt && 'Alt', s.shift && 'Shift', key].filter(Boolean).join('-');
}
