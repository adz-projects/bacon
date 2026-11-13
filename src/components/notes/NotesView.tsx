import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { extractHeadings, headingIndexAt, wordCount, type BlockStyle } from '@/lib/markdown';
import { ipc, onFilingChanged } from '@/lib/ipc';
import { folderIdAtPhysicalPoint, useDndStore } from '@/lib/dnd';
import { summarizeImport } from '@/lib/importSummary';
import type { FilingSuggestion, ThreadView } from '@/lib/types';
import { useNotesStore, TO_BE_FILED } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import Editor, { type EditorController } from './editor/Editor';
import Toolbar from './editor/Toolbar';
import { NO_MARKS, type CiteContext, type LinkContext, type MarkState } from './editor/formatting';
import CiteDialog from './CiteDialog';
import LinkDialog from './LinkDialog';
import SectionJump from './SectionJump';
import HistoryView from './HistoryView';
import TagsEditor from './TagsEditor';
import ThreadPanel from './ThreadPanel';
import FolderTree from './FolderTree';
import NoteList from './NoteList';
import DragGhost from './DragGhost';
import SourceViewer from './SourceViewer';
import ExportNoteDialog from './ExportNoteDialog';

const SAVE_DELAY_MS = 600;
const IDLE_SNAPSHOT_MS = 30_000;

export default function NotesView() {
  const currentNote = useNotesStore((s) => s.currentNote);
  const currentSource = useNotesStore((s) => s.currentSource);
  const treeOpen = useNotesStore((s) => s.treeOpen);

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
        TO_BE_FILED;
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
    </div>
  );
}

function NoteEditorView() {
  const note = useNotesStore((s) => s.currentNote)!;
  const folders = useNotesStore((s) => s.folders);
  const currentTags = useNotesStore((s) => s.currentTags);
  const historyOpen = useNotesStore((s) => s.historyOpen);
  const setHistoryOpen = useNotesStore((s) => s.setHistoryOpen);
  const saveCurrent = useNotesStore((s) => s.saveCurrent);
  const snapshotIfDirty = useNotesStore((s) => s.snapshotIfDirty);
  const moveCurrent = useNotesStore((s) => s.moveCurrent);
  const deleteCurrent = useNotesStore((s) => s.deleteCurrent);
  const openSource = useNotesStore((s) => s.openSource);
  const pendingInsert = useNotesStore((s) => s.pendingInsert);

  const [title, setTitle] = useState(note.title);
  const [body, setBody] = useState(note.body_md);
  const [style, setStyle] = useState<BlockStyle>({ kind: 'body' });
  const [marks, setMarks] = useState<MarkState>(NO_MARKS);
  const [topPos, setTopPos] = useState(0);
  const headings = useMemo(() => extractHeadings(body), [body]);
  const [linkContext, setLinkContext] = useState<LinkContext | null>(null);
  const [citeContext, setCiteContext] = useState<CiteContext | null>(null);
  const [tagsOpen, setTagsOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [threadsOpen, setThreadsOpen] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [filingSuggestions, setFilingSuggestions] = useState<FilingSuggestion[]>([]);
  const [threads, setThreads] = useState<ThreadView[]>([]);
  const [activeThreadId, setActiveThreadId] = useState<string | null>(null);
  const lastSyncedAnchors = useRef('');
  const controllerRef = useRef<EditorController | null>(null);
  const titleRef = useRef<HTMLInputElement>(null);
  const latest = useRef({ title, body });
  latest.current = { title, body };

  const refreshFilingSuggestions = useCallback(async () => {
    try {
      setFilingSuggestions(await ipc.listFilingSuggestions(note.id));
    } catch {
      setFilingSuggestions([]);
    }
  }, [note.id]);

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

  useEffect(() => {
    void refreshFilingSuggestions();
    const un = onFilingChanged(() => void refreshFilingSuggestions());
    return () => {
      void un.then((f) => f());
    };
  }, [refreshFilingSuggestions]);

  useEffect(() => {
    const timer = setTimeout(() => {
      void (async () => {
        await saveCurrent(latest.current.title, latest.current.body);
        await syncAnchors();
      })();
    }, SAVE_DELAY_MS);
    return () => clearTimeout(timer);
  }, [title, body, saveCurrent, syncAnchors]);

  useEffect(() => {
    const timer = setTimeout(() => {
      void (async () => {
        await snapshotIfDirty();
        // Filing runs on close/idle, never while editing (rule 6).
        await ipc.maybeFileNote(note.id).catch(() => {});
        await refreshFilingSuggestions();
      })();
    }, IDLE_SNAPSHOT_MS);
    return () => clearTimeout(timer);
  }, [title, body, snapshotIfDirty, note.id, refreshFilingSuggestions]);

  useEffect(() => {
    if (!useNotesStore.getState().dirty) {
      setTitle(note.title);
      setBody(note.body_md);
      // The text changed from outside (a restore, an accepted suggestion):
      // the comments were re-found by the backend, so reload them.
      lastSyncedAnchors.current = '';
      void refreshThreads();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [note.title, note.body_md]);

  useEffect(() => {
    const reveal = useNotesStore.getState().consumeReveal();
    if (reveal && reveal.noteId === note.id) {
      // Wait a frame so the editor view exists before scrolling.
      requestAnimationFrame(() => controllerRef.current?.revealText(reveal.text));
    }
  }, [note.id]);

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

  const startComment = async () => {
    const selection = controllerRef.current?.getSelection();
    if (!selection) {
      useToastStore.getState().show('Select some text in the note first.');
      return;
    }
    try {
      const created = await ipc.createThread(note.id, selection.from, selection.to, selection.text);
      await refreshThreads();
      setActiveThreadId(created.id);
      setThreadsOpen(true);
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const approveFiling = async (id: string) => {
    try {
      await ipc.approveFilingSuggestion(id);
      const fresh = await ipc.getNote(note.id);
      useNotesStore.setState({ currentNote: fresh });
      await useNotesStore.getState().refreshLists();
      await refreshFilingSuggestions();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const dismissFiling = async (id: string) => {
    try {
      await ipc.dismissFilingSuggestion(id);
      await refreshFilingSuggestions();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  return (
    <div className="editor-view">
      <div className="note-header">
        <input
          ref={titleRef}
          className="note-title-input"
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          placeholder="Untitled"
          aria-label="Note title"
        />
        {currentTags.map((tag) => (
          <span key={tag.id} className="tag-chip">
            {tag.name}
          </span>
        ))}
        <button className="icon-btn" onClick={() => setTagsOpen(true)}>
          Tags
        </button>
        <select
          value={note.folder_id}
          onChange={(e) => void moveCurrent(e.target.value)}
          aria-label="Move note to folder"
        >
          {folders.map((f) => (
            <option key={f.id} value={f.id}>
              {f.name}
            </option>
          ))}
        </select>
        <button
          className="icon-btn"
          onClick={() => setHistoryOpen(!historyOpen)}
          aria-expanded={historyOpen}
        >
          History
        </button>
        <button className="icon-btn" onClick={() => setExportOpen(true)}>
          Export
        </button>
        <button className="icon-btn" onClick={() => setDeleting(true)} aria-label="Delete note">
          Delete
        </button>
      </div>
      {filingSuggestions.map((s) => (
        <div className="banner banner-warn" key={s.id} role="status">
          <span>
            {s.kind === 'new_folder'
              ? `Auto-filing suggests a new folder “${s.payload.name}” for this note.`
              : `Auto-filing suggests moving this note to “${s.payload.folder_name}” (confidence ${(
                  (s.payload.confidence ?? 0) * 100
                ).toFixed(0)}%).`}
          </span>
          <button onClick={() => void approveFiling(s.id)}>Approve</button>
          <button onClick={() => void dismissFiling(s.id)}>Dismiss</button>
        </div>
      ))}
      <div className="editor-scroll">
        <Editor
          noteId={note.id}
          body={body}
          controllerRef={controllerRef}
          onBodyChange={setBody}
          onStyleChange={setStyle}
          onMarksChange={setMarks}
          onViewportTop={setTopPos}
          onComment={() => void startComment()}
          onRequestLink={requestLink}
          onRequestCite={requestCite}
          onOpenSource={(id) => void openSource(id)}
          threads={threads}
          activeThreadId={activeThreadId}
          onThreadClick={(id) => {
            setActiveThreadId(id);
            setThreadsOpen(true);
          }}
        />
      </div>
      <SectionJump
        headings={headings}
        activeIndex={headingIndexAt(headings, topPos)}
        onJump={(h) => controllerRef.current?.jumpTo(h.from)}
      />
      <Toolbar
        controllerRef={controllerRef}
        style={style}
        marks={marks}
        words={wordCount(body)}
        onFocusTitle={() => titleRef.current?.focus()}
        onComment={() => void startComment()}
        onLink={requestLink}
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
      {threadsOpen && (
        <ThreadPanel
          threads={threads}
          activeThreadId={activeThreadId}
          onFocusThread={(id) => {
            setActiveThreadId(id);
            controllerRef.current?.revealThread(id);
          }}
          onChanged={refreshThreads}
          onBeforeSend={flushNote}
          onClose={() => setThreadsOpen(false)}
        />
      )}
      {historyOpen && <HistoryView />}
      {tagsOpen && <TagsEditor onClose={() => setTagsOpen(false)} />}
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
