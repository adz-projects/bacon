import { useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import { folderPath } from '@/lib/folders';
import { useNotesStore, VAULT } from '@/stores/notesStore';

/** "Move to folder…" from the note list's menu: one folder, by its path.
    `allowVault` is false when sources are among the rows (the vault holds
    notes only). */
export default function MoveToFolderDialog({
  count,
  currentFolderId,
  allowVault,
  onMove,
  onClose,
}: {
  count: number;
  currentFolderId: string | null;
  allowVault: boolean;
  onMove: (folderId: string) => void;
  onClose: () => void;
}) {
  const folders = useNotesStore((s) => s.folders);
  const choices = folders
    .filter((f) => allowVault || f.id !== VAULT)
    .map((f) => ({ id: f.id, path: folderPath(folders, f.id) }))
    .sort((a, b) => a.path.localeCompare(b.path));
  const [target, setTarget] = useState(
    choices.find((c) => c.id !== currentFolderId)?.id ?? choices[0]?.id ?? ''
  );

  return (
    <Dialog
      title={count === 1 ? 'Move to folder' : `Move ${count} items to folder`}
      onClose={onClose}
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (!target) return;
          onClose();
          onMove(target);
        }}
      >
        <div className="field">
          <label htmlFor="move-folder">Folder</label>
          <select
            id="move-folder"
            data-autofocus
            value={target}
            onChange={(e) => setTarget(e.target.value)}
          >
            {choices.map((c) => (
              <option key={c.id} value={c.id}>
                {c.path}
              </option>
            ))}
          </select>
        </div>
        <div className="form-actions">
          <button type="submit" className="primary-btn" disabled={!target}>
            Move
          </button>
          <button type="button" className="ghost-btn" onClick={onClose}>
            Cancel
          </button>
        </div>
      </form>
    </Dialog>
  );
}
