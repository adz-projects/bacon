import { useEffect, useState } from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import Dialog from '@/components/shared/Dialog';
import { ipc } from '@/lib/ipc';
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

/** Assemble every note in a folder into one Word document: each note's title
    becomes a heading and its own headings nest beneath it. */
export default function ExportFolderDialog({
  folderId,
  folderName,
  onClose,
}: ExportFolderDialogProps) {
  const [includeSubfolders, setIncludeSubfolders] = useState(true);
  const [order, setOrder] = useState('title');
  const [preview, setPreview] = useState<FolderExportPreview | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    let current = true;
    setPreview(null);
    ipc
      .previewFolderDocx(folderId, includeSubfolders, order)
      .then((p) => current && setPreview(p))
      .catch((e) => current && setMessage({ ok: false, text: String(e) }));
    return () => {
      current = false;
    };
  }, [folderId, includeSubfolders, order]);

  const exportNow = async () => {
    const dest = await save({
      defaultPath: `${folderName || 'notes'}.docx`,
      filters: [{ name: 'Word document', extensions: ['docx'] }],
    });
    if (!dest) return;
    setBusy(true);
    setMessage(null);
    try {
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
    <Dialog title={`Export “${folderName}” to Word`} onClose={onClose}>
      <p style={{ fontSize: '0.85rem', marginTop: 0 }}>
        Every note in the folder goes into one document. Each note’s title becomes a heading, and
        the headings inside the note nest beneath it.
      </p>
      <div className="field">
        <label className="field-row" style={{ gap: '0.5rem' }}>
          <input
            type="checkbox"
            checked={includeSubfolders}
            onChange={(e) => setIncludeSubfolders(e.target.checked)}
          />
          Include subfolders (their names become headings)
        </label>
      </div>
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
          <ul style={{ fontSize: '0.8rem', marginTop: 0, maxHeight: '8rem', overflowY: 'auto' }}>
            {preview.checks.map((c, i) => (
              <li key={i}>{c.message}</li>
            ))}
          </ul>
        </div>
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
          disabled={busy || !preview || preview.note_count === 0}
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
