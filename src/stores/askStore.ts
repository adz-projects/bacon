import { create } from 'zustand';

/** Text selected in the open note, offered to Ask as "the selection". */
export interface AskSelection {
  noteId: string;
  text: string;
}

interface AskState {
  open: boolean;
  setOpen: (open: boolean) => void;
  /** The live selection in the note editor (never a vault note's). */
  selection: AskSelection | null;
  setSelection: (selection: AskSelection | null) => void;
}

/// The Ask panel (Ctrl+K), docked beside every view, lifted into a store so
/// any surface (the sidebar chat button, the global shortcut) can open it.
export const useAskStore = create<AskState>((set) => ({
  open: false,
  setOpen: (open) => set({ open }),
  selection: null,
  setSelection: (selection) =>
    set((s) =>
      s.selection?.noteId === selection?.noteId && s.selection?.text === selection?.text
        ? s
        : { selection }
    ),
}));
