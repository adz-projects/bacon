import { create } from 'zustand';
import { onPartnerDelta, onPartnerDone } from '@/lib/ipc';
import type { CritiqueMarked } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

export type PartnerBusy = 'chat' | 'write' | 'critique';

interface PartnerState {
  streaming: Record<string, string>;
  busy: Record<string, PartnerBusy>;
  error: Record<string, string | null>;
  input: Record<string, string>;
  doneSeq: Record<string, number>;
  /** Which note's PartnerPanel is on screen right now, so background
      completions or errors surface as toasts when the panel was closed. */
  visibleNoteId: string | null;
  init: () => Promise<void>;
  setVisibleNote: (noteId: string | null) => void;
  setBusy: (noteId: string, busy: PartnerBusy | null) => void;
  setError: (noteId: string, error: string | null) => void;
  setInput: (noteId: string, text: string) => void;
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
  error: {},
  input: {},
  doneSeq: {},
  visibleNoteId: null,

  init: async () => {
    await onPartnerDelta((p) => {
      set((s) => ({
        streaming: { ...s.streaming, [p.note_id]: (s.streaming[p.note_id] ?? '') + p.text },
      }));
    });
    await onPartnerDone((p) => {
      set((s) => ({
        streaming: omit(s.streaming, p.note_id),
        busy: omit(s.busy, p.note_id),
        error: { ...s.error, [p.note_id]: p.error },
        doneSeq: { ...s.doneSeq, [p.note_id]: (s.doneSeq[p.note_id] ?? 0) + 1 },
      }));
      const visible = get().visibleNoteId === p.note_id;
      if (p.note) {
        if (useNotesStore.getState().currentNote?.id === p.note_id) {
          useNotesStore.setState({ currentNote: p.note, dirty: false });
        }
        if (!visible) {
          useToastStore
            .getState()
            .show('Revision applied. The previous text is in History.', 'info');
        }
      } else if (p.new_note) {
        // The new note sits beside this one; the lists show it at once.
        void useNotesStore.getState().refreshLists();
        const title = p.new_note.title || 'Untitled';
        useToastStore.getState().show(`Saved as a new note: “${title}”`, 'info');
      } else if (p.critique) {
        useToastStore.getState().show(critiqueSummary(p.critique), 'info');
      } else if (p.error && !visible) {
        useToastStore.getState().show(p.error, 'warn');
      }
    });
  },

  setVisibleNote: (noteId) => set({ visibleNoteId: noteId }),

  setBusy: (noteId, busy) =>
    set((s) => ({
      busy: busy ? { ...s.busy, [noteId]: busy } : omit(s.busy, noteId),
    })),

  setError: (noteId, error) => set((s) => ({ error: { ...s.error, [noteId]: error } })),

  setInput: (noteId, text) => set((s) => ({ input: { ...s.input, [noteId]: text } })),

  clearNote: (noteId) =>
    set((s) => ({
      streaming: omit(s.streaming, noteId),
      busy: omit(s.busy, noteId),
      error: omit(s.error, noteId),
    })),
}));
