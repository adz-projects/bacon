// Every keyboard shortcut Bacon lets you change, in one list. Defaults live
// here; the user's changes live in config (`ask_shortcut` for Ask, `hotkeys`
// for the rest) and are only the differences from these defaults.

import { canonicalShortcut } from './shortcut';

export type HotkeyId =
  | 'ask'
  | 'newWindow'
  | 'bold'
  | 'italic'
  | 'strike'
  | 'code'
  | 'link'
  | 'ordered'
  | 'bullets'
  | 'quote'
  | 'codeblock'
  | 'newNote'
  | 'comment'
  | 'cite'
  | 'partner'
  | 'diff';

export interface HotkeyAction {
  id: HotkeyId;
  label: string;
  group: 'General' | 'Formatting' | 'Notes';
  default: string;
}

export const HOTKEY_ACTIONS: HotkeyAction[] = [
  { id: 'ask', label: 'Ask your library', group: 'General', default: 'Ctrl+K' },
  { id: 'newWindow', label: 'New window', group: 'General', default: 'Ctrl+N' },
  { id: 'bold', label: 'Bold', group: 'Formatting', default: 'Ctrl+B' },
  { id: 'italic', label: 'Italic', group: 'Formatting', default: 'Ctrl+I' },
  { id: 'strike', label: 'Strikethrough', group: 'Formatting', default: 'Ctrl+Shift+X' },
  { id: 'code', label: 'Code', group: 'Formatting', default: 'Ctrl+Shift+C' },
  { id: 'link', label: 'Link', group: 'Formatting', default: 'Ctrl+Shift+U' },
  { id: 'ordered', label: 'Numbered list', group: 'Formatting', default: 'Ctrl+Shift+7' },
  { id: 'bullets', label: 'Bulleted list', group: 'Formatting', default: 'Ctrl+Shift+8' },
  { id: 'quote', label: 'Quote', group: 'Formatting', default: 'Ctrl+Shift+9' },
  { id: 'codeblock', label: 'Code block', group: 'Formatting', default: 'Ctrl+Alt+Shift+C' },
  { id: 'newNote', label: 'New note', group: 'Notes', default: 'Ctrl+Alt+N' },
  { id: 'comment', label: 'Comment on the selection', group: 'Notes', default: 'Ctrl+Alt+M' },
  {
    id: 'cite',
    label: 'Create a citation from the selection',
    group: 'Notes',
    default: 'Ctrl+Alt+C',
  },
  { id: 'partner', label: 'Talk to the writing partner', group: 'Notes', default: 'Ctrl+Alt+P' },
  { id: 'diff', label: 'Toggle diff mode', group: 'Notes', default: 'Ctrl+Alt+D' },
];

/** Shortcuts the editor or the system owns. Listed for reference; they cannot
    be rebound, and no action may take one. */
export const BUILT_IN_SHORTCUTS: { label: string; keys: string }[] = [
  { label: 'Undo', keys: 'Ctrl+Z' },
  { label: 'Redo', keys: 'Ctrl+Y' },
  { label: 'Find and replace in the note', keys: 'Ctrl+F' },
  { label: 'Select all', keys: 'Ctrl+A' },
  { label: 'Cut', keys: 'Ctrl+X' },
  { label: 'Copy', keys: 'Ctrl+C' },
  { label: 'Paste', keys: 'Ctrl+V' },
  { label: 'Indent', keys: 'Tab' },
  { label: 'Zoom in', keys: 'Ctrl+=' },
  { label: 'Zoom out', keys: 'Ctrl+-' },
  { label: 'Reset zoom', keys: 'Ctrl+0' },
  { label: 'Close a dialog or this popup', keys: 'Esc' },
];

/** The shortcut in force for every action: the user's, else the default. */
export function resolveBindings(
  config: { ask_shortcut?: string; hotkeys?: Record<string, string> } | null | undefined
): Record<HotkeyId, string> {
  const out = {} as Record<HotkeyId, string>;
  for (const action of HOTKEY_ACTIONS) {
    const custom =
      action.id === 'ask' ? config?.ask_shortcut : (config?.hotkeys?.[action.id] ?? undefined);
    out[action.id] = (custom && canonicalShortcut(custom)) || action.default;
  }
  return out;
}

/** What already uses `spec` (another action, or a built-in), if anything. */
export function findConflict(
  bindings: Record<HotkeyId, string>,
  id: HotkeyId,
  spec: string
): string | null {
  const wanted = canonicalShortcut(spec);
  if (!wanted) return null;
  for (const action of HOTKEY_ACTIONS) {
    if (action.id !== id && canonicalShortcut(bindings[action.id]) === wanted) return action.label;
  }
  for (const b of BUILT_IN_SHORTCUTS) {
    if (canonicalShortcut(b.keys) === wanted) return b.label;
  }
  return null;
}

/** For a tooltip: " (Ctrl+B)". */
export function hint(bindings: Record<HotkeyId, string>, id: HotkeyId): string {
  return ` (${bindings[id]})`;
}
