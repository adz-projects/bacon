import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { EditorView } from '@codemirror/view';
import { save } from '@tauri-apps/plugin-dialog';
import { ipc } from '@/lib/ipc';
import type { SourceNote, VisionResult } from '@/lib/types';
import { toByteOffset } from '@/lib/offsets';
import { locateThreadRange } from './editor/commentAnchors';
import SourceNotesPanel from './SourceNotesPanel';
import { useNotesStore, VAULT } from '@/stores/notesStore';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import MarkdownView from './MarkdownView';
import ItemTagsDialog from './ItemTagsDialog';

export default function SourceViewer() {
  const source = useNotesStore((s) => s.currentSource)!;
  const closeSource = useNotesStore((s) => s.closeSource);
  const deleteSource = useNotesStore((s) => s.deleteSource);
  const editSource = useNotesStore((s) => s.editSource);
  const moveCurrentSource = useNotesStore((s) => s.moveCurrentSource);
  const folders = useNotesStore((s) => s.folders);
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [editing, setEditing] = useState(false);
  const [tagging, setTagging] = useState(false);
  const tagTargets = useMemo(() => [{ kind: 'source' as const, id: source.id }], [source.id]);
  const [pageCap, setPageCap] = useState(10);
  const [visionBusy, setVisionBusy] = useState(false);
  const [vision, setVision] = useState<VisionResult | null>(null);
  // Pages (or a picture) still waiting to be read with vision.
  const [visionPending, setVisionPending] = useState(0);
  // A picture source's image, as a data: URL from Rust.
  const [picture, setPicture] = useState<string | null>(null);
  const isPicture = source.kind === 'image';
  // The user's notes on passages of the source, in a margin beside it.
  const [notes, setNotes] = useState<SourceNote[]>([]);
  const [notesOpen, setNotesOpen] = useState(false);
  const [activeNoteId, setActiveNoteId] = useState<string | null>(null);
  const [focusNoteId, setFocusNoteId] = useState<string | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  // The find bar docks at the bottom of the pane.
  const findDockRef = useRef<HTMLDivElement>(null);
  const [layoutTick, setLayoutTick] = useState(0);
  const layoutFrame = useRef<number | null>(null);
  const onLayoutChange = useCallback(() => {
    if (layoutFrame.current !== null) return;
    layoutFrame.current = requestAnimationFrame(() => {
      layoutFrame.current = null;
      setLayoutTick((n) => n + 1);
    });
  }, []);

  const reloadNotes = useCallback(() => {
    ipc
      .listSourceNotes(source.id)
      .then(setNotes)
      .catch(() => setNotes([]));
  }, [source.id]);

  useEffect(() => {
    setNotesOpen(false);
    setActiveNoteId(null);
    reloadNotes();
  }, [reloadNotes]);

  useEffect(() => {
    if (notes.length > 0) setNotesOpen(true);
  }, [notes.length]);

  // Where each note's passage is in the text as shown (re-found by its quote).
  const ranges = useMemo(
    () =>
      text === null
        ? []
        : notes.flatMap((n) => {
            const at = locateThreadRange(text, { ...n, status: 'open' });
            return at ? [{ id: n.id, ...at }] : [];
          }),
    [notes, text]
  );

  const addNote = async (sel: { from: number; to: number; text: string }) => {
    if (text === null) return;
    try {
      const created = await ipc.addSourceNote(
        source.id,
        toByteOffset(text, sel.from),
        toByteOffset(text, sel.to),
        sel.text,
        ''
      );
      setNotes((prev) => [...prev, created]);
      setNotesOpen(true);
      setActiveNoteId(created.id);
      setFocusNoteId(created.id);
    } catch (e) {
      setError(String(e));
    }
  };

  const focusNote = (id: string) => {
    setActiveNoteId(id);
    const at = ranges.find((r) => r.id === id);
    const view = viewRef.current;
    if (at && view) {
      view.dispatch({ effects: EditorView.scrollIntoView(at.from, { y: 'center' }) });
    }
  };

  const reloadText = () => {
    ipc
      .sourceText(source.id)
      .then(setText)
      .catch((e) => setError(String(e)));
  };

  const reloadPending = () => {
    if (source.kind !== 'pdf' && source.kind !== 'image') {
      setVisionPending(0);
      return;
    }
    ipc
      .sourceVisionPending(source.id)
      .then(setVisionPending)
      .catch(() => setVisionPending(0));
  };

  useEffect(() => {
    setText(null);
    setVision(null);
    setPicture(null);
    reloadText();
    reloadPending();
    if (source.kind === 'image') {
      ipc
        .sourceImage(source.id)
        .then(setPicture)
        .catch((e) => setError(String(e)));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source.id]);

  const exportText = async () => {
    const dest = await save({
      defaultPath: `${source.title || 'source'}.md`,
      filters: [{ name: 'Markdown', extensions: ['md'] }],
    });
    if (!dest) return;
    try {
      await ipc.exportSourceText(source.id, dest);
    } catch (e) {
      setError(String(e));
    }
  };

  const readVision = async () => {
    setVisionBusy(true);
    setError(null);
    setVision(null);
    try {
      const result = await ipc.readSourceVision(source.id, pageCap);
      setVision(result);
      reloadText();
      reloadPending();
    } catch (e) {
      setError(String(e));
    } finally {
      setVisionBusy(false);
    }
  };

  return (
    <div className="editor-view">
      <div className="note-header">
        <span className="note-title-input source-title" title={source.title}>
          {source.title}
        </span>
        <span className="badge">{source.kind}</span>
        {source.kind === 'pdf' && visionPending > 0 && (
          <>
            <label
              className="field-row"
              style={{ fontSize: '0.78rem', gap: '0.3rem' }}
              title="Each page read sends its image to your organizing model and costs tokens"
            >
              Pages per run
              <input
                type="number"
                min={1}
                max={50}
                value={pageCap}
                onChange={(e) => setPageCap(Number(e.target.value))}
                style={{ width: '3.5rem', padding: '0.2rem 0.3rem' }}
                aria-label="Pages to read with vision per run"
              />
            </label>
            <button
              className="icon-btn"
              onClick={() => void readVision()}
              disabled={visionBusy}
              title="Transcribe the scanned pages with your organizing model (it reads images)"
            >
              {visionBusy
                ? 'Reading…'
                : `Read ${visionPending} scanned page${visionPending === 1 ? '' : 's'} with vision`}
            </button>
          </>
        )}
        {isPicture && visionPending > 0 && (
          <button
            className="icon-btn"
            onClick={() => void readVision()}
            disabled={visionBusy}
            title="Transcribe the picture's text (or describe it) with your organizing model"
          >
            {visionBusy ? 'Reading…' : 'Read with vision'}
          </button>
        )}
        <select
          value={source.folder_id}
          onChange={(e) =>
            void moveCurrentSource(e.target.value).catch((err) => setError(String(err)))
          }
          aria-label="Move source to folder"
        >
          {folders
            .filter((f) => f.id !== VAULT)
            .map((f) => (
              <option key={f.id} value={f.id}>
                {f.name}
              </option>
            ))}
        </select>
        <button
          className="icon-btn"
          onClick={() => setTagging(true)}
          title="Tag this source without converting it"
        >
          Tags
        </button>
        <button
          className="icon-btn"
          onClick={() => setNotesOpen((o) => !o)}
          aria-expanded={notesOpen}
          title="Your notes on this source"
        >
          Notes{notes.length > 0 ? ` (${notes.length})` : ''}
        </button>
        <button
          className="icon-btn"
          onClick={() => setEditing(true)}
          title="Turn this into a note you can edit, in the same folder"
        >
          Edit
        </button>
        <button className="icon-btn" onClick={() => void exportText()}>
          Export text
        </button>
        <button className="icon-btn" onClick={() => setDeleting(true)}>
          Delete
        </button>
        <button className="icon-btn" onClick={closeSource} aria-label="Close source">
          ✕
        </button>
      </div>
      <div className="card-sub" style={{ padding: '0.4rem 1rem' }}>
        {source.origin} · imported {new Date(source.imported_at).toLocaleString()}
      </div>
      {vision && (
        <div className="banner banner-warn" role="status">
          <span>
            {isPicture
              ? vision.pages_read > 0
                ? 'Vision read the picture.'
                : 'Vision could not read the picture.'
              : `Vision read ${vision.pages_read} of ${vision.image_only_pages} page${vision.image_only_pages === 1 ? '' : 's'} without text${vision.pages_failed > 0 ? `; ${vision.pages_failed} failed` : ''}.${vision.remaining > 0 ? ` ${vision.remaining} still waiting: run it again to read more.` : ''}`}{' '}
            Vision-read passages are labelled in citations.
          </span>
        </div>
      )}
      {error && (
        <p className="form-error" style={{ padding: '0 1rem' }}>
          {error}
        </p>
      )}
      <div className="editor-scroll">
        {text === null ? (
          <div style={{ padding: '1.5rem', color: 'var(--text-muted)' }}>Loading…</div>
        ) : (
          <div className="editor-row">
            <div className="editor-column">
              {isPicture && picture && (
                <img className="source-picture" src={picture} alt={source.title} />
              )}
              <MarkdownView
                text={text}
                viewRef={viewRef}
                notes={ranges}
                activeNoteId={activeNoteId}
                onAddNote={(sel) => void addNote(sel)}
                onNoteClick={(id) => {
                  setNotesOpen(true);
                  setActiveNoteId(id);
                }}
                onLayoutChange={onLayoutChange}
                findDockRef={findDockRef}
              />
            </div>
            {notesOpen && (
              <SourceNotesPanel
                notes={notes}
                activeId={activeNoteId}
                focusId={focusNoteId}
                noteTop={(id) => {
                  const view = viewRef.current;
                  const at = ranges.find((r) => r.id === id);
                  if (!view || !at) return null;
                  return view.documentTop + view.lineBlockAt(at.from).top;
                }}
                layoutTick={layoutTick}
                onFocusNote={focusNote}
                onChanged={reloadNotes}
                onClose={() => setNotesOpen(false)}
              />
            )}
          </div>
        )}
      </div>
      <div className="editor-find-dock" ref={findDockRef} />
      {editing && (
        <ConfirmDialog
          title="Make this source editable?"
          message={`“${source.title}” becomes a note in the same folder, with its text as you see it here, ready to edit like any other note. Your notes on it are added at the end. It stops being a source: earlier citations to it no longer open, and it can't be read again with vision. The original file (${source.origin}) is not changed.`}
          confirmLabel="Make editable"
          onConfirm={() =>
            void editSource(source.id).catch((e) => {
              setEditing(false);
              setError(String(e));
            })
          }
          onClose={() => setEditing(false)}
        />
      )}
      {tagging && <ItemTagsDialog items={tagTargets} onClose={() => setTagging(false)} />}
      {deleting && (
        <ConfirmDialog
          title="Delete this source?"
          message="The source, its chunks and its kept original are deleted. This cannot be undone."
          confirmLabel="Delete source"
          danger
          onConfirm={() => void deleteSource(source.id)}
          onClose={() => setDeleting(false)}
        />
      )}
    </div>
  );
}
