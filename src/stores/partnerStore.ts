import { create } from 'zustand';
import {
  applyDeltaEvent,
  applyStatusEvent,
  initialStatus,
  type StatusTracker,
} from '@/lib/chatStatus';
import { onPartnerDelta, onPartnerDone, onPartnerStatus } from '@/lib/ipc';
import type { ContextUsed, CritiqueMarked } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

export type PartnerBusy = 'chat' | 'write' | 'critique' | 'research';

interface PartnerState {
  streaming: Record<string, string>;
  busy: Record<string, PartnerBusy>;
  status: Record<string, StatusTracker>;
  error: Record<string, string | null>;
  input: Record<string, string>;
  doneSeq: Record<string, number>;
  /** Snapshot version id saved right before the latest Write/Revise on a note. */
  lastVersionId: Record<string, string | null>;
  /** Compact "Context used" summary from the latest reply on a note. */
  lastContext: Record<string, ContextUsed | null>;
  /** Triggers inline Diff mode after a Revise turn on a note with prior text. */
  autoDiff: { noteId: string; versionId: string; seq: number } | null;
  /** Which note's PartnerPanel is on screen right now, so background
      completions or errors surface as toasts when the panel was closed. */
  visibleNoteId: string | null;
  init: () => Promise<void>;
  setVisibleNote: (noteId: string | null) => void;
  setBusy: (noteId: string, busy: PartnerBusy | null, initialLabel?: string) => void;
  setError: (noteId: string, error: string | null) => void;
  setInput: (noteId: string, text: string) => void;
  consumeAutoDiff: (noteId: string) => string | null;
  clearNote: (noteId: string) => void;
}

/** One line on what a critique run marked in the note. */
export function critiqueSummary(c: CritiqueMarked): string {
  const marked =
    c.marked === 0
      ? 'No findings could be marked in the note.'
      : `${c.marked} finding${c.marked === 1 ? '' : 's'} marked in the note as comments.`;
  const missed =
    c.missed.length === 0
      ? ''
      : ` ${c.missed.length} could not be found in the text (the memo still has ${
          c.missed.length === 1 ? 'it' : 'them'
        }).`;
  return marked + missed;
}

function omit<T>(record: Record<string, T>, key: string): Record<string, T> {
  if (!(key in record)) return record;
  const next = { ...record };
  delete next[key];
  return next;
}

/** Partner turn state across tab switches and panel closes. Keeps streaming,
    busy flags and note-replacement completions alive even when the panel is
    folded away while a turn is running. */
export const usePartnerStore = create<PartnerState>((set, get) => ({
  streaming: {},
  busy: {},
  status: {},
  error: {},
  input: {},
  doneSeq: {},
  lastVersionId: {},
  lastContext: {},
  autoDiff: null,
  visibleNoteId: null,

  init: async () => {
    await onPartnerDelta((p) => {
      set((s) => ({
        streaming: { ...s.streaming, [p.note_id]: (s.streaming[p.note_id] ?? '') + p.text },
        status: { ...s.status, [p.note_id]: applyDeltaEvent(s.status[p.note_id]) },
      }));
    });
    await onPartnerStatus((p) => {
      set((s) => ({
        status:
          p.phase === 'clear'
            ? omit(s.status, p.note_id)
            : {
                ...s.status,
                [p.note_id]: applyStatusEvent(s.status[p.note_id], p.status, p.phase),
              },
      }));
    });
    await onPartnerDone((p) => {
      const openNow = useNotesStore.getState().currentNote?.id === p.note_id;
      set((s) => ({
        streaming: omit(s.streaming, p.note_id),
        busy: omit(s.busy, p.note_id),
        status: omit(s.status, p.note_id),
        error: { ...s.error, [p.note_id]: p.error },
        doneSeq: { ...s.doneSeq, [p.note_id]: (s.doneSeq[p.note_id] ?? 0) + 1 },
        lastContext:
          p.context_used !== undefined
            ? { ...s.lastContext, [p.note_id]: p.context_used }
            : s.lastContext,
        // A Revise that left its changes to review wrote nothing: there is no
        // write to diff or undo.
        lastVersionId: p.note
          ? { ...s.lastVersionId, [p.note_id]: p.version_id }
          : p.revision
            ? { ...s.lastVersionId, [p.note_id]: null }
            : s.lastVersionId,
        autoDiff:
          p.note && p.had_prior_text && p.version_id && openNow
            ? {
                noteId: p.note_id,
                versionId: p.version_id,
                seq: (s.autoDiff?.seq ?? 0) + 1,
              }
            : s.autoDiff,
      }));
      const visible = get().visibleNoteId === p.note_id;
      if (p.note) {
        if (openNow) {
          useNotesStore.getState().adoptNote(p.note);
        }
        if (p.protected_touched && p.protected_touched.length > 0) {
          const names = p.protected_touched.map((t) => `“${t}”`).join(', ');
          useToastStore
            .getState()
            .show(
              `Heads up: this revision also changed a protected passage (${names}). Review in Diff or click Undo.`,
              'warn'
            );
        } else if (!visible) {
          useToastStore
            .getState()
            .show('Revision applied. The previous text is in History.', 'info');
        }
      } else if (p.revision) {
        if (!visible || !openNow) {
          const n = p.revision.pending;
          useToastStore
            .getState()
            .show(
              `The partner proposed ${n} change${n === 1 ? '' : 's'}; they are marked in the note to accept or reject.`,
              'info'
            );
        }
      } else if (p.new_note) {
        // The new note sits beside this one; the lists show it at once.
        void useNotesStore.getState().refreshLists();
        const { id } = p.new_note;
        const title = p.new_note.title || 'Untitled';
        useToastStore.getState().show(`Saved as a new note: “${title}”`, 'info', {
          label: 'Open',
          run: () => void useNotesStore.getState().openNote(id),
        });
      } else if (p.critique) {
        useToastStore.getState().show(critiqueSummary(p.critique), 'info');
      } else if (p.error && !visible) {
        useToastStore.getState().show(p.error, 'warn');
      }
    });
  },

  setVisibleNote: (noteId) => set({ visibleNoteId: noteId }),

  setBusy: (noteId, busy, initialLabel) =>
    set((s) => ({
      busy: busy ? { ...s.busy, [noteId]: busy } : omit(s.busy, noteId),
      status: busy
        ? { ...s.status, [noteId]: initialStatus(initialLabel ?? 'Reading note…') }
        : omit(s.status, noteId),
    })),

  setError: (noteId, error) => set((s) => ({ error: { ...s.error, [noteId]: error } })),

  setInput: (noteId, text) => set((s) => ({ input: { ...s.input, [noteId]: text } })),

  consumeAutoDiff: (noteId) => {
    const cur = get().autoDiff;
    if (!cur || cur.noteId !== noteId) return null;
    set({ autoDiff: null });
    return cur.versionId;
  },

  clearNote: (noteId) =>
    set((s) => ({
      streaming: omit(s.streaming, noteId),
      busy: omit(s.busy, noteId),
      status: omit(s.status, noteId),
      error: omit(s.error, noteId),
      lastVersionId: omit(s.lastVersionId, noteId),
      autoDiff: s.autoDiff?.noteId === noteId ? null : s.autoDiff,
    })),
}));
