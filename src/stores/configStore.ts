import { create } from 'zustand';
import { ipc, onConfigChanged } from '@/lib/ipc';
import { applyTheme } from '@/lib/theme';
import type { Config } from '@/lib/types';

interface ConfigState {
  config: Config | null;
  recovered: boolean;
  load: () => Promise<void>;
  init: () => Promise<void>;
}

export const useConfigStore = create<ConfigState>((set, get) => ({
  config: null,
  recovered: false,
  load: async () => {
    const config = await ipc.getConfig();
    set({ config });
    await applyTheme(config.theme, config.theme_style);
  },
  init: async () => {
    const recovered = await ipc.getConfigRecovered().catch(() => false);
    set({ recovered });
    await get().load();
    await onConfigChanged(() => void get().load());
  },
}));
