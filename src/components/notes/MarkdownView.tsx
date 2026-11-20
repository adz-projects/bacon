import { useEffect, useRef, type MutableRefObject } from 'react';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { Footnotes } from '@/lib/footnotes';
import { livePreview } from './editor/livePreview';
import { tableEditing } from './editor/tableWidget';
import { linkClicks } from './editor/formatting';
import { setNoteRanges, sourceNotes, type NoteRange } from './editor/sourceNotes';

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
          tableEditing,
          linkClicks(),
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
    return () => {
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
