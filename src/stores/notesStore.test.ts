import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useNotesStore } from './notesStore';
import { ipc } from '@/lib/ipc';
import type { Note } from '@/lib/types';

vi.mock('@/lib/ipc', () => ({
  ipc: {
    updateNote: vi.fn(),
    getNote: vi.fn(),
    tagsForNote: vi.fn(async () => []),
    setLastNote: vi.fn(async () => {}),
    snapshotNote: vi.fn(async () => {}),
    maybeFileNote: vi.fn(async () => {}),
    createNote: vi.fn(),
    listFolders: vi.fn(async () => []),
    listNotes: vi.fn(async () => []),
    listTags: vi.fn(async () => []),
    listSources: vi.fn(async () => []),
  },
  onDbChanged: vi.fn(async () => () => {}),
}));

const note = (id: string, title = 't', body = 'b'): Note => ({
  id,
  folder_id: 'general',
  title,
  body_md: body,
  created_at: '2026-01-01T00:00:00+00:00',
  updated_at: '2026-01-01T00:00:00+00:00',
  placed_by: 'user',
  created_by: 'user',
  encrypted: false,
});

beforeEach(() => {
  vi.clearAllMocks();
  useNotesStore.setState({
    currentNote: null,
    currentTags: [],
    dirty: false,
    saveState: 'idle',
    saveError: null,
    historyOpen: false,
  });
});

describe('save state', () => {
  it('a successful save ends at saved and clears an earlier error', async () => {
    const saved = note('note_1', 't2', 'b2');
    vi.mocked(ipc.updateNote).mockResolvedValue(saved);
    useNotesStore.setState({ currentNote: note('note_1'), saveState: 'error', saveError: 'old' });

    await useNotesStore.getState().saveCurrent('t2', 'b2');

    const s = useNotesStore.getState();
    expect(s.saveState).toBe('saved');
    expect(s.saveError).toBeNull();
    expect(s.currentNote).toEqual(saved);
    expect(s.dirty).toBe(true);
  });

  it('a failed save is a visible state, and the error still propagates', async () => {
    vi.mocked(ipc.updateNote).mockRejectedValue('The vault is locked');
    useNotesStore.setState({ currentNote: note('note_1') });

    await expect(useNotesStore.getState().saveCurrent('t2', 'b2')).rejects.toBe(
      'The vault is locked'
    );

    const s = useNotesStore.getState();
    expect(s.saveState).toBe('error');
    expect(s.saveError).toBe('The vault is locked');
    expect(s.currentNote?.title).toBe('t'); // unchanged
  });

  it('a save landing after the note was switched belongs to the old note', async () => {
    let resolve: (n: Note) => void = () => {};
    vi.mocked(ipc.updateNote).mockImplementation(() => new Promise<Note>((r) => (resolve = r)));
    useNotesStore.setState({ currentNote: note('note_1') });

    const pending = useNotesStore.getState().saveCurrent('t2', 'b2');
    // The user opens another note while the save is in flight.
    useNotesStore.setState({ currentNote: note('note_2'), saveState: 'idle' });
    resolve(note('note_1', 't2', 'b2'));
    await pending;

    const s = useNotesStore.getState();
    expect(s.currentNote?.id).toBe('note_2');
    expect(s.saveState).toBe('idle');
  });

  it('opening a note starts quiet', async () => {
    vi.mocked(ipc.getNote).mockResolvedValue(note('note_2'));
    useNotesStore.setState({ saveState: 'error', saveError: 'old' });

    await useNotesStore.getState().openNote('note_2');

    const s = useNotesStore.getState();
    expect(s.saveState).toBe('idle');
    expect(s.saveError).toBeNull();
  });

  it('closing a note starts quiet', async () => {
    useNotesStore.setState({ currentNote: note('note_1'), saveState: 'saved' });

    await useNotesStore.getState().closeNote();

    const s = useNotesStore.getState();
    expect(s.currentNote).toBeNull();
    expect(s.saveState).toBe('idle');
  });
});
