import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { quoteText, shorten } from '@/lib/clipboardText';
import { ipc } from '@/lib/ipc';
import type { SourceNote } from '@/lib/types';

interface SourceNotesPanelProps {
  notes: SourceNote[];
  activeId: string | null;
  /** A note just added: its box gets the caret. */
  focusId: string | null;
  /** Where a note's passage starts on screen (client y), or null if its text
      is no longer in the source. */
  noteTop: (id: string) => number | null;
  /** Changes whenever the source's lines move. */
  layoutTick: number;
  onFocusNote: (id: string) => void;
  onChanged: () => void;
  onClose: () => void;
}

const SAVE_DELAY_MS = 600;
const GAP = 6;
const CARD_MARGIN = 16;

/** The margin beside a read-only source: the user's notes, each level with
    the passage it is about. Typing is saved as you go. */
export default function SourceNotesPanel({
  notes,
  activeId,
  focusId,
  noteTop,
  layoutTick,
  onFocusNote,
  onChanged,
  onClose,
}: SourceNotesPanelProps) {
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const timers = useRef<Record<string, ReturnType<typeof setTimeout>>>({});
  // Typing not yet saved, by note.
  const pending = useRef<Record<string, string>>({});
  const rootRef = useRef<HTMLDivElement>(null);
  const headRef = useRef<HTMLDivElement>(null);
  const restRef = useRef<HTMLDivElement | null>(null);
  const cardRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const [layout, setLayout] = useState({
    tops: {} as Record<string, number>,
    restTop: 0,
    height: 0,
  });
  const [measureTick, setMeasureTick] = useState(0);
  const observer = useRef<ResizeObserver | null>(null);
  if (!observer.current && typeof ResizeObserver !== 'undefined') {
    observer.current = new ResizeObserver(() => setMeasureTick((n) => n + 1));
  }
  useEffect(() => () => observer.current?.disconnect(), []);
  const observe = (el: HTMLElement | null) => {
    if (el) observer.current?.observe(el);
  };

  const tops = new Map<string, number>();
  for (const n of notes) {
    const y = noteTop(n.id);
    if (y !== null) tops.set(n.id, y);
  }
  const placed = notes
    .filter((n) => tops.has(n.id))
    .sort((a, b) => tops.get(a.id)! - tops.get(b.id)!);
  const loose = notes.filter((n) => !tops.has(n.id));
  const placedKey = placed.map((n) => `${n.id}@${tops.get(n.id)}`).join(',');

  // Each card level with its passage, pushed down only to avoid overlapping.
  useLayoutEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    const base = root.getBoundingClientRect().top;
    const head = headRef.current?.offsetHeight ?? 0;
    let bottom = head;
    const next: Record<string, number> = {};
    for (const n of placed) {
      const top = Math.max(
        tops.get(n.id)! - base - CARD_MARGIN / 2,
        bottom + (bottom === head ? 0 : GAP)
      );
      next[n.id] = Math.round(top);
      bottom = top + (cardRefs.current[n.id]?.offsetHeight ?? 0) + CARD_MARGIN;
    }
    const restTop = Math.round(bottom + (placed.length > 0 ? GAP : 0));
    const value = { tops: next, restTop, height: restTop + (restRef.current?.offsetHeight ?? 0) };
    setLayout((prev) => (JSON.stringify(prev) === JSON.stringify(value) ? prev : value));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [placedKey, layoutTick, measureTick, notes]);

  // Unsaved typing is saved when the panel goes away.
  useEffect(
    () => () => {
      for (const t of Object.values(timers.current)) clearTimeout(t);
      for (const [id, body] of Object.entries(pending.current)) {
        void ipc.updateSourceNote(id, body).catch(() => {});
      }
    },
    []
  );

  const save = (id: string, body: string) => {
    clearTimeout(timers.current[id]);
    delete pending.current[id];
    void ipc
      .updateSourceNote(id, body)
      .then(onChanged)
      .catch(() => {});
  };

  const type = (id: string, body: string) => {
    setDrafts((prev) => ({ ...prev, [id]: body }));
    pending.current[id] = body;
    clearTimeout(timers.current[id]);
    timers.current[id] = setTimeout(() => save(id, body), SAVE_DELAY_MS);
  };

  const remove = async (id: string) => {
    clearTimeout(timers.current[id]);
    delete pending.current[id];
    await ipc.deleteSourceNote(id).catch(() => {});
    onChanged();
  };

  const card = (n: SourceNote, placedTop?: number) => (
    <div
      key={n.id}
      ref={(el) => {
        cardRefs.current[n.id] = el;
        observe(el);
      }}
      className={`card thread-card source-note-card${n.id === activeId ? ' active' : ''}`}
      style={{
        margin: '0.5rem',
        ...(placedTop !== undefined
          ? { position: 'absolute', left: 0, right: 0, top: placedTop }
          : {}),
      }}
    >
      <div className="thread-head">
        <button
          className="thread-quote"
          onClick={() => onFocusNote(n.id)}
          title={tops.has(n.id) ? 'Show this passage' : 'This passage is no longer in the source'}
        >
          “{shorten(quoteText(n.anchor_quote))}”
        </button>
        <span className="thread-actions">
          <button
            className="icon-btn thread-delete"
            onClick={() => void remove(n.id)}
            aria-label="Delete note"
            title="Delete note"
          >
            ✕
          </button>
        </span>
      </div>
      <textarea
        className="source-note-body"
        value={drafts[n.id] ?? n.body}
        placeholder="Your note…"
        aria-label={`Note on “${quoteText(n.anchor_quote).slice(0, 40)}”`}
        autoFocus={n.id === focusId}
        rows={Math.min(12, Math.max(2, (drafts[n.id] ?? n.body).split('\n').length + 1))}
        onFocus={() => onFocusNote(n.id)}
        onChange={(e) => type(n.id, e.target.value)}
        onBlur={(e) => {
          if (e.target.value !== n.body) save(n.id, e.target.value);
        }}
      />
    </div>
  );

  return (
    <div
      ref={rootRef}
      className="thread-panel thread-margin"
      aria-label="Notes on this source"
      style={{ minHeight: layout.height }}
    >
      <div className="thread-margin-head" ref={headRef}>
        <div className="history-header">
          <span style={{ flex: 1 }}>Notes</span>
          <button className="icon-btn" onClick={onClose} aria-label="Close notes">
            ✕
          </button>
        </div>
        {notes.length === 0 && (
          <p className="hint thread-margin-hint">
            Select text in the source and press Add note. Your notes sit beside the passage; the
            source itself is not changed, and notes are never sent to the assistant.
          </p>
        )}
      </div>
      {placed.map((n) => card(n, layout.tops[n.id] ?? 0))}
      <div
        ref={(el) => {
          restRef.current = el;
          observe(el);
        }}
        style={{ position: 'absolute', left: 0, right: 0, top: layout.restTop }}
      >
        {loose.map((n) => card(n))}
      </div>
    </div>
  );
}
