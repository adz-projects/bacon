import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Folder, Note } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    minimize: vi.fn(),
    toggleMaximize: vi.fn(),
    close: vi.fn(),
  }),
}));

import TitleBar from './TitleBar';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const folders: Folder[] = [
  { id: 'a', parent_id: null, name: 'Research', is_system: false },
  { id: 'b', parent_id: 'a', name: 'Papers', is_system: false },
];

const note = { id: 'n', folder_id: 'b', title: 'Attention' } as Note;

describe('TitleBar', () => {
  afterEach(() => {
    useNotesStore.setState({ currentNote: null, currentSource: null, folders: [] });
    document.body.innerHTML = '';
  });

  async function render() {
    const host = document.createElement('div');
    document.body.appendChild(host);
    await act(async () => {
      createRoot(host).render(<TitleBar />);
    });
    return host;
  }

  it('shows the app name when nothing is open and not a folder trail', async () => {
    const host = await render();
    expect(host.querySelector('.breadcrumb')).toBeNull();
    expect(host.textContent).toContain('Bacon');
  });

  it('shows Folder › Subfolder › Title for an open note', async () => {
    useNotesStore.setState({ folders, currentNote: note });
    const host = await render();
    const crumbs = [...host.querySelectorAll('.breadcrumb .crumb')].map((c) => c.textContent);
    expect(crumbs).toEqual(['Research', 'Papers', 'Attention']);
  });

  it('shows the folder trail while a folder is being browsed', async () => {
    useNotesStore.setState({ folders, selectedFolderId: 'b', currentNote: null });
    const host = await render();
    const crumbs = [...host.querySelectorAll('.breadcrumb .crumb')].map((c) => c.textContent);
    expect(crumbs).toEqual(['Research', 'Papers']);
  });
});
