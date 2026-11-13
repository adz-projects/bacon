import { create } from 'zustand';
import { ipc, onStackStatus, onStartupPhase } from '@/lib/ipc';
import type { EngineInfo, StackStatus, StartupPhase } from '@/lib/types';

interface StackState {
  status: StackStatus;
  phase: StartupPhase;
  engine: EngineInfo | null;
  refresh: () => Promise<void>;
  init: () => Promise<void>;
}

export const useStackStore = create<StackState>((set) => ({
  status: 'starting',
  phase: 'spawning_backend',
  engine: null,
  refresh: async () => {
    try {
      const engine = await ipc.getEngineInfo();
      set({ engine, status: engine.status });
    } catch {
      set({ engine: null });
    }
  },
  init: async () => {
    await onStackStatus((status) => {
      set({ status });
      void useStackStore.getState().refresh();
    });
    await onStartupPhase((phase) => set({ phase }));
    try {
      const [status, phase] = await Promise.all([ipc.getStackStatus(), ipc.getStartupPhase()]);
      set({ status, phase });
    } catch {
      // engine not up yet; events will catch us up
    }
    await useStackStore.getState().refresh();
  },
}));
