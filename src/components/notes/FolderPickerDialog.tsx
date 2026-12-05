import { useMemo, useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import { folderPath } from '@/lib/folders';
import { ipc } from '@/lib/ipc';
import { GENERAL, useNotesStore, VAULT } from '@/stores/notesStore';

/** Searchable folder picker matching GenrePickerDialog and SubjectPickerDialog.
    Supports filtering existing folders, moving into one, or creating a new
    top-level folder inline. */
export default function FolderPickerDialog({
  title = 'Choose folder',
  currentFolderId,
  allowVault = true,
  onPick,
  onClose,
}: {
  title?: string;
  currentFolderId: string;
  allowVault?: boolean;
  onPick: (folderId: string) => Promise<void>;
  onClose: () => void;
}) {
  const folders = useNotesStore((s) => s.folders);
  const refreshLists = useNotesStore((s) => s.refreshLists);
  const [query, setQuery] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const options = useMemo(() => {
    const visible = folders
      .filter((f) => allowVault || f.id !== VAULT)
      .map((f) => ({ id: f.id, name: f.name, path: folderPath(folders, f.id) }));
    visible.sort((a, b) => {
      if (a.id === GENERAL) return -1;
      if (b.id === GENERAL) return 1;
      if (a.id === VAULT) return 1;
      if (b.id === VAULT) return -1;
      return a.path.localeCompare(b.path);
    });
    const needle = query.trim().toLowerCase();
    if (!needle) return visible;
    return visible.filter(
      (o) => o.path.toLowerCase().includes(needle) || o.name.toLowerCase().includes(needle)
    );
  }, [folders, allowVault, query]);

  const exactMatch = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return true;
    return folders.some(
      (f) => f.name.toLowerCase() === q || folderPath(folders, f.id).toLowerCase() === q
    );
  }, [folders, query]);

  const choose = async (folderId: string) => {
    if (folderId === currentFolderId) {
      onClose();
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await onPick(folderId);
      onClose();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };

  const createAndMove = async () => {
    const name = query.trim();
    if (!name) return;
    setBusy(true);
    setError(null);
    try {
      const created = await ipc.createFolder(name, null);
      await refreshLists();
      await onPick(created.id);
      onClose();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };

  return (
    <Dialog title={title} onClose={onClose}>
      <div className="field-row" style={{ marginBottom: '0.6rem' }}>
        <input
          data-autofocus
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search or create a folder…"
          aria-label="Search or create a folder"
          onKeyDown={(e) => {
            if (e.key === 'Enter' && query.trim() && !exactMatch) {
              e.preventDefault();
              void createAndMove();
            }
          }}
        />
        {query.trim() && !exactMatch && (
          <button
            type="button"
            className="primary-btn"
            disabled={busy}
            onClick={() => void createAndMove()}
          >
            Create “{query.trim()}”
          </button>
        )}
      </div>
      <div className="folder-picker-list">
        {options.map((o) => {
          const isCurrent = o.id === currentFolderId;
          return (
            <button
              key={o.id}
              type="button"
              disabled={busy}
              className={`folder-option${isCurrent ? ' selected' : ''}`}
              onClick={() => void choose(o.id)}
              aria-pressed={isCurrent}
            >
              <span>
                {isCurrent ? '✓ ' : ''}
                <strong>{o.path}</strong>
              </span>
            </button>
          );
        })}
        {options.length === 0 && (
          <p className="hint">
            {query.trim() ? 'No matching folders — press Create above.' : 'No folders yet.'}
          </p>
        )}
      </div>
      {error && <p className="form-error">{error}</p>}
      <div className="form-actions">
        <button type="button" className="ghost-btn" data-close onClick={onClose}>
          Cancel
        </button>
      </div>
    </Dialog>
  );
}
