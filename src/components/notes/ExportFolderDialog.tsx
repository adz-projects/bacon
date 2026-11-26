import { useEffect, useState } from 'react';
import { open, save } from '@tauri-apps/plugin-dialog';
import Dialog from '@/components/shared/Dialog';
import { ipc } from '@/lib/ipc';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import type { FolderExportPreview } from '@/lib/types';

interface ExportFolderDialogProps {
  folderId: string;
  folderName: string;
  onClose: () => void;
}

const ORDERS = [
  { value: 'title', label: 'Title (A–Z)' },
  { value: 'oldest', label: 'Oldest first' },
  { value: 'newest', label: 'Newest first' },
];

type Format = 'word' | 'markdown';

/** Export a folder: Word assembles every note into one document (each note's
    title becomes a heading, its own headings nest beneath it); Markdown
    writes one .md per note, subfolders as subdirectories. */
export default function ExportFolderDialog({
  folderId,
  folderName,
  onClose,
}: ExportFolderDialogProps) {
  const [format, setFormat] = useState<Format>('word');
  const [includeSubfolders, setIncludeSubfolders] = useState(true);
  const [order, setOrder] = useState('title');
  const [preview, setPreview] = useState<FolderExportPreview | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    if (format !== 'word') return;
    let current = true;
    setPreview(null);
    void (async () => {
      await useNotesStore.getState().flushEditor();
      if (!current) return;
      try {
        const p = await ipc.previewFolderDocx(folderId, includeSubfolders, order);
        if (current) setPreview(p);
      } catch (e) {
        if (current) setMessage({ ok: false, text: String(e) });
      }
    })();
    return () => {
      current = false;
    };
  }, [folderId, includeSubfolders, order, format]);

  const exportNow = async () => {
    setMessage(null);
    if (format === 'markdown') {
      const dir = await open({ directory: true, title: 'Export folder as Markdown' });
      if (typeof dir !== 'string') return;
      setBusy(true);
      try {
        await useNotesStore.getState().flushEditor();
        const paths = await ipc.exportFolderMd(folderId, dir, includeSubfolders);
        useToastStore
          .getState()
          .show(`Exported ${paths.length} note${paths.length === 1 ? '' : 's'} as .md into ${dir}`);
        onClose();
      } catch (e) {
        setMessage({ ok: false, text: String(e) });
      } finally {
        setBusy(false);
      }
      return;
    }
    const safeName =
      folderName
        .replace(/[\\/:*?"<>|]/g, '_')
        .trim()
        .replace(/\.+$/, '') || 'notes';
    const dest = await save({
      defaultPath: `${safeName}.docx`,
      filters: [{ name: 'Word document', extensions: ['docx'] }],
    });
    if (!dest) return;
    setBusy(true);
    try {
      await useNotesStore.getState().flushEditor();
      await ipc.exportFolderDocx(folderId, dest, includeSubfolders, order);
      useToastStore.getState().show(`Saved ${dest}`);
      onClose();
    } catch (e) {
      setMessage({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog title={`Export “${folderName}”`} onClose={onClose}>
      <div className="field">
        <label htmlFor="folder-export-format">Format</label>
        <select
          id="folder-export-format"
          value={format}
          onChange={(e) => setFormat(e.target.value as Format)}
        >
          <option value="word">Word (.docx) — one combined document</option>
          <option value="markdown">Markdown (.md) — one file per note</option>
        </select>
        <p className="hint" style={{ marginTop: '0.3rem' }}>
          {format === 'word'
            ? 'Every note in the folder goes into one document. Each note’s title becomes a heading, and the headings inside the note nest beneath it.'
            : 'One .md file per note, each with its title as a heading. Subfolders become subdirectories.'}
        </p>
      </div>
      <div className="field">
        <label className="field-row" style={{ gap: '0.5rem' }}>
          <input
            type="checkbox"
            checked={includeSubfolders}
            onChange={(e) => setIncludeSubfolders(e.target.checked)}
          />
          {format === 'word'
            ? 'Include subfolders (their names become headings)'
            : 'Include subfolders (as subdirectories)'}
        </label>
      </div>
      {format === 'word' && (
        <>
          <div className="field">
            <label htmlFor="assemble-order">Order of notes</label>
            <select id="assemble-order" value={order} onChange={(e) => setOrder(e.target.value)}>
              {ORDERS.map((o) => (
                <option key={o.value} value={o.value}>
                  {o.label}
                </option>
              ))}
            </select>
          </div>

          {preview && (
            <p style={{ fontSize: '0.85rem' }} role="status">
              {preview.note_count === 0
                ? 'There are no notes to export.'
                : `${preview.note_count} note${preview.note_count === 1 ? '' : 's'}` +
                  (preview.folder_count > 0
                    ? ` in ${preview.folder_count} subfolder${preview.folder_count === 1 ? '' : 's'}`
                    : '')}
            </p>
          )}
          {preview && preview.checks.length > 0 && (
            <div role="status">
              <p style={{ fontSize: '0.85rem', marginBottom: '0.2rem' }}>
                Worth a look before you export:
              </p>
              <ul
                style={{ fontSize: '0.8rem', marginTop: 0, maxHeight: '8rem', overflowY: 'auto' }}
              >
                {preview.checks.map((c, i) => (
                  <li key={i}>{c.message}</li>
                ))}
              </ul>
            </div>
          )}
        </>
      )}
      {message && (
        <p className={message.ok ? 'form-ok' : 'form-error'} role="status">
          {message.text}
        </p>
      )}
      <div className="form-actions">
        <button
          className="primary-btn"
          onClick={() => void exportNow()}
          disabled={busy || (format === 'word' && (!preview || preview.note_count === 0))}
        >
          {busy ? 'Exporting…' : 'Export'}
        </button>
        <button className="ghost-btn" data-close onClick={onClose}>
          Close
        </button>
      </div>
    </Dialog>
  );
}
