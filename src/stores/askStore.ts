import { create } from 'zustand';

interface AskState {
  open: boolean;
  setOpen: (open: boolean) => void;
}

/// The Ctrl+K ask modal, lifted into a store so any surface (the sidebar
/// chat button, the global shortcut) can open it.
export const useAskStore = create<AskState>((set) => ({
  open: false,
  setOpen: (open) => set({ open }),
}));
