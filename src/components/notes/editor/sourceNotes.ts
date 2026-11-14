import { StateEffect, StateField, type EditorState } from '@codemirror/state';
import {
  Decoration,
  EditorView,
  showTooltip,
  type DecorationSet,
  type Tooltip,
} from '@codemirror/view';

/** A passage of a read-only source that has a note (document positions). */
export interface NoteRange {
  id: string;
  from: number;
  to: number;
}

export const setNoteRanges = StateEffect.define<{ ranges: NoteRange[]; activeId: string | null }>();

const highlightField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    for (const e of tr.effects) {
      if (e.is(setNoteRanges)) {
        const marks = e.value.ranges
          .filter((r) => r.to > r.from && r.to <= tr.state.doc.length)
          .sort((a, b) => a.from - b.from)
          .map((r) =>
            Decoration.mark({
              class: `cm-source-note${r.id === e.value.activeId ? ' active' : ''}`,
              attributes: { 'data-source-note': r.id },
            }).range(r.from, r.to)
          );
        return Decoration.set(marks, true);
      }
    }
    return value.map(tr.changes);
  },
  provide: (f) => EditorView.decorations.from(f),
});

/**
 * Notes on a read-only source: highlights for passages that have one
 * (clicking one reports it), and an "Add note" popup over a selection.
 */
export function sourceNotes(
  onAdd: (selection: { from: number; to: number; text: string }) => void,
  onClick: (id: string) => void
) {
  const create = (view: EditorView) => {
    const dom = document.createElement('div');
    dom.className = 'cm-selection-bubble';
    dom.setAttribute('role', 'toolbar');
    dom.setAttribute('aria-label', 'Selection');
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'bubble-btn';
    button.textContent = 'Add note';
    button.title = 'Write a note about this passage (the source itself is not changed)';
    button.addEventListener('mousedown', (e) => e.preventDefault());
    button.addEventListener('click', () => {
      const { from, to } = view.state.selection.main;
      if (to <= from) return;
      onAdd({ from, to, text: view.state.sliceDoc(from, to) });
      // The note takes over: drop the selection (and with it this popup).
      view.dispatch({ selection: { anchor: to } });
    });
    dom.appendChild(button);
    return { dom };
  };

  const bubbleFor = (state: EditorState): Tooltip | null => {
    const sel = state.selection.main;
    if (sel.empty || state.sliceDoc(sel.from, sel.to).trim() === '') return null;
    return { pos: sel.from, end: sel.to, above: true, strictSide: true, arrow: false, create };
  };

  const bubbleField = StateField.define<Tooltip | null>({
    create: bubbleFor,
    update: (value, tr) => (tr.selection || tr.docChanged ? bubbleFor(tr.state) : value),
    provide: (f) => showTooltip.from(f),
  });

  return [
    highlightField,
    bubbleField,
    EditorView.domEventHandlers({
      click: (event) => {
        const el = (event.target as HTMLElement | null)?.closest?.('[data-source-note]');
        const id = el?.getAttribute('data-source-note');
        if (!id) return false;
        onClick(id);
        return false;
      },
    }),
  ];
}
