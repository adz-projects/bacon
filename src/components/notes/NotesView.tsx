import {
  useCallback,
  useDeferredValue,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { extractHeadings, headingIndexAt, textStats, type BlockStyle } from '@/lib/markdown';
import { ipc } from '@/lib/ipc';
import { openingTitleLine } from '@/lib/autoTitle';
import { fromByteOffset, toByteOffset } from '@/lib/offsets';
import { resolveBindings } from '@/lib/hotkeys';
import { matchesShortcut, parseShortcut } from '@/lib/shortcut';
import { folderIdAtPhysicalPoint, useDndStore } from '@/lib/dnd';
import { summarizeImport } from '@/lib/importSummary';
import type { ThreadView, Version } from '@/lib/types';
import { useAskStore } from '@/stores/askStore';
import { useConfigStore } from '@/stores/configStore';
import {
  noteTyping,
  setEditorBridge,
  setEditorFlush,
  useNotesStore,
  GENERAL,
  VAULT,
} from '@/stores/notesStore';
import { usePartnerStore } from '@/stores/partnerStore';
import { useToastStore } from '@/stores/toastStore';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import Editor, { type EditorController } from './editor/Editor';
import { DRAFT_THREAD_ID } from './editor/commentAnchors';
import Toolbar from './editor/Toolbar';
import {
  CommentsIcon,
  DiffIcon,
  FolderIcon,
  HistoryIcon,
  NewNoteIcon,
  PartnerIcon,
} from './editor/icons';
import NoteMoreMenu from './NoteMoreMenu';
import { keepImage } from '@/lib/images';
import { NO_MARKS, type CiteContext, type LinkContext, type MarkState } from './editor/formatting';
import CiteDialog from './CiteDialog';
import LinkDialog from './LinkDialog';
import SectionJump from './SectionJump';
import HistoryView from './HistoryView';
import DiffBar from './DiffBar';
import TaxonomyBar from './TaxonomyBar';
import ThreadPanel, { type DraftComment, type PanelTab } from './ThreadPanel';
import FolderTree from './FolderTree';
import NoteList from './NoteList';
import DragGhost from './DragGhost';
import SourceViewer from './SourceViewer';
import ExportNoteDialog from './ExportNoteDialog';
import { folderPath } from '@/lib/folders';

const SAVE_DELAY_MS = 600;
/** Someone who never pauses is still saved this often. */
const SAVE_MAX_WAIT_MS = 5_000;
/** How long a failed save waits before trying again: longer each time. */
const SAVE_RETRY_MS = [2_000, 5_000, 15_000, 30_000];
const IDLE_SNAPSHOT_MS = 30_000;

export default function NotesView() {
  const currentNote = useNotesStore((s) => s.currentNote);
  const currentSource = useNotesStore((s) => s.currentSource);
  const treeOpen = useNotesStore((s) => s.treeOpen);
  const pendingVaultMove = useNotesStore((s) => s.pendingVaultMove);
  const confirmVaultMove = useNotesStore((s) => s.confirmVaultMove);
  const cancelVaultMove = useNotesStore((s) => s.cancelVaultMove);

  const fileHover = useDndStore((s) => s.fileHover);

  // Drag files (or whole folders) from the desktop onto a folder row (import
  // there) or anywhere else in the window (import into the folder being
  // viewed; on an open note, also reference the sources in the body). Tauri
  // hands us real paths and physical-pixel positions; `enter`/`over` drive the
  // hover highlight so the user can see where the drop will land.
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let disposed = false;

    const importDropped = async (paths: string[], x: number, y: number) => {
      const store = useNotesStore.getState();
      const note = store.currentNote;
      const hoveredFolder = folderIdAtPhysicalPoint(x, y);
      const targetFolder =
        hoveredFolder ??
        note?.folder_id ??
        store.currentSource?.folder_id ??
        store.selectedFolderId ??
        GENERAL;
      try {
        const results = await ipc.importFiles(targetFolder, paths);
        if (!hoveredFolder && note) {
          const links = results
            .filter((r) => r.status !== 'error' && r.source_id)
            .map((r) => `- [${r.title || 'Imported source'}](bacon-source:${r.source_id})`)
            .join('\n');
          if (links) {
            useNotesStore.setState({
              pendingInsert: { noteId: note.id, text: '\n' + links + '\n' },
            });
          }
        }
        await store.refreshLists();
        useDndStore.setState({ revealFolderId: targetFolder });
        const folderName =
          useNotesStore.getState().folders.find((f) => f.id === targetFolder)?.name ?? 'the folder';
        const summary = summarizeImport(results, folderName);
        if (summary) useToastStore.getState().show(summary.message, summary.kind);
      } catch (e) {
        useToastStore.getState().show(String(e), 'warn');
      }
    };

    getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === 'leave') {
          useDndStore.setState({ fileHover: null });
        } else if (payload.type === 'enter' || payload.type === 'over') {
          const folderId = folderIdAtPhysicalPoint(payload.position.x, payload.position.y);
          // `over` fires continuously; only publish a change.
          const current = useDndStore.getState().fileHover;
          if (!current || current.folderId !== folderId) {
            useDndStore.setState({ fileHover: { folderId } });
          }
        } else if (payload.type === 'drop') {
          useDndStore.setState({ fileHover: null });
          if (payload.paths.length > 0) {
            void importDropped(payload.paths, payload.position.x, payload.position.y);
          }
        }
      })
      .then((un) => {
        if (disposed) un();
        else unlisten = un;
      })
      // No native drop support (e.g. Android's webview): the Import dialog still works.
      .catch(() => {});
    return () => {
      disposed = true;
      useDndStore.setState({ fileHover: null });
      unlisten?.();
    };
  }, []);

  return (
    <div className="main">
      <aside
        className={treeOpen ? 'tree-panel' : 'tree-panel closed'}
        aria-label="Folders and tags"
      >
        <FolderTree />
      </aside>
      <div className={`content${fileHover && !fileHover.folderId ? ' file-drop-active' : ''}`}>
        {currentNote ? (
          <NoteEditorView key={currentNote.id} />
        ) : currentSource ? (
          <SourceViewer key={currentSource.id} />
        ) : (
          <NoteList />
        )}
      </div>
      <DragGhost />
      {pendingVaultMove && (
        <ConfirmDialog
          title={
            pendingVaultMove.ids.length > 1
              ? `Move ${pendingVaultMove.title} to the vault?`
              : `Move “${pendingVaultMove.title || 'Untitled'}” to the vault?`
          }
          message="From then on the assistant never reads it: it is taken out of search, and its comments and tags are removed. If the vault is encrypted, its version history is removed too."
          confirmLabel="Move to vault"
          onConfirm={() =>
            void confirmVaultMove().catch((e) => useToastStore.getState().show(String(e), 'warn'))
          }
          onClose={cancelVaultMove}
        />
      )}
    </div>
  );
}

function NoteEditorView() {
  const note = useNotesStore((s) => s.currentNote)!;
  const folders = useNotesStore((s) => s.folders);
  const historyOpen = useNotesStore((s) => s.historyOpen);
  const setHistoryOpen = useNotesStore((s) => s.setHistoryOpen);
  const taxonomyBarOpen = useNotesStore((s) => s.taxonomyBarOpen);
  const toggleTaxonomyBar = useNotesStore((s) => s.toggleTaxonomyBar);
  const saveCurrent = useNotesStore((s) => s.saveCurrent);
  const snapshotIfDirty = useNotesStore((s) => s.snapshotIfDirty);
  const moveCurrent = useNotesStore((s) => s.moveCurrent);
  const deleteCurrent = useNotesStore((s) => s.deleteCurrent);
  const setNoteStyleSample = useNotesStore((s) => s.setNoteStyleSample);
  const openSource = useNotesStore((s) => s.openSource);
  const createNote = useNotesStore((s) => s.createNote);
  const pendingInsert = useNotesStore((s) => s.pendingInsert);
  const pendingReveal = useNotesStore((s) => s.pendingReveal);

  const [title, setTitle] = useState(note.title);
  const [body, setBody] = useState(note.body_md);
  const [style, setStyle] = useState<BlockStyle>({ kind: 'body' });
  const ribbonTop = useConfigStore((c) => c.config?.ribbon_position) === 'top';
  const styleSheetNoteId = useConfigStore((c) => c.config?.style_sheet_note_id ?? null);
  const isStyleSheet = note.id === styleSheetNoteId;
  const [marks, setMarks] = useState<MarkState>(NO_MARKS);
  const [topPos, setTopPos] = useState(0);
  // The section-jump headings lag a render behind the text: extracting them
  // scans the whole note, and typing on a long note should not wait for it.
  const deferredBody = useDeferredValue(body);
  const headings = useMemo(() => extractHeadings(deferredBody), [deferredBody]);
  // Counted from the deferred body for the same reason.
  const stats = useMemo(() => textStats(deferredBody), [deferredBody]);
  const [linkContext, setLinkContext] = useState<LinkContext | null>(null);
  const [citeContext, setCiteContext] = useState<CiteContext | null>(null);
  const [exportOpen, setExportOpen] = useState(false);
  const [threadsOpen, setThreadsOpen] = useState(false);
  const [panelTab, setPanelTab] = useState<PanelTab>('comments');
  const [partnerFocusTick, setPartnerFocusTick] = useState(0);
  const [diffOpen, setDiffOpen] = useState(false);
  const [diffVersionId, setDiffVersionId] = useState<string | null>(null);
  const [diffVersion, setDiffVersion] = useState<Version | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [threads, setThreads] = useState<ThreadView[]>([]);
  const [activeThreadId, setActiveThreadId] = useState<string | null>(null);
  const [draftComment, setDraftComment] = useState<DraftComment | null>(null);
  const [editorSelection, setEditorSelection] = useState<{
    from: number;
    to: number;
    text: string;
  } | null>(null);
  // The selection is offered to Ask too ("ask about the selected text"),
  // never from the vault.
  useEffect(() => {
    const text = editorSelection?.text.trim() ? editorSelection.text : null;
    useAskStore
      .getState()
      .setSelection(text && note.folder_id !== VAULT ? { noteId: note.id, text } : null);
  }, [editorSelection, note.id, note.folder_id]);
  useEffect(() => () => useAskStore.getState().setSelection(null), []);
  const selectionStats = useMemo(
    () => (editorSelection?.text.trim() ? textStats(editorSelection.text) : null),
    [editorSelection]
  );
  const partnerBusy = usePartnerStore((s) => s.busy[note.id] ?? null);
  const autoDiff = usePartnerStore((s) => s.autoDiff);
  // Bumped (once per frame at most) whenever the note's lines move, so the
  // comment cards in the margin follow their passages.
  const [layoutTick, setLayoutTick] = useState(0);
  const layoutFrame = useRef<number | null>(null);
  const onLayoutChange = useCallback(() => {
    if (layoutFrame.current !== null) return;
    layoutFrame.current = requestAnimationFrame(() => {
      layoutFrame.current = null;
      setLayoutTick((n) => n + 1);
    });
  }, []);
  const lastSyncedAnchors = useRef('');
  const controllerRef = useRef<EditorController | null>(null);
  const titleRef = useRef<HTMLInputElement>(null);
  const viewRef = useRef<HTMLDivElement>(null);
  // The comment column's height, so the note scrolls far enough to show its
  // last card (the column sits beside the note's scroll area, not inside).
  const setMarginHeight = useCallback((height: number) => {
    viewRef.current?.style.setProperty('--margin-h', `${height}px`);
  }, []);
  const scrollRef = useRef<HTMLDivElement>(null);

  // The comment / partner pane keeps its content clear of a bottom ribbon
  // that floats over it (--ribbon-clear). Measured, because the ribbon's
  // height varies — and only while the ribbon actually reaches across into
  // the pane (it is centred on the note, so usually it doesn't).
  useLayoutEffect(() => {
    const view = viewRef.current;
    const scroll = scrollRef.current;
    if (!view || !scroll) return;
    const measure = () => {
      const scrollBox = scroll.getBoundingClientRect();
      const toolbar = view.querySelector<HTMLElement>('.toolbar:not(.toolbar-top)');
      const pane = view.querySelector<HTMLElement>('.thread-margin');
      let clear = 0;
      if (toolbar && pane) {
        const bar = toolbar.getBoundingClientRect();
        const side = pane.getBoundingClientRect();
        const overlaps = bar.right > side.left && bar.left < side.right;
        if (overlaps) clear = Math.max(0, scrollBox.bottom - bar.top + 8);
      }
      view.style.setProperty('--ribbon-clear', `${clear}px`);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scroll);
    const toolbar = view.querySelector<HTMLElement>('.toolbar');
    if (toolbar) observer.observe(toolbar);
    return () => observer.disconnect();
  }, [ribbonTop]);
  // The find and replace bar docks at the bottom of the pane (not under a
  // short note's last line); a bottom ribbon rides above it while it is open.
  const findDockRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const dock = findDockRef.current;
    const view = viewRef.current;
    if (!dock || !view) return;
    const measure = () => view.style.setProperty('--find-dock-h', `${dock.offsetHeight}px`);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(dock);
    return () => observer.disconnect();
  }, []);
  // What is on screen, ahead of the render that will show it: a save or a
  // change from outside must see the last keystroke.
  const latest = useRef({ title, body });
  const typed = useCallback((next: { title?: string; body?: string }) => {
    noteTyping();
    latest.current = { ...latest.current, ...next };
    if (next.title !== undefined) setTitle(next.title);
    if (next.body !== undefined) setBody(next.body);
  }, []);
  const onBodyChange = useCallback((text: string) => typed({ body: text }), [typed]);

  // Comment threads: highlighted in the text, listed in the panel.
  const refreshThreads = useCallback(async () => {
    try {
      setThreads(await ipc.listThreads(note.id));
    } catch {
      setThreads([]);
    }
  }, [note.id]);

  useEffect(() => {
    void refreshThreads();
  }, [refreshThreads]);

  // Resolving or deleting the last open comment closes the panel (opening it
  // with no comments, to read how to start one, does not) — but never while
  // the partner tab or a comment draft is in use.
  const openCount = threads.filter((t) => t.status !== 'resolved').length;
  const lastOpenCount = useRef(openCount);
  useEffect(() => {
    if (
      lastOpenCount.current > 0 &&
      openCount === 0 &&
      panelTab === 'comments' &&
      draftComment === null
    ) {
      setThreadsOpen(false);
    }
    lastOpenCount.current = openCount;
  }, [openCount, panelTab, draftComment]);

  // Auto-open inline Diff mode when Partner revises a note that already had text.
  useEffect(() => {
    if (!autoDiff || autoDiff.noteId !== note.id) return;
    const versionId = usePartnerStore.getState().consumeAutoDiff(note.id);
    if (versionId) {
      setDiffVersionId(versionId);
      setDiffOpen(true);
    }
  }, [autoDiff, note.id]);

  const toggleDiff = useCallback(() => {
    setDiffOpen((open) => {
      if (open) {
        setDiffVersionId(null);
        setDiffVersion(null);
      }
      return !open;
    });
  }, []);

  // The partner and diff shortcuts work anywhere in the note, including while
  // editing. Rebindable in Settings → Hotkeys.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      // Keys typed in the docked Ask panel are its own.
      if (document.querySelector('.ask-panel')?.contains(document.activeElement)) return;
      const bindings = resolveBindings(useConfigStore.getState().config);
      const partner = parseShortcut(bindings.partner);
      if (partner && matchesShortcut(e, partner)) {
        e.preventDefault();
        if (note.folder_id === VAULT) {
          useToastStore
            .getState()
            .show(
              'Notes in the vault are never shared with the assistant, so they have no partner.'
            );
          return;
        }
        setPanelTab('partner');
        setThreadsOpen(true);
        setPartnerFocusTick((n) => n + 1);
        return;
      }
      const diff = parseShortcut(bindings.diff);
      if (diff && matchesShortcut(e, diff)) {
        e.preventDefault();
        toggleDiff();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [note.id, note.folder_id, toggleDiff]);

  // A resolved or deleted comment no longer has a highlight to focus.
  useEffect(() => {
    if (
      activeThreadId &&
      !threads.some((t) => t.id === activeThreadId && t.status !== 'resolved')
    ) {
      setActiveThreadId(null);
    }
  }, [threads, activeThreadId]);

  // Persist where each comment now sits, so it sticks to its text across
  // edits and restarts. The editor maps the highlights through every keystroke;
  // this stores the result once the body is saved.
  const syncAnchors = useCallback(async () => {
    const anchors = controllerRef.current?.getAnchors() ?? [];
    if (anchors.length === 0) return;
    const key = JSON.stringify(anchors);
    if (key === lastSyncedAnchors.current) return;
    lastSyncedAnchors.current = key;
    try {
      await ipc.syncThreadAnchors(note.id, anchors);
      // A comment whose text was deleted is now detached: refresh the list.
      if (anchors.some((a) => a.end <= a.start)) await refreshThreads();
    } catch {
      lastSyncedAnchors.current = '';
    }
  }, [note.id, refreshThreads]);

  // Save the note and its comment positions now, so a comment sent to the model
  // is read against the note exactly as it is on screen.
  const flushNote = useCallback(async () => {
    await saveCurrent(latest.current.title, latest.current.body);
    await syncAnchors();
  }, [saveCurrent, syncAnchors]);

  // Leaving the note (or rewriting it from outside) saves what is on screen
  // first: the debounced save below may not have run yet.
  useEffect(() => {
    const flush = async () => {
      const stored = useNotesStore.getState().currentNote;
      if (stored?.id !== note.id) return;
      const { title: t, body: b } = latest.current;
      if (t !== stored.title || b !== stored.body_md) await saveCurrent(t, b);
      await syncAnchors();
    };
    setEditorFlush(flush);
    // Leaving for another window may be the last Bacon hears of this one.
    const onBlur = () => void flush().catch(() => {});
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('blur', onBlur);
      setEditorFlush(null);
      // Going to Search or Settings takes the editor away with the note still
      // open: the last words typed go in first.
      void flush().catch(() => {});
    };
  }, [note.id, saveCurrent, syncAnchors]);

  // Text that reaches the note from outside goes into the editor in place.
  useEffect(() => {
    setEditorBridge({
      noteId: note.id,
      read: () => ({ title: latest.current.title, body_md: latest.current.body }),
      apply: (text) => {
        latest.current = { title: text.title, body: text.body_md };
        setTitle(text.title);
        setBody(text.body_md);
        controllerRef.current?.replaceBody(text.body_md);
      },
    });
    return () => setEditorBridge(null);
  }, [note.id]);

  // When the oldest unsaved keystroke happened (null: all saved).
  const unsavedSince = useRef<number | null>(null);
  useEffect(() => {
    if (title === note.title && body === note.body_md) {
      unsavedSince.current = null;
      return;
    }
    unsavedSince.current ??= Date.now();
    const waited = Date.now() - unsavedSince.current;
    const delay = Math.max(0, Math.min(SAVE_DELAY_MS, SAVE_MAX_WAIT_MS - waited));
    const timer = setTimeout(() => {
      unsavedSince.current = null;
      void (async () => {
        // Nothing typed since the last save: no write, no "Saved" flash.
        const stored = useNotesStore.getState().currentNote;
        if (stored?.id !== note.id) return;
        const { title: t, body: b } = latest.current;
        if (t === stored.title && b === stored.body_md) return;
        // A failed save is recorded in the store (the title bar shows it);
        // anchors only sync once the body they belong to is saved.
        try {
          await saveCurrent(t, b);
          await syncAnchors();
        } catch {
          // Recorded on saveState.
        }
      })();
    }, delay);
    return () => clearTimeout(timer);
  }, [title, body, note.title, note.body_md, saveCurrent, syncAnchors, note.id]);

  // A save that failed is tried again by itself until it goes through.
  const saveState = useNotesStore((s) => s.saveState);
  const retries = useRef(0);
  useEffect(() => {
    if (saveState === 'saved') retries.current = 0;
    if (saveState !== 'error') return;
    const wait = SAVE_RETRY_MS[Math.min(retries.current, SAVE_RETRY_MS.length - 1)];
    retries.current += 1;
    const timer = setTimeout(() => {
      const stored = useNotesStore.getState().currentNote;
      if (stored?.id !== note.id) return;
      void saveCurrent(latest.current.title, latest.current.body)
        .then(syncAnchors)
        .catch(() => {});
    }, wait);
    return () => clearTimeout(timer);
  }, [saveState, saveCurrent, syncAnchors, note.id]);

  useEffect(() => {
    const timer = setTimeout(() => {
      void (async () => {
        await snapshotIfDirty();
        // Filing runs on close/idle, never while editing (rule 6). It files the
        // note on its own; nobody is asked.
        await ipc.maybeFileNote(note.id).catch(() => {});
        // Filing also tags the note: show its tags as they now are.
        await useNotesStore
          .getState()
          .refreshCurrentTags()
          .catch(() => {});
      })();
    }, IDLE_SNAPSHOT_MS);
    return () => clearTimeout(timer);
  }, [title, body, snapshotIfDirty, note.id]);

  // An untitled note that opens with a heading or a bold line takes it as its
  // title once the writer moves past it (a long one is shortened by the
  // model). Asked once per opening; a title the user typed always stands.
  const titleAsked = useRef(false);
  useEffect(() => {
    if (titleAsked.current || title.trim() !== '') return;
    const opening = openingTitleLine(body);
    if (!opening?.complete) return;
    titleAsked.current = true;
    void ipc
      .suggestTitle(note.id, opening.line)
      .then((suggested) => {
        if (latest.current.title.trim() === '' && suggested.trim()) {
          typed({ title: suggested.trim() });
        }
      })
      .catch(() => {
        titleAsked.current = false;
      });
  }, [title, body, note.id, typed]);

  // Reopen a note where the user left off: at the start of the section they
  // were reading (or the exact place, in a note without headings). Not when
  // the note was opened to show a citation — that scrolls to the cited text.
  useEffect(() => {
    let cancelled = false;
    void ipc
      .getNotePosition(note.id)
      .then((byte) => {
        if (cancelled || byte === null || byte <= 0) return;
        if (useNotesStore.getState().pendingReveal?.noteId === note.id) return;
        const text = latest.current.body;
        const pos = fromByteOffset(text, byte);
        const hs = extractHeadings(text);
        const index = headingIndexAt(hs, pos);
        const target = hs.length === 0 ? pos : index >= 0 ? hs[index].from : 0;
        if (target > 0) requestAnimationFrame(() => controllerRef.current?.scrollToPos(target));
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [note.id]);

  // A freshly created note opens with the caret in its title, ready to name.
  useEffect(() => {
    if (useNotesStore.getState().pendingTitleFocus === note.id) {
      useNotesStore.setState({ pendingTitleFocus: null });
      titleRef.current?.focus();
    }
  }, [note.id]);

  // Remember where the user is reading, a moment after the scrolling stops.
  const restoredTop = useRef(true);
  useEffect(() => {
    if (restoredTop.current) {
      restoredTop.current = false;
      return;
    }
    const timer = setTimeout(() => {
      const text = latest.current.body;
      void ipc
        .setNotePosition(note.id, toByteOffset(text, Math.min(topPos, text.length)))
        .catch(() => {});
    }, 800);
    return () => clearTimeout(timer);
  }, [topPos, note.id]);

  // The text changed from outside (a restore, an accepted suggestion): the
  // comments were re-found by the backend, so reload them.
  useEffect(() => {
    if (!useNotesStore.getState().dirty) {
      lastSyncedAnchors.current = '';
      void refreshThreads();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [note.title, note.body_md]);

  // A citation into this note: on mount, or while it is already open.
  useEffect(() => {
    if (pendingReveal && pendingReveal.noteId === note.id) {
      const reveal = useNotesStore.getState().consumeReveal();
      if (reveal) {
        // Wait a frame so the editor view exists before scrolling.
        requestAnimationFrame(() => controllerRef.current?.revealText(reveal.text));
      }
    }
  }, [pendingReveal, note.id]);

  // A file dropped onto this note imports a source and hands us a reference
  // to insert at the cursor once the editor is ready.
  useEffect(() => {
    if (pendingInsert && pendingInsert.noteId === note.id) {
      const insert = useNotesStore.getState().consumeInsert();
      if (insert) {
        requestAnimationFrame(() => controllerRef.current?.insertText(insert.text));
      }
    }
  }, [pendingInsert, note.id]);

  // The link box starts from whatever is selected (or the link the cursor is in).
  const requestLink = () => {
    const controller = controllerRef.current;
    if (controller) setLinkContext(controller.getLinkContext());
  };

  // Cite: the selection looks like a DOI, ISBN or author-and-title; look it up.
  const requestCite = () => {
    const ctx = controllerRef.current?.getCiteContext();
    if (ctx) setCiteContext(ctx);
  };

  // A new note from inside this one: this note is saved and closed, the new
  // one opens in the same folder, carrying the selected text if there is any.
  const startNewNote = async () => {
    const carried = controllerRef.current?.getSelection()?.text ?? '';
    const folder = note.folder_id === GENERAL ? null : note.folder_id;
    try {
      await createNote(folder, carried);
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const startComment = () => {
    if (note.folder_id === VAULT) {
      useToastStore
        .getState()
        .show('Notes in the vault are never shared with the assistant, so they have no comments.');
      return;
    }
    const selection = controllerRef.current?.getSelection();
    if (!selection) {
      useToastStore.getState().show('Select some text in the note first.');
      return;
    }
    setDraftComment({ start: selection.from, end: selection.to, quote: selection.text });
    setActiveThreadId(DRAFT_THREAD_ID);
    setPanelTab('comments');
    setThreadsOpen(true);
  };

  const submitDraft = async (
    message: string,
    mode: 'ask' | 'note'
  ): Promise<{ failedThreadId: string; error: string } | void> => {
    if (!draftComment) return;
    const anchor = controllerRef.current?.getDraftAnchor() ?? draftComment;
    const created = await ipc.createThread(
      note.id,
      anchor.start,
      anchor.end,
      anchor.quote,
      mode === 'note' ? message : null
    );
    setDraftComment(null);
    await refreshThreads();
    setActiveThreadId(created.id);
    if (mode === 'ask') {
      try {
        await flushNote();
        await ipc.sendComment(created.id, message);
      } catch (e) {
        return { failedThreadId: created.id, error: String(e) };
      }
    }
  };

  const cancelDraft = () => {
    setDraftComment(null);
    setActiveThreadId((cur) => (cur === DRAFT_THREAD_ID ? null : cur));
  };

  return (
    <div
      ref={viewRef}
      className={`editor-view${ribbonTop ? ' ribbon-top' : ''}${threadsOpen && note.folder_id !== VAULT ? ' comments-open' : ''}`}
    >
      <div className="note-header">
        <input
          ref={titleRef}
          className="note-title-input"
          value={title}
          onChange={(e) => typed({ title: e.target.value })}
          placeholder="Untitled"
          aria-label="Note title"
        />
        {note.folder_id === VAULT ? (
          <span
            className="header-btn header-folder"
            title={`Folder: ${folderPath(folders, note.folder_id)}`}
          >
            <FolderIcon />
            <select
              value={note.folder_id}
              onChange={(e) =>
                void moveCurrent(e.target.value).catch((err) =>
                  useToastStore.getState().show(String(err), 'warn')
                )
              }
              aria-label={`Folder: ${folderPath(folders, note.folder_id)}. Move note to folder`}
            >
              {folders.map((f) => (
                <option key={f.id} value={f.id}>
                  {f.name}
                </option>
              ))}
            </select>
          </span>
        ) : isStyleSheet ? (
          <button
            type="button"
            className="header-btn"
            disabled
            title="Folder: General — the style sheet stays in General"
            aria-label="Folder: General (style sheet is locked in General)"
          >
            <FolderIcon />
          </button>
        ) : (
          <button
            type="button"
            className={`header-btn${taxonomyBarOpen ? ' active' : ''}`}
            onClick={toggleTaxonomyBar}
            aria-expanded={taxonomyBarOpen}
            aria-label={taxonomyBarOpen ? 'Hide filing bar' : 'Show filing bar'}
            title={`Filing (Genre, Subjects, Folder: ${folderPath(folders, note.folder_id)})`}
          >
            <FolderIcon />
          </button>
        )}
        <span className="header-sep" aria-hidden="true" />
        <button
          className="header-btn"
          onClick={() => void startNewNote()}
          title="Start a new note (selected text is copied into it)"
        >
          <NewNoteIcon />
          New
        </button>
        {note.folder_id !== VAULT && (
          <>
            <button
              className={`header-btn${threadsOpen && panelTab === 'comments' ? ' active' : ''}`}
              onClick={() => {
                if (threadsOpen && panelTab === 'comments') setThreadsOpen(false);
                else {
                  setPanelTab('comments');
                  setThreadsOpen(true);
                }
              }}
              aria-expanded={threadsOpen && panelTab === 'comments'}
              title="Show the margin comments on this note"
            >
              <CommentsIcon />
              Comments
              {openCount > 0 && <span className="header-count">{openCount}</span>}
            </button>
            <button
              className={`header-btn${threadsOpen && panelTab === 'partner' ? ' active' : ''}`}
              onClick={() => {
                if (threadsOpen && panelTab === 'partner') setThreadsOpen(false);
                else {
                  setPanelTab('partner');
                  setThreadsOpen(true);
                  setPartnerFocusTick((n) => n + 1);
                }
              }}
              aria-expanded={threadsOpen && panelTab === 'partner'}
              title="Open the writing partner and critique for this note"
            >
              <PartnerIcon />
              Partner
              {partnerBusy && <span className="header-dot" aria-label="Partner is working" />}
            </button>
          </>
        )}
        <button
          className={`header-btn${historyOpen ? ' active' : ''}`}
          onClick={() => setHistoryOpen(!historyOpen)}
          aria-expanded={historyOpen}
          title="Earlier versions of this note"
        >
          <HistoryIcon />
          History
        </button>
        <button
          className={`header-btn${diffOpen ? ' active' : ''}`}
          onClick={toggleDiff}
          aria-pressed={diffOpen}
          title="Compare this note to a previous revision"
        >
          <DiffIcon />
          Diff
        </button>
        <NoteMoreMenu
          onExport={() => setExportOpen(true)}
          onDelete={() => setDeleting(true)}
          isStyleSample={note.is_style_sample}
          onToggleStyleSample={
            note.folder_id !== VAULT && !isStyleSheet
              ? () =>
                  void setNoteStyleSample(note.id, !note.is_style_sample).catch((err) =>
                    useToastStore.getState().show(String(err), 'warn')
                  )
              : undefined
          }
        />
      </div>
      {note.folder_id !== VAULT && !isStyleSheet && taxonomyBarOpen && (
        <TaxonomyBar
          kind="note"
          id={note.id}
          folderId={note.folder_id}
          allowVault
          onMoveFolder={(targetId) => moveCurrent(targetId)}
        />
      )}
      {diffOpen && (
        <DiffBar
          noteId={note.id}
          encrypted={note.encrypted}
          currentTitle={title}
          currentBody={body}
          requestedVersionId={diffVersionId}
          refreshKey={note.updated_at}
          onVersionLoaded={setDiffVersion}
          onClose={toggleDiff}
        />
      )}
      <div className="editor-body">
        <div className="editor-scroll" ref={scrollRef}>
          <div className="editor-row">
            <div className="editor-column">
              <Editor
                noteId={note.id}
                body={body}
                controllerRef={controllerRef}
                onBodyChange={onBodyChange}
                onStyleChange={setStyle}
                onMarksChange={setMarks}
                onViewportTop={setTopPos}
                onComment={() => startComment()}
                canComment={note.folder_id !== VAULT}
                onRequestLink={requestLink}
                onRequestCite={requestCite}
                onKeepImage={(picture) => keepImage(note.id, picture)}
                onPasteProblem={(message) => useToastStore.getState().show(message)}
                onOpenSource={(id) => void openSource(id)}
                threads={threads}
                activeThreadId={activeThreadId}
                onThreadClick={(id) => {
                  setActiveThreadId(id);
                  setPanelTab('comments');
                  setThreadsOpen(true);
                }}
                draftComment={draftComment}
                onSelectionChange={setEditorSelection}
                diffAgainst={diffOpen ? (diffVersion?.body_md ?? null) : null}
                onLayoutChange={onLayoutChange}
                findDockRef={findDockRef}
              />
            </div>
          </div>
        </div>
        {threadsOpen && note.folder_id !== VAULT && (
          <ThreadPanel
            noteId={note.id}
            noteBody={body}
            partnerFocusTick={partnerFocusTick}
            tab={panelTab}
            onTabChange={setPanelTab}
            threads={threads}
            activeThreadId={activeThreadId}
            draftComment={draftComment}
            onSubmitDraft={submitDraft}
            onCancelDraft={cancelDraft}
            onFocusThread={(id) => {
              setActiveThreadId(id);
              controllerRef.current?.revealThread(id);
            }}
            onChanged={refreshThreads}
            onBeforeSend={flushNote}
            onClose={() => {
              cancelDraft();
              setThreadsOpen(false);
            }}
            threadTop={(id) => controllerRef.current?.threadTop(id) ?? null}
            layoutTick={layoutTick}
            noteScrollRef={scrollRef}
            onMarginHeight={setMarginHeight}
            editorSelection={editorSelection}
            onShowDiff={(versionId) => {
              if (versionId) setDiffVersionId(versionId);
              setDiffOpen(true);
            }}
            diffOpen={diffOpen}
            onHideDiff={() => {
              if (diffOpen) toggleDiff();
            }}
            onRevealQuote={(quote) => {
              controllerRef.current?.revealText(quote);
            }}
            onSlotInserted={(hintByteOffset, insertedText) => {
              controllerRef.current?.selectHumanSlot(hintByteOffset, insertedText);
            }}
          />
        )}
      </div>
      <div className="editor-find-dock" ref={findDockRef} />
      <SectionJump
        headings={headings}
        activeIndex={headingIndexAt(headings, topPos)}
        onJump={(h) => controllerRef.current?.jumpTo(h.from)}
      />
      <Toolbar
        controllerRef={controllerRef}
        style={style}
        marks={marks}
        onFocusTitle={() => titleRef.current?.focus()}
        onComment={() => startComment()}
        canComment={note.folder_id !== VAULT}
        onLink={requestLink}
        stats={stats}
        selectionStats={selectionStats}
      />
      {citeContext && (
        <CiteDialog
          context={citeContext}
          onReplace={(entry) =>
            controllerRef.current?.replaceRange(citeContext.from, citeContext.to, entry)
          }
          onInsertBelow={(entry) => controllerRef.current?.insertBelow(citeContext.lineEnd, entry)}
          onClose={() => setCiteContext(null)}
        />
      )}
      {linkContext && (
        <LinkDialog
          context={linkContext}
          onApply={(url, text) => controllerRef.current?.applyLink(linkContext, url, text)}
          onRemove={() => controllerRef.current?.removeLink(linkContext)}
          onClose={() => setLinkContext(null)}
        />
      )}
      {historyOpen && (
        <HistoryView
          onShowDiff={(versionId) => {
            setDiffVersionId(versionId);
            setDiffOpen(true);
            setHistoryOpen(false);
          }}
        />
      )}
      {exportOpen && <ExportNoteDialog onClose={() => setExportOpen(false)} />}
      {deleting && (
        <ConfirmDialog
          title="Delete this note?"
          message="The note and its version history are deleted. This cannot be undone."
          confirmLabel="Delete note"
          danger
          onConfirm={() => void deleteCurrent()}
          onClose={() => setDeleting(false)}
        />
      )}
    </div>
  );
}
