import { beforeEach, describe, expect, it, vi } from 'vitest';
import { setEditorBridge, setEditorFlush, useNotesStore, type NoteText } from './notesStore';
import { ipc } from '@/lib/ipc';
import type { Note, SaveOutcome } from '@/lib/types';

vi.mock('@/lib/ipc', () => ({
  ipc: {
    updateNote: vi.fn(),
    saveNote: vi.fn(),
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
    vi.mocked(ipc.saveNote).mockResolvedValue({ note: saved, changed: false });
    useNotesStore.setState({ currentNote: note('note_1'), saveState: 'error', saveError: 'old' });

    await useNotesStore.getState().saveCurrent('t2', 'b2');

    const s = useNotesStore.getState();
    expect(s.saveState).toBe('saved');
    expect(s.saveError).toBeNull();
    expect(s.currentNote).toEqual(saved);
    expect(s.dirty).toBe(true);
  });

  it('a failed save is a visible state, and the error still propagates', async () => {
    vi.mocked(ipc.saveNote).mockRejectedValue('The vault is locked');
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
    let resolve: (n: SaveOutcome) => void = () => {};
    vi.mocked(ipc.saveNote).mockImplementation(
      () => new Promise<SaveOutcome>((r) => (resolve = r))
    );
    useNotesStore.setState({ currentNote: note('note_1') });

    const pending = useNotesStore.getState().saveCurrent('t2', 'b2');
    await vi.waitFor(() => expect(ipc.saveNote).toHaveBeenCalled());
    // The user opens another note while the save is in flight.
    useNotesStore.setState({ currentNote: note('note_2'), saveState: 'idle' });
    resolve({ note: note('note_1', 't2', 'b2'), changed: false });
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

  it('saves run one at a time, each from what the one before left', async () => {
    const running: ((n: SaveOutcome) => void)[] = [];
    vi.mocked(ipc.saveNote).mockImplementation(
      () => new Promise<SaveOutcome>((r) => running.push(r))
    );
    useNotesStore.setState({ currentNote: note('note_1', 't', 'b0') });

    const first = useNotesStore.getState().saveCurrent('t', 'b1');
    const second = useNotesStore.getState().saveCurrent('t', 'b2');
    await vi.waitFor(() => expect(running).toHaveLength(1));

    running[0]({ note: note('note_1', 't', 'b1'), changed: false });
    await first;
    await vi.waitFor(() => expect(running).toHaveLength(2));
    expect(vi.mocked(ipc.saveNote).mock.calls[1][3]).toMatchObject({ body_md: 'b1' });
    running[1]({ note: note('note_1', 't', 'b2'), changed: false });
    await second;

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

  it('a change made elsewhere is merged into the save, not overwritten', async () => {
    const theirs = note('note_1', 't', 'text\n\nadded by a tool');
    const both = note('note_1', 't', 'my text\n\nadded by a tool');
    vi.mocked(ipc.saveNote)
      .mockResolvedValueOnce({ note: theirs, changed: true })
      .mockResolvedValueOnce({ note: both, changed: false });
    let screen: NoteText = { title: 't', body_md: 'my text' };
    setEditorBridge({ noteId: 'note_1', read: () => screen, apply: (t) => (screen = t) });
    useNotesStore.setState({ currentNote: note('note_1', 't', 'text') });

    await useNotesStore.getState().saveCurrent('t', 'my text');
    setEditorBridge(null);

    const second = vi.mocked(ipc.saveNote).mock.calls[1];
    expect(second[2]).toBe('my text\n\nadded by a tool');
    expect(second[3]).toMatchObject({ body_md: theirs.body_md });
    expect(screen.body_md).toBe('my text\n\nadded by a tool');
    expect(ipc.snapshotNote).not.toHaveBeenCalled();
  });

  it('the same passage changed twice keeps the user’s and versions the other', async () => {
    vi.mocked(ipc.saveNote)
      .mockResolvedValueOnce({ note: note('note_1', 't', 'theirs'), changed: true })
      .mockResolvedValueOnce({ note: note('note_1', 't', 'mine'), changed: false });
    useNotesStore.setState({ currentNote: note('note_1', 't', 'base') });

    await useNotesStore.getState().saveCurrent('t', 'mine');

    expect(ipc.snapshotNote).toHaveBeenCalledWith('note_1');
    expect(useNotesStore.getState().currentNote?.body_md).toBe('mine');
  });

  it('text arriving from outside keeps typing that is not saved yet', () => {
    let screen: NoteText = { title: 't', body_md: 'one two and typing' };
    setEditorBridge({ noteId: 'note_1', read: () => screen, apply: (t) => (screen = t) });
    useNotesStore.setState({ currentNote: note('note_1', 't', 'one two') });

    useNotesStore.getState().adoptNote(note('note_1', 't', 'ONE two'));
    setEditorBridge(null);

    expect(screen.body_md).toBe('ONE two and typing');
    expect(useNotesStore.getState().dirty).toBe(true);
  });

  it('a note that cannot be saved stays open until told otherwise', async () => {
    setEditorFlush(async () => {
      throw new Error('database is locked');
    });
    useNotesStore.setState({ currentNote: note('note_1') });

    await expect(useNotesStore.getState().closeNote()).rejects.toThrow('database is locked');
    expect(useNotesStore.getState().currentNote?.id).toBe('note_1');

    await useNotesStore.getState().closeNote(true);
    setEditorFlush(null);
    expect(useNotesStore.getState().currentNote).toBeNull();
  });

  it('toggles and persists the note taxonomy bar visibility', () => {
    useNotesStore.setState({ taxonomyBarOpen: false });
    useNotesStore.getState().toggleTaxonomyBar();
    expect(useNotesStore.getState().taxonomyBarOpen).toBe(true);
    useNotesStore.getState().toggleTaxonomyBar();
    expect(useNotesStore.getState().taxonomyBarOpen).toBe(false);
  });
});
