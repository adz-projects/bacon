import { useEffect, useRef, type MutableRefObject } from 'react';
import { EditorState, StateField } from '@codemirror/state';
import { Decoration, EditorView, panels, type DecorationSet } from '@codemirror/view';
import { openSearchPanel, search } from '@codemirror/search';
import { registerContextMenu, type MenuEntry } from '@/lib/contextMenu';
import { registerFindTarget } from '@/lib/findTarget';
import { ipc } from '@/lib/ipc';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { Footnotes } from '@/lib/footnotes';
import { livePreview } from './editor/livePreview';
import { tableEditing } from './editor/tableWidget';
import { linkCardAt, linkClicks } from './editor/formatting';
import { setNoteRanges, sourceNotes, type NoteRange } from './editor/sourceNotes';

/** A source's page or slide marker line, as Rust writes it. */
export const PAGE_MARKER = /^--- (Page|Slide) \d+( \u00b7 p\. \S+)? ---$/;

/** Page markers drawn as quiet rules. The text never changes here, so the
    lines are found once. */
const pageMarkers = StateField.define<DecorationSet>({
  create(state) {
    const decos = [];
    const line = Decoration.line({ class: 'cm-page-marker' });
    // The dashes are for plain text; the rule draws the line here.
    const dashes = Decoration.replace({});
    for (let n = 1; n <= state.doc.lines; n++) {
      const l = state.doc.line(n);
      if (!PAGE_MARKER.test(l.text)) continue;
      decos.push(
        line.range(l.from),
        dashes.range(l.from, l.from + 4),
        dashes.range(l.to - 4, l.to)
      );
    }
    return Decoration.set(decos, true);
  },
  update: (deco, tr) => deco.map(tr.changes),
  provide: (f) => EditorView.decorations.from(f),
});

interface MarkdownViewProps {
  text: string;
  /** The view, for callers that place things beside its lines. */
  viewRef?: MutableRefObject<EditorView | null>;
  /** Passages that have a note, highlighted; the active one stands out. */
  notes?: NoteRange[];
  activeNoteId?: string | null;
  /** Offered over a selection ("Add note"). Without it, no popup. */
  onAddNote?: (selection: { from: number; to: number; text: string }) => void;
  onNoteClick?: (id: string) => void;
  /** Lines moved or changed height. */
  onLayoutChange?: () => void;
  /** Where the find bar goes (the bottom of the pane). */
  findDockRef?: MutableRefObject<HTMLElement | null>;
}

/// Read-only rendered markdown for imported sources. Reuses the editor's
/// live preview, which in read-only mode hides every marker so the content
/// reads as formatted text (headings, emphasis, lists, links). The text is
/// never changed here; notes about it are highlights plus a margin.
export default function MarkdownView({
  text,
  viewRef,
  notes = [],
  activeNoteId = null,
  onAddNote,
  onNoteClick,
  onLayoutChange,
  findDockRef,
}: MarkdownViewProps) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const callbacks = useRef({ onAddNote, onNoteClick, onLayoutChange });
  callbacks.current = { onAddNote, onNoteClick, onLayoutChange };
  const annotating = onAddNote !== undefined;

  useEffect(() => {
    if (!host.current) return;
    const v = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: text,
        extensions: [
          EditorView.editable.of(false),
          EditorView.lineWrapping,
          markdown({ base: markdownLanguage, extensions: Footnotes }),
          livePreview,
          pageMarkers,
          tableEditing,
          linkClicks(),
          search(),
          findDockRef?.current ? panels({ bottomContainer: findDockRef.current }) : [],
          annotating
            ? sourceNotes(
                (sel) => callbacks.current.onAddNote?.(sel),
                (id) => callbacks.current.onNoteClick?.(id)
              )
            : [],
          EditorView.updateListener.of((u) => {
            if (u.geometryChanged || u.heightChanged) callbacks.current.onLayoutChange?.();
          }),
          EditorView.contentAttributes.of({
            'aria-label': 'Source content',
            role: 'document',
          }),
        ],
      }),
    });
    view.current = v;
    if (viewRef) viewRef.current = v;
    const unregisterFind = registerFindTarget(() => openSearchPanel(v));
    // Right-click: the passage's actions; Copy comes from the native menu.
    const unregisterMenu = registerContextMenu(v.dom, (ctx) => {
      const state = v.state;
      const sel = state.selection.main;
      const item = (label: string, run: () => void, shortcut?: string): MenuEntry => ({
        kind: 'item',
        label,
        run,
        shortcut,
      });
      const groups: MenuEntry[][] = [];
      const card = linkCardAt(state, sel.head);
      if (card) {
        groups.push([
          ...(/^(https?:|mailto:)/i.test(card.href)
            ? [item('Open link', () => void ipc.openLink(card.href).catch(() => {}))]
            : []),
          item('Copy link address', () => void navigator.clipboard.writeText(card.href)),
        ]);
      }
      const note = ctx.target.closest('[data-source-note]')?.getAttribute('data-source-note');
      const notes: MenuEntry[] = [];
      if (note) notes.push(item('Open note', () => callbacks.current.onNoteClick?.(note)));
      if (callbacks.current.onAddNote && !sel.empty) {
        notes.push(
          item('Add source note', () => {
            callbacks.current.onAddNote?.({
              from: sel.from,
              to: sel.to,
              text: state.sliceDoc(sel.from, sel.to),
            });
            v.dispatch({ selection: { anchor: sel.to } });
          })
        );
      }
      groups.push(notes);
      groups.push([
        item('Select all', () =>
          v.dispatch({ selection: { anchor: 0, head: v.state.doc.length } })
        ),
        item('Find', () => openSearchPanel(v), 'Ctrl+F'),
      ]);
      // The page's own Select all would take the whole window.
      return { groups, clipboard: true, selectAll: false };
    });
    return () => {
      unregisterFind();
      unregisterMenu();
      v.destroy();
      view.current = null;
      if (viewRef) viewRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [text, annotating]);

  const notesKey = JSON.stringify(notes);
  useEffect(() => {
    view.current?.dispatch({
      effects: setNoteRanges.of({ ranges: notes, activeId: activeNoteId }),
    });
    callbacks.current.onLayoutChange?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [notesKey, activeNoteId, text]);

  return <div ref={host} className="markdown-view" />;
}
