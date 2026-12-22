import { create } from 'zustand';
import { ipc, onDbChanged } from '@/lib/ipc';
import { mergeText, mergeTitle } from '@/lib/mergeText';
import { useToastStore } from '@/stores/toastStore';
import type {
  FilteredNote,
  FilteredSource,
  Folder,
  GenreInfo,
  ItemFilter,
  ItemTaxonomy,
  Note,
  NoteSummary,
  SidebarTaxonomy,
  SmartView,
  Source,
  SubjectSummary,
  Tag,
} from '@/lib/types';

export const GENERAL = 'general';
/** The vault: notes only, never read by a model, optionally encrypted. */
export const VAULT = 'vault';

let syncDebounceTimer: ReturnType<typeof setTimeout> | null = null;
/** When the change now waiting to be shown arrived. */
let syncSince: number | null = null;

export type SidebarMode = 'genre' | 'subject' | 'folders';

const SIDEBAR_MODE_KEY = 'bacon:sidebar-mode';
const TAXONOMY_BAR_KEY = 'bacon:taxonomy-bar-open';

function readSavedSidebarMode(): SidebarMode {
  try {
    const raw = window.localStorage.getItem(SIDEBAR_MODE_KEY);
    if (raw === 'genre' || raw === 'subject' || raw === 'folders') {
      return raw;
    }
  } catch {
    // Unavailable in non-DOM environments.
  }
  return 'genre';
}

function saveSidebarMode(mode: SidebarMode): void {
  try {
    window.localStorage.setItem(SIDEBAR_MODE_KEY, mode);
  } catch {
    // Ignore storage errors.
  }
}

function readSavedTaxonomyBarOpen(): boolean {
  try {
    return window.localStorage.getItem(TAXONOMY_BAR_KEY) === 'true';
  } catch {
    return false;
  }
}

function saveTaxonomyBarOpen(open: boolean): void {
  try {
    window.localStorage.setItem(TAXONOMY_BAR_KEY, open ? 'true' : 'false');
  } catch {
    // Ignore storage errors.
  }
}

export const EMPTY_FILTER: ItemFilter = {
  genre_id: null,
  schema_type: null,
  subject_ids: [],
  folder_id: null,
  needs_look: false,
};

/** How the open note's last save went. `idle` shows nothing; `saved` fades
    back to `idle` after a moment (the title bar owns that timer). */
export type SaveState = 'idle' | 'saving' | 'saved' | 'error';

/** The note's text: what the editor holds, or what is stored. */
export interface NoteText {
  title: string;
  body_md: string;
}

/** The open editor, for putting text into it without losing typing that has
    not been saved yet. */
export interface EditorBridge {
  noteId: string;
  read: () => NoteText;
  apply: (text: NoteText) => void;
}

let editorFlush: (() => Promise<void>) | null = null;
let editorBridge: EditorBridge | null = null;
let saveGeneration = 0;
/** One save at a time: an older text can never land after a newer one. */
let saveQueue: Promise<unknown> = Promise.resolve();
/** When the user last typed, so a background refresh waits for a pause. */
let lastTyped = 0;

/** A pause in typing before the lists are refreshed for a change, and the
    longest they wait for one. */
const TYPING_QUIET_MS = 2000;
const REFRESH_MAX_WAIT_MS = 15000;

export function setEditorBridge(bridge: EditorBridge | null) {
  editorBridge = bridge;
}

export function noteTyping() {
  lastTyped = Date.now();
}

/** Put `incoming` (the note as stored) into the open editor, keeping whatever
    was typed since `base`. The two changed the same passage: the user's stays
    in the note and the other is kept in History. */
function intoEditor(incoming: Note, base: NoteText): boolean {
  if (!editorBridge || editorBridge.noteId !== incoming.id) return true;
  const local = editorBridge.read();
  const body = mergeText(base.body_md, local.body_md, incoming.body_md);
  const title = mergeTitle(base.title, local.title, incoming.title);
  if (body.conflict) keepOther(incoming.id);
  if (title !== local.title || body.text !== local.body_md) {
    editorBridge.apply({ title, body_md: body.text });
  }
  return title === incoming.title && body.text === incoming.body_md;
}

/** The stored text is about to be replaced by the user's: a version first. */
function keepOther(noteId: string): Promise<void> {
  useToastStore
    .getState()
    .show(
      'This note was also changed somewhere else. Your text is kept; the other version is in History.',
      'warn'
    );
  return ipc.snapshotNote(noteId).then(
    () => undefined,
    () => undefined
  );
}

export function setEditorFlush(flush: (() => Promise<void>) | null) {
  editorFlush = flush;
}

interface NotesState {
  folders: Folder[];
  notes: NoteSummary[];
  sources: Source[];
  filteredNotes: FilteredNote[];
  filteredSources: FilteredSource[];
  tags: Tag[];
  genres: GenreInfo[];
  subjects: SubjectSummary[];
  sidebarTaxonomy: SidebarTaxonomy | null;
  smartViews: SmartView[];
  sidebarMode: SidebarMode;
  filter: ItemFilter;
  selectedFolderId: string | null;
  selectedTagId: string | null;
  currentNote: Note | null;
  currentSource: Source | null;
  currentTags: Tag[];
  currentTaxonomy: ItemTaxonomy | null;
  dirty: boolean;
  saveState: SaveState;
  saveError: string | null;
  treeOpen: boolean;
  taxonomyBarOpen: boolean;
  historyOpen: boolean;
  pendingReveal: { noteId: string; text: string } | null;
  pendingInsert: { noteId: string; text: string } | null;
  pendingTitleFocus: string | null;
  pendingVaultMove: { ids: string[]; title: string } | null;

  init: (restoreLastNote?: boolean) => Promise<void>;
  refreshLists: () => Promise<void>;
  setSidebarMode: (mode: SidebarMode) => void;
  setFilter: (patch: Partial<ItemFilter>) => Promise<void>;
  clearFilter: () => Promise<void>;
  applySmartView: (view: SmartView) => Promise<void>;
  selectFolder: (id: string | null) => Promise<void>;
  selectTag: (id: string | null) => Promise<void>;
  toggleTree: () => void;
  toggleTaxonomyBar: () => void;
  setHistoryOpen: (open: boolean) => void;

  openNote: (id: string) => Promise<void>;
  openNoteAtPassage: (id: string, text: string) => Promise<void>;
  consumeReveal: () => { noteId: string; text: string } | null;
  consumeInsert: () => { noteId: string; text: string } | null;
  /** Save and close the open note. When it cannot be saved it stays open and
      this rejects; `force` closes it anyway. */
  closeNote: (force?: boolean) => Promise<void>;
  /** Save what is on screen now. Rejects when it could not be saved. */
  flushEditor: () => Promise<void>;
  /** Show `note` (the open note, as it is now stored) in the editor, keeping
      anything typed that is not in it yet. `sameText` when only its folder
      or marks changed, so typing still owed a version keeps being owed one. */
  adoptNote: (note: Note, sameText?: boolean) => void;
  openSource: (id: string) => Promise<void>;
  closeSource: () => void;
  deleteSource: (id: string) => Promise<void>;
  editSource: (id: string) => Promise<void>;
  convertSources: (ids: string[]) => Promise<void>;
  createNote: (folderId: string | null, body?: string) => Promise<void>;
  saveCurrent: (title: string, bodyMd: string) => Promise<void>;
  snapshotIfDirty: () => Promise<void>;
  deleteCurrent: () => Promise<void>;
  deleteNotes: (ids: string[]) => Promise<void>;
  moveCurrent: (folderId: string) => Promise<void>;
  requestMoveNote: (
    id: string,
    title: string,
    fromFolderId: string,
    folderId: string
  ) => Promise<void>;
  confirmVaultMove: () => Promise<void>;
  cancelVaultMove: () => void;
  moveNoteTo: (id: string, folderId: string) => Promise<void>;
  moveSourceTo: (id: string, folderId: string) => Promise<void>;
  moveCurrentSource: (folderId: string) => Promise<void>;
  refreshCurrentTags: () => Promise<void>;
  refreshCurrentTaxonomy: () => Promise<void>;
  syncFromDb: () => void;
  setCurrentTags: (tagIds: string[]) => Promise<void>;

  setItemGenre: (
    kind: 'note' | 'source',
    id: string,
    genreId: string,
    schemaType?: string | null,
    mainEntityType?: string | null
  ) => Promise<void>;
  addItemSubject: (
    kind: 'note' | 'source',
    id: string,
    subjectId: string,
    isPrimary?: boolean
  ) => Promise<void>;
  removeItemSubject: (kind: 'note' | 'source', id: string, subjectId: string) => Promise<void>;
  setPrimarySubject: (kind: 'note' | 'source', id: string, subjectId: string) => Promise<void>;
  confirmItemTaxonomy: (
    kind: 'note' | 'source',
    id: string,
    subjectId?: string | null
  ) => Promise<void>;
  setNoteStyleSample: (id: string, isSample: boolean) => Promise<void>;
  createSubject: (name: string, description?: string | null) => Promise<SubjectSummary>;
  renameSubject: (id: string, name: string) => Promise<void>;
  updateSubjectDescription: (id: string, description: string) => Promise<void>;
  deleteSubject: (id: string) => Promise<void>;
  mergeSubjects: (sourceId: string, targetId: string) => Promise<void>;
  createSmartView: (name: string, filter: ItemFilter) => Promise<void>;
  deleteSmartView: (id: string) => Promise<void>;
  resortItem: (kind: 'note' | 'source', id: string) => Promise<void>;
  resortItems: (items: { item_kind: 'note' | 'source'; item_id: string }[]) => Promise<number>;

  createFolder: (name: string, parentId: string | null) => Promise<void>;
  renameFolder: (id: string, name: string) => Promise<void>;
  moveFolder: (id: string, parentId: string | null) => Promise<void>;
  deleteFolder: (id: string) => Promise<void>;
  createTag: (name: string) => Promise<Tag>;
  deleteTag: (id: string) => Promise<void>;
}

function effectiveFilter(state: Pick<NotesState, 'filter' | 'selectedFolderId'>): ItemFilter {
  return {
    ...state.filter,
    folder_id: state.filter.folder_id ?? state.selectedFolderId,
  };
}

export const useNotesStore = create<NotesState>((set, get) => ({
  folders: [],
  notes: [],
  sources: [],
  filteredNotes: [],
  filteredSources: [],
  tags: [],
  genres: [],
  subjects: [],
  sidebarTaxonomy: null,
  smartViews: [],
  sidebarMode: readSavedSidebarMode(),
  filter: { ...EMPTY_FILTER },
  selectedFolderId: null,
  selectedTagId: null,
  currentNote: null,
  currentSource: null,
  currentTags: [],
  currentTaxonomy: null,
  dirty: false,
  saveState: 'idle',
  saveError: null,
  treeOpen: true,
  taxonomyBarOpen: readSavedTaxonomyBarOpen(),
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
            set({
              selectedFolderId: opened.folder_id,
              selectedTagId: null,
              filter: { ...EMPTY_FILTER, folder_id: opened.folder_id },
            });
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
    if (syncDebounceTimer !== null) clearTimeout(syncDebounceTimer);
    if (syncSince === null) syncSince = Date.now();
    const run = () => {
      // The user's own saves arrive here too: while they are typing, the lists
      // wait for a pause (saves check for outside changes by themselves).
      const quiet = Date.now() - lastTyped;
      const waited = Date.now() - (syncSince ?? 0);
      if (quiet < TYPING_QUIET_MS && waited < REFRESH_MAX_WAIT_MS) {
        syncDebounceTimer = setTimeout(run, TYPING_QUIET_MS - quiet);
        return;
      }
      syncDebounceTimer = null;
      syncSince = null;
      const s = get();
      void s.refreshLists().catch(() => {});
      void s.refreshCurrentTags().catch(() => {});
      void s.refreshCurrentTaxonomy().catch(() => {});
      const open = s.currentNote;
      if (!open) return;
      // Behind any save in flight, so what comes back is the text after it.
      saveQueue = saveQueue
        .then(async () => {
          const note = await ipc.getNote(open.id);
          const cur = get().currentNote;
          if (cur?.id !== note.id) return;
          const same = cur.title === note.title && cur.body_md === note.body_md;
          const settled = same || intoEditor(note, cur);
          set((st) => ({ currentNote: note, dirty: st.dirty || !settled }));
        })
        .catch(() => {});
    };
    syncDebounceTimer = setTimeout(run, 150);
  },

  refreshLists: async () => {
    const state = get();
    const active = effectiveFilter(state);
    const [folders, filtered, tags, subjects, sidebarTaxonomy, smartViews, genres] =
      await Promise.all([
        ipc.listFolders(),
        ipc.listFilteredItems(active),
        ipc.listTags(),
        ipc.listSubjects(),
        ipc.sidebarTaxonomy(),
        ipc.listSmartViews(),
        state.genres.length > 0 ? Promise.resolve(state.genres) : ipc.listGenres(),
      ]);
    set({
      folders,
      filteredNotes: filtered.notes,
      filteredSources: filtered.sources,
      notes: filtered.notes,
      sources: filtered.sources,
      tags,
      subjects,
      sidebarTaxonomy,
      smartViews,
      genres,
    });
  },

  setSidebarMode: (mode) => {
    saveSidebarMode(mode);
    set({ sidebarMode: mode });
  },

  setFilter: async (patch) => {
    await get().closeNote();
    get().closeSource();
    const nextFilter: ItemFilter = { ...get().filter, ...patch };
    set({
      filter: nextFilter,
      selectedFolderId: nextFilter.folder_id,
      selectedTagId: null,
    });
    await get().refreshLists();
  },

  clearFilter: async () => {
    await get().closeNote();
    get().closeSource();
    set({
      filter: { ...EMPTY_FILTER },
      selectedFolderId: null,
      selectedTagId: null,
    });
    await get().refreshLists();
  },

  applySmartView: async (view) => {
    await get().closeNote();
    get().closeSource();
    set({
      filter: { ...EMPTY_FILTER, ...view.filter },
      selectedFolderId: view.filter.folder_id ?? null,
      selectedTagId: null,
    });
    await get().refreshLists();
  },

  selectFolder: async (id) => {
    await get().closeNote();
    get().closeSource();
    set({
      selectedFolderId: id,
      selectedTagId: null,
      filter: { ...EMPTY_FILTER, folder_id: id },
    });
    await get().refreshLists();
  },

  selectTag: async (id) => {
    await get().closeNote();
    get().closeSource();
    set({ selectedTagId: id, selectedFolderId: null });
    await get().refreshLists();
  },

  toggleTree: () => set((s) => ({ treeOpen: !s.treeOpen })),
  toggleTaxonomyBar: () =>
    set((s) => {
      const next = !s.taxonomyBarOpen;
      saveTaxonomyBarOpen(next);
      return { taxonomyBarOpen: next };
    }),
  setHistoryOpen: (open) => set({ historyOpen: open }),

  openNote: async (id) => {
    const current = get().currentNote;
    if (current?.id === id) return;
    await get().closeNote();
    get().closeSource();
    const [note, tags, taxonomy] = await Promise.all([
      ipc.getNote(id),
      ipc.tagsForNote(id),
      ipc.getItemTaxonomy('note', id).catch(() => null),
    ]);
    saveGeneration += 1;
    set({
      currentNote: note,
      currentTags: tags,
      currentTaxonomy: note.folder_id === VAULT ? null : taxonomy,
      dirty: false,
      historyOpen: false,
      saveState: 'idle',
      saveError: null,
    });
    void ipc.setLastNote(note.id).catch(() => {});
  },

  openNoteAtPassage: async (id, text) => {
    await get().openNote(id);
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
    if (!editorFlush) return;
    try {
      await editorFlush();
    } catch {
      // A database busy for a moment is the usual cause: once more.
      await new Promise((r) => setTimeout(r, 300));
      if (editorFlush) await editorFlush();
    }
  },

  adoptNote: (note, sameText = false) => {
    const cur = get().currentNote;
    if (cur?.id !== note.id) return;
    const settled = intoEditor(note, cur);
    set((s) => ({ currentNote: note, dirty: !settled || (sameText && s.dirty) }));
  },

  closeNote: async (force = false) => {
    if (!force) {
      try {
        await get().flushEditor();
      } catch (e) {
        useToastStore
          .getState()
          .show(`This note could not be saved, so it stays open: ${String(e)}`, 'warn', {
            label: 'Close without saving',
            run: () => void get().closeNote(true),
          });
        throw e;
      }
    }
    const { currentNote, dirty } = get();
    if (currentNote && dirty) {
      await ipc.snapshotNote(currentNote.id).catch(() => {});
    }
    if (currentNote) {
      void ipc.maybeSortNote(currentNote.id).catch(() => {});
    }
    saveGeneration += 1;
    set({
      currentNote: null,
      currentTags: [],
      currentTaxonomy: null,
      dirty: false,
      historyOpen: false,
      saveState: 'idle',
      saveError: null,
    });
  },

  openSource: async (id) => {
    await get().closeNote();
    const [source, taxonomy] = await Promise.all([
      ipc.getSource(id),
      ipc.getItemTaxonomy('source', id).catch(() => null),
    ]);
    set({ currentSource: source, currentTaxonomy: taxonomy });
  },

  closeSource: () => set({ currentSource: null, currentTaxonomy: null }),

  editSource: async (id) => {
    const noteId = await ipc.convertSourceToNote(id);
    if (get().currentSource?.id === id) set({ currentSource: null, currentTaxonomy: null });
    await get().refreshLists();
    await get().openNote(noteId);
  },

  convertSources: async (ids) => {
    try {
      for (const id of ids) {
        await ipc.convertSourceToNote(id);
        if (get().currentSource?.id === id) set({ currentSource: null, currentTaxonomy: null });
      }
    } finally {
      await get().refreshLists();
    }
  },

  deleteSource: async (id) => {
    await ipc.deleteSource(id);
    if (get().currentSource?.id === id) set({ currentSource: null, currentTaxonomy: null });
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
      currentTaxonomy: null,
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
    const sender = editorBridge;
    const write = async (): Promise<Note> => {
      // The stored text this edit grew from: as the save before this one left it.
      const open = get().currentNote;
      let base: Note = open?.id === note.id ? open : note;
      let text: NoteText = { title, body_md: bodyMd };
      for (let attempt = 0; attempt < 5; attempt++) {
        const done = await ipc.saveNote(note.id, text.title, text.body_md, base);
        if (!done.changed) {
          if (get().currentNote?.id === note.id) {
            // What is on screen grew from the text sent — unless the editor
            // was opened anew meanwhile, from the text stored until now.
            const from = editorBridge === sender ? { title, body_md: bodyMd } : get().currentNote!;
            intoEditor(done.note, from);
            set({ currentNote: done.note, dirty: true });
          }
          return done.note;
        }
        // Someone else wrote to the note meanwhile: put the two together.
        const body = mergeText(base.body_md, text.body_md, done.note.body_md);
        if (body.conflict) await keepOther(note.id);
        text = {
          title: mergeTitle(base.title, text.title, done.note.title),
          body_md: body.text,
        };
        base = done.note;
      }
      throw new Error('the note keeps changing somewhere else');
    };
    const turn = saveQueue.then(write);
    saveQueue = turn.catch(() => {});
    try {
      await turn;
    } catch (e) {
      if (generation === saveGeneration && get().currentNote?.id === note.id) {
        set({ saveState: 'error', saveError: String(e) });
      }
      throw e;
    }
    if (generation !== saveGeneration || get().currentNote?.id !== note.id) return;
    set({ saveState: 'saved', saveError: null });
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
      currentTaxonomy: null,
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
        currentTaxonomy: null,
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
    if (get().currentNote?.id === id) {
      get().adoptNote(moved, true);
      set({
        currentTaxonomy: folderId === VAULT ? null : get().currentTaxonomy,
      });
    }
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

  refreshCurrentTaxonomy: async () => {
    const note = get().currentNote;
    if (note) {
      if (note.folder_id === VAULT) {
        set({ currentTaxonomy: null });
        return;
      }
      const tax = await ipc.getItemTaxonomy('note', note.id);
      if (get().currentNote?.id === note.id) set({ currentTaxonomy: tax });
      return;
    }
    const source = get().currentSource;
    if (source) {
      const tax = await ipc.getItemTaxonomy('source', source.id);
      if (get().currentSource?.id === source.id) set({ currentTaxonomy: tax });
    }
  },

  setCurrentTags: async (tagIds) => {
    const note = get().currentNote;
    if (!note) return;
    await ipc.setNoteTags(note.id, tagIds);
    await get().refreshCurrentTags();
    await get().refreshLists();
  },

  setItemGenre: async (kind, id, genreId, schemaType = null, mainEntityType = null) => {
    await ipc.setItemGenre(kind, id, genreId, schemaType, mainEntityType);
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
  },

  addItemSubject: async (kind, id, subjectId, isPrimary) => {
    await ipc.addItemSubject(kind, id, subjectId, isPrimary ?? null);
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
  },

  removeItemSubject: async (kind, id, subjectId) => {
    await ipc.removeItemSubject(kind, id, subjectId);
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
  },

  setPrimarySubject: async (kind, id, subjectId) => {
    await ipc.setPrimarySubject(kind, id, subjectId);
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
  },

  confirmItemTaxonomy: async (kind, id, subjectId = null) => {
    await ipc.confirmItemTaxonomy(kind, id, subjectId);
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
  },

  setNoteStyleSample: async (id, isSample) => {
    const updated = await ipc.setNoteStyleSample(id, isSample);
    get().adoptNote(updated, true);
  },

  createSubject: async (name, description = null) => {
    const created = await ipc.createSubject(name, description);
    await get().refreshLists();
    return (
      get().subjects.find((s) => s.id === created.id) ?? {
        ...created,
        aliases: [],
        item_count: 0,
      }
    );
  },

  renameSubject: async (id, name) => {
    await ipc.renameSubject(id, name);
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
  },

  updateSubjectDescription: async (id, description) => {
    await ipc.updateSubjectDescription(id, description);
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
  },

  deleteSubject: async (id) => {
    await ipc.deleteSubject(id);
    const { filter } = get();
    if (filter.subject_ids.includes(id)) {
      set({
        filter: { ...filter, subject_ids: filter.subject_ids.filter((s) => s !== id) },
      });
    }
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
  },

  mergeSubjects: async (sourceId, targetId) => {
    await ipc.mergeSubjects(sourceId, targetId);
    const { filter } = get();
    if (filter.subject_ids.includes(sourceId)) {
      const nextIds = Array.from(
        new Set(filter.subject_ids.map((s) => (s === sourceId ? targetId : s)))
      );
      set({ filter: { ...filter, subject_ids: nextIds } });
    }
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
  },

  createSmartView: async (name, filter) => {
    await ipc.createSmartView(name, filter);
    await get().refreshLists();
  },

  deleteSmartView: async (id) => {
    await ipc.deleteSmartView(id);
    await get().refreshLists();
  },

  resortItem: async (kind, id) => {
    const taxonomy = await ipc.resortItem(kind, id);
    const { currentNote, currentSource } = get();
    if (
      (kind === 'note' && currentNote?.id === id) ||
      (kind === 'source' && currentSource?.id === id)
    ) {
      set({ currentTaxonomy: taxonomy });
    }
    await get().refreshLists();
  },

  resortItems: async (items) => {
    const count = await ipc.resortItems(items);
    await Promise.all([get().refreshCurrentTaxonomy(), get().refreshLists()]);
    return count;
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
    const { selectedFolderId, filter } = get();
    if (selectedFolderId === id) {
      set({
        selectedFolderId: GENERAL,
        filter: { ...filter, folder_id: GENERAL },
      });
    }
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
