import { create } from 'zustand';
import { ipc } from '@/lib/ipc';
import type { ApprovalPrompt } from '@/lib/types';

interface ApprovalState {
  pending: ApprovalPrompt[];
  busyId: string | null;
  error: string | null;
  hydrate: () => Promise<void>;
  enqueue: (prompt: ApprovalPrompt) => void;
  resolve: (actionId: string) => void;
  /** Put the card away without an answer (the engine cannot be reached). */
  dismiss: (actionId: string) => void;
  answer: (
    actionId: string,
    decision: 'allow' | 'always_allow' | 'reject',
    message?: string
  ) => Promise<void>;
}

export const useApprovalStore = create<ApprovalState>((set, get) => ({
  pending: [],
  busyId: null,
  error: null,
  hydrate: async () => {
    try {
      const list = await ipc.listPendingApprovals();
      set({ pending: list });
    } catch {
      // Engine may not be ready yet; live events fill the queue once attached.
    }
  },
  enqueue: (prompt) => {
    set((s) =>
      s.pending.some((p) => p.action_id === prompt.action_id)
        ? s
        : { pending: [...s.pending, prompt], error: null }
    );
  },
  resolve: (actionId) => {
    set((s) => ({
      pending: s.pending.filter((p) => p.action_id !== actionId),
      busyId: s.busyId === actionId ? null : s.busyId,
      error: s.busyId === actionId ? null : s.error,
    }));
  },
  dismiss: (actionId) =>
    set((s) => ({
      pending: s.pending.filter((p) => p.action_id !== actionId),
      error: null,
    })),
  answer: async (actionId, decision, message) => {
    if (get().busyId) return;
    set({ busyId: actionId, error: null });
    try {
      await ipc.answerApproval(actionId, decision, message);
      set((s) => ({
        pending: s.pending.filter((p) => p.action_id !== actionId),
        busyId: null,
      }));
    } catch (e) {
      set({ busyId: null, error: String(e) });
    }
  },
}));
