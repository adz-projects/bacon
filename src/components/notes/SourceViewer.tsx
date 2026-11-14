import { useEffect, useState } from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import { ipc } from '@/lib/ipc';
import type { VisionResult } from '@/lib/types';
import { useNotesStore, VAULT } from '@/stores/notesStore';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import MarkdownView from './MarkdownView';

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
  const [pageCap, setPageCap] = useState(10);
  const [visionBusy, setVisionBusy] = useState(false);
  const [vision, setVision] = useState<VisionResult | null>(null);

  const reloadText = () => {
    ipc
      .sourceText(source.id)
      .then(setText)
      .catch((e) => setError(String(e)));
  };

  useEffect(() => {
    setText(null);
    setVision(null);
    reloadText();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source.id]);

  const exportText = async () => {
    const dest = await save({
      defaultPath: `${source.title || 'source'}.txt`,
      filters: [{ name: 'Text', extensions: ['txt'] }],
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
    } catch (e) {
      setError(String(e));
    } finally {
      setVisionBusy(false);
    }
  };

  return (
    <div className="editor-view">
      <div className="note-header">
        <span className="note-title-input" style={{ fontWeight: 700 }}>
          {source.title}
        </span>
        <span className="badge">{source.kind}</span>
        {source.kind === 'pdf' && (
          <>
            <label className="field-row" style={{ fontSize: '0.78rem', gap: '0.3rem' }}>
              cap
              <input
                type="number"
                min={1}
                max={50}
                value={pageCap}
                onChange={(e) => setPageCap(Number(e.target.value))}
                style={{ width: '3.5rem', padding: '0.2rem 0.3rem' }}
                aria-label="Vision page cap"
              />
            </label>
            <button
              className="icon-btn"
              onClick={() => void readVision()}
              disabled={visionBusy}
              title="Transcribe image-only pages with a vision provider"
            >
              {visionBusy ? 'Reading…' : 'Read with vision'}
            </button>
          </>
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
            Vision read {vision.pages_read} of {vision.image_only_pages} image-only page(s)
            {vision.pages_failed > 0 ? `; ${vision.pages_failed} failed` : ''}. Vision-read passages
            are labelled in citations.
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
          <MarkdownView text={text} />
        )}
      </div>
      {editing && (
        <ConfirmDialog
          title="Make this source editable?"
          message={`“${source.title}” becomes a note in the same folder, with its text as you see it here, ready to edit like any other note. It stops being a source: earlier citations to it no longer open, and it can't be read again with vision. The original file (${source.origin}) is not changed.`}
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
