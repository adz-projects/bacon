import { create } from 'zustand';
import { ipc, onDbChanged } from '@/lib/ipc';
import type { Folder, Note, NoteSummary, Source, Tag } from '@/lib/types';

export const TO_BE_FILED = 'to-be-filed';
export const GENERAL = 'general';
/** The vault: notes only, never read by a model, optionally encrypted. */
export const VAULT = 'vault';

/** How the open note's last save went. `idle` shows nothing; `saved` fades
    back to `idle` after a moment (the title bar owns that timer). */
export type SaveState = 'idle' | 'saving' | 'saved' | 'error';

/// The open editor's "save what is on screen now" hook. Typing is saved on a
/// debounce; anything that leaves the note or rewrites it from outside must
/// flush first, or the last keystrokes are lost.
let editorFlush: (() => Promise<void>) | null = null;
/// Monotonic counter so an older overlapping save never overwrites a newer one.
let saveGeneration = 0;

export function setEditorFlush(flush: (() => Promise<void>) | null) {
  editorFlush = flush;
}

interface NotesState {
  folders: Folder[];
  notes: NoteSummary[];
  sources: Source[];
  tags: Tag[];
  selectedFolderId: string | null;
  selectedTagId: string | null;
  currentNote: Note | null;
  currentSource: Source | null;
  currentTags: Tag[];
  dirty: boolean;
  saveState: SaveState;
  saveError: string | null;
  treeOpen: boolean;
  historyOpen: boolean;
  /// A passage to scroll to once the note's editor is mounted (citations).
  pendingReveal: { noteId: string; text: string } | null;
  /// Text to insert at the cursor once the note's editor is mounted (a file
  /// dropped onto the note imports a source and references it).
  pendingInsert: { noteId: string; text: string } | null;
  /// A freshly created note: focus its title once the editor is mounted.
  pendingTitleFocus: string | null;
  /// A note waiting for the user to confirm moving it into the vault.
  /** Notes waiting for the user to confirm a move into the vault. `title`
      names them in the question (a note's title, or "3 notes"). */
  pendingVaultMove: { ids: string[]; title: string } | null;

  init: (restoreLastNote?: boolean) => Promise<void>;
  refreshLists: () => Promise<void>;
  selectFolder: (id: string | null) => Promise<void>;
  selectTag: (id: string | null) => Promise<void>;
  toggleTree: () => void;
  setHistoryOpen: (open: boolean) => void;

  openNote: (id: string) => Promise<void>;
  openNoteAtPassage: (id: string, text: string) => Promise<void>;
  consumeReveal: () => { noteId: string; text: string } | null;
  consumeInsert: () => { noteId: string; text: string } | null;
  closeNote: () => Promise<void>;
  /// Save the open editor's pending typing (no-op when there is none).
  flushEditor: () => Promise<void>;
  openSource: (id: string) => Promise<void>;
  closeSource: () => void;
  deleteSource: (id: string) => Promise<void>;
  /** Make a source an editable note in the same folder, and open it. */
  editSource: (id: string) => Promise<void>;
  /** Convert several sources to notes in place, without opening them. */
  convertSources: (ids: string[]) => Promise<void>;
  /** Close the open note (saving it) and start a new one, optionally with
      some starting text (the selection it was started from). */
  createNote: (folderId: string | null, body?: string) => Promise<void>;
  saveCurrent: (title: string, bodyMd: string) => Promise<void>;
  snapshotIfDirty: () => Promise<void>;
  deleteCurrent: () => Promise<void>;
  /** Delete notes by id (the list's menu); the open one is closed first. */
  deleteNotes: (ids: string[]) => Promise<void>;
  moveCurrent: (folderId: string) => Promise<void>;
  /// Move a note or source (from a list row) to another folder.
  moveNoteTo: (id: string, folderId: string) => Promise<void>;
  /// Like `moveNoteTo`, but a move into the vault first asks (it removes the
  /// note's comments, tags and, if encrypted, history).
  requestMoveNote: (
    id: string,
    title: string,
    fromFolderId: string,
    folderId: string
  ) => Promise<void>;
  confirmVaultMove: () => Promise<void>;
  cancelVaultMove: () => void;
  moveSourceTo: (id: string, folderId: string) => Promise<void>;
  moveCurrentSource: (folderId: string) => Promise<void>;
  refreshCurrentTags: () => Promise<void>;
  /** Re-read the lists, the open note and its tags after a change made
      outside the editor (another process, or Ask everything's changes). */
  syncFromDb: () => void;
  setCurrentTags: (tagIds: string[]) => Promise<void>;

  createFolder: (name: string, parentId: string | null) => Promise<void>;
  renameFolder: (id: string, name: string) => Promise<void>;
  moveFolder: (id: string, parentId: string | null) => Promise<void>;
  deleteFolder: (id: string) => Promise<void>;
  createTag: (name: string) => Promise<Tag>;
  deleteTag: (id: string) => Promise<void>;
}

export const useNotesStore = create<NotesState>((set, get) => ({
  folders: [],
  notes: [],
  sources: [],
  tags: [],
  selectedFolderId: TO_BE_FILED,
  selectedTagId: null,
  currentNote: null,
  currentSource: null,
  currentTags: [],
  dirty: false,
  saveState: 'idle',
  saveError: null,
  treeOpen: true,
  historyOpen: false,
  pendingReveal: null,
  pendingInsert: null,
  pendingTitleFocus: null,
  pendingVaultMove: null,

  init: async (restoreLastNote = false) => {
    if (restoreLastNote) {
      const lastId = await ipc.takeInitialNote().catch(() => null);
      if (lastId) {
        try {
          await get().openNote(lastId);
          const opened = get().currentNote;
          if (opened) {
            set({ selectedFolderId: opened.folder_id, selectedTagId: null });
          }
        } catch {
          // Deleted note or locked encrypted vault: stay on the note list.
        }
      }
    }
    await get().refreshLists();
    await onDbChanged(() => get().syncFromDb());
  },

  syncFromDb: () => {
    const s = get();
    void s.refreshLists();
    // Tags can change from outside the editor (auto-tagging, bacon-mcp).
    void s.refreshCurrentTags().catch(() => {});
    if (s.currentNote && !s.dirty) {
      void ipc.getNote(s.currentNote.id).then((note) => {
        if (get().currentNote?.id === note.id && !get().dirty) {
          set({ currentNote: note });
        }
      });
    }
  },

  refreshLists: async () => {
    const { selectedFolderId, selectedTagId } = get();
    const [folders, notes, tags, sources] = await Promise.all([
      ipc.listFolders(),
      ipc.listNotes(selectedFolderId, selectedTagId),
      ipc.listTags(),
      ipc.listSources(selectedTagId ? null : selectedFolderId, selectedTagId),
    ]);
    set({ folders, notes, tags, sources });
  },

  selectFolder: async (id) => {
    await get().closeNote();
    get().closeSource();
    set({ selectedFolderId: id, selectedTagId: null });
    await get().refreshLists();
  },

  selectTag: async (id) => {
    await get().closeNote();
    get().closeSource();
    set({ selectedTagId: id, selectedFolderId: null });
    await get().refreshLists();
  },

  toggleTree: () => set((s) => ({ treeOpen: !s.treeOpen })),
  setHistoryOpen: (open) => set({ historyOpen: open }),

  openNote: async (id) => {
    const current = get().currentNote;
    if (current?.id === id) return;
    await get().closeNote();
    get().closeSource();
    const [note, tags] = await Promise.all([ipc.getNote(id), ipc.tagsForNote(id)]);
    saveGeneration += 1;
    set({
      currentNote: note,
      currentTags: tags,
      dirty: false,
      historyOpen: false,
      saveState: 'idle',
      saveError: null,
    });
    void ipc.setLastNote(note.id).catch(() => {});
  },

  openNoteAtPassage: async (id, text) => {
    await get().openNote(id);
    // The editor watches this, so it also works when the note was already open.
    set({ pendingReveal: { noteId: id, text } });
  },

  consumeReveal: () => {
    const reveal = get().pendingReveal;
    if (reveal) set({ pendingReveal: null });
    return reveal;
  },

  consumeInsert: () => {
    const insert = get().pendingInsert;
    if (insert) set({ pendingInsert: null });
    return insert;
  },

  flushEditor: async () => {
    if (editorFlush) await editorFlush().catch(() => {});
  },

  closeNote: async () => {
    await get().flushEditor();
    const { currentNote, dirty } = get();
    if (currentNote && dirty) {
      // Leaving a note must always work, even when its snapshot cannot be
      // taken (e.g. the vault just locked with the note open).
      await ipc.snapshotNote(currentNote.id).catch(() => {});
    }
    if (currentNote) {
      // Filing runs on close, never while editing (rule 6). Best-effort:
      // no provider / engine down is a silent skip, not an error.
      void ipc.maybeFileNote(currentNote.id).catch(() => {});
    }
    saveGeneration += 1;
    set({
      currentNote: null,
      currentTags: [],
      dirty: false,
      historyOpen: false,
      saveState: 'idle',
      saveError: null,
    });
  },

  openSource: async (id) => {
    await get().closeNote();
    const source = await ipc.getSource(id);
    set({ currentSource: source });
  },

  closeSource: () => set({ currentSource: null }),

  editSource: async (id) => {
    const noteId = await ipc.convertSourceToNote(id);
    if (get().currentSource?.id === id) set({ currentSource: null });
    await get().refreshLists();
    await get().openNote(noteId);
  },

  convertSources: async (ids) => {
    try {
      for (const id of ids) {
        await ipc.convertSourceToNote(id);
        if (get().currentSource?.id === id) set({ currentSource: null });
      }
    } finally {
      await get().refreshLists();
    }
  },

  deleteSource: async (id) => {
    await ipc.deleteSource(id);
    if (get().currentSource?.id === id) set({ currentSource: null });
    await get().refreshLists();
  },

  createNote: async (folderId, body) => {
    await get().closeNote();
    get().closeSource();
    let note = await ipc.createNote(folderId, null);
    if (body) note = await ipc.updateNote(note.id, null, body);
    await get().refreshLists();
    saveGeneration += 1;
    set({
      currentNote: note,
      currentTags: [],
      dirty: false,
      historyOpen: false,
      pendingTitleFocus: note.id,
      saveState: 'idle',
      saveError: null,
    });
    void ipc.setLastNote(note.id).catch(() => {});
  },

  saveCurrent: async (title, bodyMd) => {
    const note = get().currentNote;
    if (!note) return;
    const generation = ++saveGeneration;
    set({ saveState: 'saving' });
    let updated: Note;
    try {
      updated = await ipc.updateNote(note.id, title, bodyMd);
    } catch (e) {
      // A failed save is a state, not a silence: the title bar says so
      // (a locked vault, most often) until the next save succeeds.
      if (generation === saveGeneration && get().currentNote?.id === note.id) {
        set({ saveState: 'error', saveError: String(e) });
      }
      throw e;
    }
    // Another note (or a newer save on this one) may have run while this save
    // was in flight: an older result must never replace a newer one.
    if (generation !== saveGeneration || get().currentNote?.id !== note.id) return;
    set({ currentNote: updated, dirty: true, saveState: 'saved', saveError: null });
  },

  snapshotIfDirty: async () => {
    const { currentNote, dirty } = get();
    if (currentNote && dirty) {
      await ipc.snapshotNote(currentNote.id);
      if (get().currentNote?.id === currentNote.id) set({ dirty: false });
      await get().refreshLists();
    }
  },

  deleteCurrent: async () => {
    const note = get().currentNote;
    if (!note) return;
    await ipc.deleteNote(note.id);
    saveGeneration += 1;
    set({
      currentNote: null,
      currentTags: [],
      dirty: false,
      historyOpen: false,
      saveState: 'idle',
      saveError: null,
    });
    await get().refreshLists();
  },

  deleteNotes: async (ids) => {
    if (ids.length === 0) return;
    if (get().currentNote && ids.includes(get().currentNote!.id)) {
      saveGeneration += 1;
      set({
        currentNote: null,
        currentTags: [],
        dirty: false,
        historyOpen: false,
        saveState: 'idle',
        saveError: null,
      });
    }
    try {
      for (const id of ids) await ipc.deleteNote(id);
    } finally {
      await get().refreshLists();
    }
  },

  moveCurrent: async (folderId) => {
    const note = get().currentNote;
    if (!note) return;
    await get().requestMoveNote(note.id, note.title, note.folder_id, folderId);
  },

  requestMoveNote: async (id, title, fromFolderId, folderId) => {
    if (folderId === VAULT && fromFolderId !== VAULT) {
      set({ pendingVaultMove: { ids: [id], title } });
      return;
    }
    await get().moveNoteTo(id, folderId);
  },

  confirmVaultMove: async () => {
    const pending = get().pendingVaultMove;
    set({ pendingVaultMove: null });
    for (const id of pending?.ids ?? []) await get().moveNoteTo(id, VAULT);
  },

  cancelVaultMove: () => set({ pendingVaultMove: null }),

  moveNoteTo: async (id, folderId) => {
    if (get().currentNote?.id === id) await get().flushEditor();
    const moved = await ipc.moveNote(id, folderId);
    if (get().currentNote?.id === id) set({ currentNote: moved });
    await get().refreshLists();
  },

  moveSourceTo: async (id, folderId) => {
    const moved = await ipc.moveSource(id, folderId);
    if (get().currentSource?.id === id) set({ currentSource: moved });
    await get().refreshLists();
  },

  moveCurrentSource: async (folderId) => {
    const source = get().currentSource;
    if (source) await get().moveSourceTo(source.id, folderId);
  },

  refreshCurrentTags: async () => {
    const note = get().currentNote;
    if (!note) return;
    const tags = await ipc.tagsForNote(note.id);
    if (get().currentNote?.id === note.id) set({ currentTags: tags });
  },

  setCurrentTags: async (tagIds) => {
    const note = get().currentNote;
    if (!note) return;
    await ipc.setNoteTags(note.id, tagIds);
    await get().refreshCurrentTags();
    await get().refreshLists();
  },

  createFolder: async (name, parentId) => {
    await ipc.createFolder(name, parentId);
    await get().refreshLists();
  },

  renameFolder: async (id, name) => {
    await ipc.renameFolder(id, name);
    await get().refreshLists();
  },

  moveFolder: async (id, parentId) => {
    await ipc.moveFolder(id, parentId);
    await get().refreshLists();
  },

  deleteFolder: async (id) => {
    await ipc.deleteFolder(id);
    const { selectedFolderId } = get();
    if (selectedFolderId === id) set({ selectedFolderId: TO_BE_FILED });
    await get().refreshLists();
  },

  createTag: async (name) => {
    const tag = await ipc.createTag(name);
    await get().refreshLists();
    return tag;
  },

  deleteTag: async (id) => {
    await ipc.deleteTag(id);
    const { selectedTagId } = get();
    if (selectedTagId === id) set({ selectedTagId: null });
    await get().refreshLists();
    await get().refreshCurrentTags();
  },
}));
