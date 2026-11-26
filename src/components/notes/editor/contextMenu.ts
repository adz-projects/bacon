// The right-click menu inside note text (and read-only note-like text): the
// actions the selection bubble, the link card, the formatting bar and the
// shortcuts already offer, gathered where the user clicked. The native
// spelling and editing items are added by `lib/contextMenu.ts`.

import { openSearchPanel } from '@codemirror/search';
import type { EditorView } from '@codemirror/view';
import { ipc } from '@/lib/ipc';
import type { HotkeyId } from '@/lib/hotkeys';
import type { MenuEntry, Provider } from '@/lib/contextMenu';
import { citeContext, linkCardAt, removeLink, selectionInCode, toggleMark } from './formatting';
import { isAndroid } from '@/lib/platform';
import { matchCase, misspellingAt, recheckSpelling } from './spellcheck';

export interface NoteTextMenuOptions {
  /** Shortcut text for an action, or undefined. */
  shortcut: (id: HotkeyId) => string | undefined;
  onRequestLink?: () => void;
  onRequestCite?: () => void;
  onComment?: () => void;
  canComment?: () => boolean;
  onOpenSource?: (sourceId: string) => void;
  onThreadClick?: (threadId: string) => void;
}

const item = (label: string, run: () => void, shortcut?: string): MenuEntry => ({
  kind: 'item',
  label,
  run,
  shortcut,
});

/** Open a link the way the link card does. */
function openHref(href: string, onOpenSource?: (id: string) => void) {
  if (href.startsWith('bacon-source:')) onOpenSource?.(href.slice('bacon-source:'.length));
  else void ipc.openLink(href).catch(() => {});
}

/** The menu for right-clicks in an editor view. */
export function noteTextMenu(view: EditorView, o: NoteTextMenuOptions): Provider {
  return async (ctx) => {
    const state = view.state;
    const editable = !state.readOnly && view.contentDOM.isContentEditable;
    const sel = state.selection.main;
    const groups: MenuEntry[][] = [];

    // On a misspelled word: suggestions and the personal dictionary first.
    // The wavy underline marks exactly the word's range, so the clicked span
    // gives its position.
    const spellEl = ctx.target.closest('.cm-misspelled');
    if (spellEl) {
      let pos = -1;
      try {
        pos = view.posAtDOM(spellEl, 0);
      } catch {
        pos = -1;
      }
      const miss = pos >= 0 ? misspellingAt(view, pos) : null;
      if (miss) {
        const suggestions = await ipc.spellSuggest(miss.word).catch(() => [] as string[]);
        const spell: MenuEntry[] = suggestions.map((s) => {
          const dressed = matchCase(miss.word, s);
          return item(dressed, () => {
            if (view.state.sliceDoc(miss.from, miss.to) === miss.word) {
              view.dispatch({ changes: { from: miss.from, to: miss.to, insert: dressed } });
            }
          });
        });
        spell.push(
          item('Add to dictionary', () => {
            void ipc
              .spellAddWord(miss.word)
              .then(() => recheckSpelling(view))
              .catch(() => {});
          })
        );
        groups.push(spell);
      }
    }

    // On a link: its own actions first.
    const card = linkCardAt(state, sel.head);
    if (card) {
      const openable =
        /^(https?:|mailto:)/i.test(card.href) ||
        (card.href.startsWith('bacon-source:') && !!o.onOpenSource);
      const link: MenuEntry[] = [];
      if (openable) link.push(item('Open link', () => openHref(card.href, o.onOpenSource)));
      if (editable) {
        link.push(
          item('Edit link…', () => {
            view.dispatch({ selection: { anchor: card.caret } });
            o.onRequestLink?.();
          })
        );
      }
      link.push(item('Copy link address', () => void navigator.clipboard.writeText(card.href)));
      if (editable && card.remove) {
        const remove = card.remove;
        link.push(item('Remove link', () => removeLink(view, remove)));
      }
      groups.push(link);
    }

    // On a comment's highlight.
    const thread = ctx.target.closest('[data-thread-id]')?.getAttribute('data-thread-id');
    if (thread && o.onThreadClick) {
      groups.push([item('Open comment', () => o.onThreadClick?.(thread))]);
    }

    // Formatting the selection (never inside code, where it would be literal).
    if (editable && !sel.empty && !selectionInCode(state)) {
      groups.push([
        item('Bold', () => toggleMark(view, 'bold'), o.shortcut('bold')),
        item('Italic', () => toggleMark(view, 'italic'), o.shortcut('italic')),
        item('Strikethrough', () => toggleMark(view, 'strike'), o.shortcut('strike')),
        item('Code', () => toggleMark(view, 'code'), o.shortcut('code')),
        ...(card || !o.onRequestLink
          ? []
          : [item('Link…', () => o.onRequestLink?.(), o.shortcut('link'))]),
      ]);
    }

    // Notes about the selection.
    const notes: MenuEntry[] = [];
    if (!sel.empty && o.onComment && (o.canComment?.() ?? true)) {
      notes.push(item('Comment', () => o.onComment?.(), o.shortcut('comment')));
    }
    if (editable && o.onRequestCite && citeContext(state)) {
      notes.push(item('Cite…', () => o.onRequestCite?.(), o.shortcut('cite')));
    }
    groups.push(notes);

    groups.push([
      item(editable ? 'Find and replace' : 'Find', () => openSearchPanel(view), 'Ctrl+F'),
    ]);
    // The editor is text: the native editing items always join in; on desktop
    // Bacon supplies its own spelling group above, so native spelling is off.
    return { groups, clipboard: true, selectAll: true, spelling: isAndroid() };
  };
}
