import { useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import Dialog from '@/components/shared/Dialog';
import { ipc } from '@/lib/ipc';
import type { ImportResult } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';

type Tab = 'files' | 'web' | 'paste';

const FILTERS = [
  {
    name: 'Documents',
    extensions: [
      'pdf',
      'docx',
      'xlsx',
      'xlsm',
      'xls',
      'ods',
      'txt',
      'md',
      'markdown',
      'csv',
      'tsv',
      'json',
      'xml',
      'yaml',
      'yml',
      'html',
      'htm',
      'log',
      'rst',
      'toml',
      'ini',
      'srt',
      'vtt',
    ],
  },
];

export default function ImportDialog({
  folderId,
  onClose,
}: {
  folderId: string;
  onClose: () => void;
}) {
  const [tab, setTab] = useState<Tab>('files');
  const [url, setUrl] = useState('');
  const [title, setTitle] = useState('');
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [results, setResults] = useState<ImportResult[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const refreshLists = useNotesStore((s) => s.refreshLists);

  const pickFiles = async () => {
    const picked = await open({ multiple: true, filters: FILTERS });
    if (!picked) return;
    const paths = Array.isArray(picked) ? picked : [picked];
    setBusy(true);
    setError(null);
    try {
      const res = await ipc.importFiles(folderId, paths);
      setResults(res);
      await refreshLists();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const importWeb = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await ipc.importWeb(folderId, url);
      setResults([res]);
      await refreshLists();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const importPaste = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await ipc.importText(folderId, title, text);
      setResults([res]);
      await refreshLists();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog title="Import sources" onClose={onClose}>
      <div className="field-row" style={{ marginBottom: '0.9rem' }} role="tablist">
        {(['files', 'web', 'paste'] as Tab[]).map((t) => (
          <button
            key={t}
            role="tab"
            aria-selected={tab === t}
            className={tab === t ? 'primary-btn' : 'ghost-btn'}
            onClick={() => {
              setTab(t);
              setResults(null);
              setError(null);
            }}
          >
            {t === 'files' ? 'Files' : t === 'web' ? 'Web page' : 'Pasted text'}
          </button>
        ))}
      </div>

      {tab === 'files' && (
        <div>
          <p className="hint" style={{ fontSize: '0.82rem', color: 'var(--text-muted)' }}>
            PDF, Word, Excel, HTML and text files. Formatting (headings, emphasis, lists) is
            preserved where possible. Originals are kept in Bacon's data directory; the content is
            chunked and indexed alongside your notes.
          </p>
          <button className="primary-btn" onClick={() => void pickFiles()} disabled={busy}>
            {busy ? 'Importing…' : 'Choose files…'}
          </button>
        </div>
      )}

      {tab === 'web' && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void importWeb();
          }}
        >
          <div className="field">
            <label htmlFor="import-url">URL</label>
            <input
              id="import-url"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              placeholder="https://…"
              required
            />
            <span className="hint">
              The page's article text is extracted deterministically — no model in the path.
            </span>
          </div>
          <button type="submit" className="primary-btn" disabled={busy}>
            {busy ? 'Fetching…' : 'Import page'}
          </button>
        </form>
      )}

      {tab === 'paste' && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void importPaste();
          }}
        >
          <div className="field">
            <label htmlFor="import-title">Title</label>
            <input
              id="import-title"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder="Pasted text"
            />
          </div>
          <div className="field">
            <label htmlFor="import-text">Text</label>
            <textarea
              id="import-text"
              value={text}
              onChange={(e) => setText(e.target.value)}
              rows={8}
              required
            />
          </div>
          <button type="submit" className="primary-btn" disabled={busy}>
            {busy ? 'Importing…' : 'Import text'}
          </button>
        </form>
      )}

      {error && <p className="form-error">{error}</p>}
      {results && (
        <div style={{ marginTop: '0.9rem' }} role="status">
          {results.map((r, i) => (
            <p
              key={i}
              className={r.status === 'error' ? 'form-error' : 'form-ok'}
              style={{ margin: '0.2rem 0' }}
            >
              {r.title}: {r.status}
              {r.message ? ` — ${r.message}` : ''}
            </p>
          ))}
        </div>
      )}
      <div className="form-actions">
        <button className="ghost-btn" data-close onClick={onClose}>
          Close
        </button>
      </div>
    </Dialog>
  );
}
