import { create } from 'zustand';

export type HubView = 'notes' | 'search' | 'chat' | 'settings' | 'wizard';
export type SettingsSection = 'providers' | 'mcp' | 'search' | 'filing' | 'appearance' | 'advanced';

interface RouteState {
  view: HubView;
  settingsSection: SettingsSection;
  chatFolderId: string | null;
  goto: (view: HubView, section?: SettingsSection) => void;
  openChat: (folderId: string) => void;
}

export const useRouteStore = create<RouteState>((set) => ({
  view: 'notes',
  settingsSection: 'providers',
  chatFolderId: null,
  goto: (view, section) => set((s) => ({ view, settingsSection: section ?? s.settingsSection })),
  openChat: (folderId) => set({ view: 'chat', chatFolderId: folderId }),
}));
