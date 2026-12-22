import { create } from 'zustand';
import { ipc, onVaultChanged, onVaultLocking } from '@/lib/ipc';
import type { VaultStatus } from '@/lib/types';
import { useNotesStore, VAULT } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

interface VaultState {
  status: VaultStatus | null;
  init: () => Promise<void>;
  refresh: () => Promise<void>;
  unlock: (password: string) => Promise<void>;
  lock: () => Promise<void>;
}

/** Whether the vault's notes cannot be read right now. */
export function isLocked(status: VaultStatus | null): boolean {
  return !!status && status.encrypted && !status.unlocked;
}

export const useVaultStore = create<VaultState>((set, get) => ({
  status: null,

  init: async () => {
    await get().refresh();
    await onVaultChanged(() => void get().refresh());
    // Once it is locked nothing can be sealed: what is on screen goes in first.
    await onVaultLocking(() => {
      const notes = useNotesStore.getState();
      if (notes.currentNote?.folder_id === VAULT) void notes.flushEditor().catch(() => {});
    });
  },

  refresh: async () => {
    const before = get().status;
    const status = await ipc.vaultStatus();
    set({ status });
    const notes = useNotesStore.getState();
    // The vault locked (by hand or by itself) with one of its notes open: the
    // text must leave the screen, not just stop saving.
    // (By folder, not only the note's own `encrypted` flag: a note opened before
    // the vault was encrypted still carries `encrypted: false`.)
    if (
      isLocked(status) &&
      (notes.currentNote?.encrypted || notes.currentNote?.folder_id === VAULT)
    ) {
      useNotesStore.setState({ currentNote: null, currentTags: [], dirty: false });
      if (!isLocked(before)) useToastStore.getState().show('The vault is locked.', 'info');
    }
    await notes.refreshLists();
  },

  unlock: async (password) => {
    set({ status: await ipc.vaultUnlock(password) });
    await useNotesStore.getState().refreshLists();
  },

  lock: async () => {
    set({ status: await ipc.vaultLock() });
    await get().refresh();
  },
}));
