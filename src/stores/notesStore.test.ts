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
    maybeSortNote: vi.fn(async () => 'skipped'),
    resortItem: vi.fn(async () => ({ classification: null, subjects: [] })),
    resortItems: vi.fn(async () => 0),
    createNote: vi.fn(),
    deleteNote: vi.fn(async () => {}),
    listFolders: vi.fn(async () => []),
    listNotes: vi.fn(async () => []),
    listTags: vi.fn(async () => []),
    listSources: vi.fn(async () => []),
    listFilteredItems: vi.fn(async () => ({ notes: [], sources: [] })),
    listSubjects: vi.fn(async () => []),
    sidebarTaxonomy: vi.fn(async () => ({ needs_look_count: 0, genres: [], subjects: [] })),
    listSmartViews: vi.fn(async () => []),
    listGenres: vi.fn(async () => []),
    getItemTaxonomy: vi.fn(async () => ({ classification: null, subjects: [] })),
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
  is_style_sample: false,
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

  it('an older overlapping save never overwrites a newer save on the same note', async () => {
    let firstResolve: (n: Note) => void = () => {};
    let secondResolve: (n: Note) => void = () => {};
    vi.mocked(ipc.updateNote)
      .mockImplementationOnce(() => new Promise<Note>((r) => (firstResolve = r)))
      .mockImplementationOnce(() => new Promise<Note>((r) => (secondResolve = r)));
    useNotesStore.setState({ currentNote: note('note_1', 't', 'b0') });

    const first = useNotesStore.getState().saveCurrent('t', 'b1');
    const second = useNotesStore.getState().saveCurrent('t', 'b2');

    secondResolve(note('note_1', 't', 'b2'));
    await second;
    firstResolve(note('note_1', 't', 'b1'));
    await first;

    const s = useNotesStore.getState();
    expect(s.currentNote?.body_md).toBe('b2');
    expect(s.saveState).toBe('saved');
  });

  it('creating a note closes any open source, focuses the title and records last note', async () => {
    const created = note('note_new', '', '');
    vi.mocked(ipc.createNote).mockResolvedValue(created);
    useNotesStore.setState({
      currentSource: {
        id: 'src_1',
        folder_id: 'general',
        kind: 'pdf',
        title: 'Doc',
        origin: '/doc.pdf',
        fingerprint: 'fp',
        imported_at: '2026-01-01T00:00:00+00:00',
      },
    });

    await useNotesStore.getState().createNote('general');

    const s = useNotesStore.getState();
    expect(s.currentSource).toBeNull();
    expect(s.currentNote?.id).toBe('note_new');
    expect(s.pendingTitleFocus).toBe('note_new');
    expect(ipc.setLastNote).toHaveBeenCalledWith('note_new');
  });

  it('deleting the open note clears any failed-save state', async () => {
    useNotesStore.setState({
      currentNote: note('note_1'),
      saveState: 'error',
      saveError: 'locked',
    });

    await useNotesStore.getState().deleteCurrent();

    const s = useNotesStore.getState();
    expect(s.currentNote).toBeNull();
    expect(s.saveState).toBe('idle');
    expect(s.saveError).toBeNull();
  });

  it('toggles and persists the note taxonomy bar visibility', () => {
    useNotesStore.setState({ taxonomyBarOpen: false });
    useNotesStore.getState().toggleTaxonomyBar();
    expect(useNotesStore.getState().taxonomyBarOpen).toBe(true);
    useNotesStore.getState().toggleTaxonomyBar();
    expect(useNotesStore.getState().taxonomyBarOpen).toBe(false);
  });
});
