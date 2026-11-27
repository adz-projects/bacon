import { create } from 'zustand';

/** A place the user was reading before a citation took them elsewhere. */
export interface Place {
  kind: 'note' | 'source';
  id: string;
  title: string;
}

/** Most places kept to go back to. */
const MAX_PLACES = 30;

interface NavState {
  /** Where Back goes, newest last. */
  back: Place[];
  push: (place: Place) => void;
  pop: () => Place | null;
  /** Drop a place that no longer exists (deleted, moved into the vault). */
  forget: (id: string) => void;
}

/** The in-window back stack: opening a citation in the same window
    remembers where the user was, and the title bar's Back returns there
    (like a browser's back, one place at a time). */
export const useNavStore = create<NavState>((set, get) => ({
  back: [],
  push: (place) =>
    set((s) => {
      const last = s.back[s.back.length - 1];
      if (last && last.kind === place.kind && last.id === place.id) return s;
      return { back: [...s.back, place].slice(-MAX_PLACES) };
    }),
  pop: () => {
    const stack = get().back;
    const last = stack[stack.length - 1] ?? null;
    if (last) set({ back: stack.slice(0, -1) });
    return last;
  },
  forget: (id) => set((s) => ({ back: s.back.filter((p) => p.id !== id) })),
}));
