import { useState } from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import { ipc } from '@/lib/ipc';
import { beginPointerDrag } from '@/lib/dnd';
import LockIcon from '@/components/shared/LockIcon';
import { useNotesStore, TO_BE_FILED, VAULT } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { isLocked, useVaultStore } from '@/stores/vaultStore';
import VaultUnlock from './VaultUnlock';
import ImportDialog from './ImportDialog';
import ChatIcon from '@/components/shared/ChatIcon';
import ExportFolderDialog from './ExportFolderDialog';

function relativeTime(iso: string): string {
  const then = new Date(iso).getTime();
  if (Number.isNaN(then)) return '';
  const mins = Math.round((Date.now() - then) / 60000);
  if (mins < 1) return 'just now';
  if (mins < 60) return `${mins}m ago`;
  const hours = Math.round(mins / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.round(hours / 24);
  if (days < 30) return `${days}d ago`;
  return new Date(iso).toLocaleDateString();
}

export default function NoteList() {
  const notes = useNotesStore((s) => s.notes);
  const sources = useNotesStore((s) => s.sources);
  const folders = useNotesStore((s) => s.folders);
  const tags = useNotesStore((s) => s.tags);
  const selectedFolderId = useNotesStore((s) => s.selectedFolderId);
  const selectedTagId = useNotesStore((s) => s.selectedTagId);
  const openNote = useNotesStore((s) => s.openNote);
  const openSource = useNotesStore((s) => s.openSource);
  const createNote = useNotesStore((s) => s.createNote);
  const openChat = useRouteStore((s) => s.openChat);
  const [importing, setImporting] = useState(false);
  const [exportingWord, setExportingWord] = useState(false);
  const [exportError, setExportError] = useState<string | null>(null);

  const folderName =
    selectedFolderId === null
      ? 'All notes'
      : (folders.find((f) => f.id === selectedFolderId)?.name ?? 'Notes');
  const tagName = selectedTagId ? tags.find((t) => t.id === selectedTagId)?.name : null;
  const title = tagName ? `Tag: ${tagName}` : folderName;

  const newNoteFolder =
    selectedFolderId === null || selectedFolderId === TO_BE_FILED ? null : selectedFolderId;
  const importFolder = selectedFolderId ?? TO_BE_FILED;
  const inVault = selectedFolderId === VAULT;
  const vault = useVaultStore((s) => s.status);
  const lockVault = useVaultStore((s) => s.lock);
  const vaultLocked = inVault && isLocked(vault);

  const exportFolderList = async () => {
    if (!selectedFolderId) return;
    const dest = await save({
      defaultPath: `${folderName}.csv`,
      filters: [{ name: 'CSV', extensions: ['csv'] }],
    });
    if (!dest) return;
    try {
      await ipc.exportFolderCsv(selectedFolderId, dest);
    } catch (e) {
      setExportError(String(e));
    }
  };

  // Locked: nothing of the vault is listed, only the way in.
  if (vaultLocked) {
    return (
      <>
        <div className="list-header">
          <h2>{title}</h2>
        </div>
        <VaultUnlock />
      </>
    );
  }

  return (
    <>
      <div className="list-header">
        <h2>
          {inVault && <LockIcon closed={!!vault?.encrypted} size={16} />} {title}
        </h2>
        {/* The assistant never sees the vault, so it has no chat. */}
        {selectedFolderId && !inVault && (
          <button
            className="ghost-btn icon-only"
            onClick={() => openChat(selectedFolderId)}
            aria-label="Chat about this folder and its subfolders"
            title="Chat about this folder"
          >
            <ChatIcon />
          </button>
        )}
        {selectedFolderId && (
          <button className="ghost-btn" onClick={() => setExportingWord(true)}>
            Export Word
          </button>
        )}
        {selectedFolderId && (
          <button className="ghost-btn" onClick={() => void exportFolderList()}>
            Export list
          </button>
        )}
        {!selectedTagId && !inVault && (
          <button className="ghost-btn" onClick={() => setImporting(true)}>
            Import
          </button>
        )}
        {inVault && vault?.encrypted && (
          <button className="ghost-btn" onClick={() => void lockVault()}>
            Lock
          </button>
        )}
        <button className="primary-btn" onClick={() => void createNote(newNoteFolder)}>
          New note
        </button>
      </div>
      {inVault && (
        <p className="vault-note">
          Notes here are never read by the assistant: not searched, not retrieved, not filed, not
          commented on.
          {vault?.encrypted ? ' They are stored encrypted.' : ' They are not encrypted yet.'}
        </p>
      )}
      {exportError && (
        <p className="form-error" style={{ padding: '0 1rem' }}>
          {exportError}
        </p>
      )}
      {notes.length === 0 && sources.length === 0 ? (
        <div className="empty-state">
          <p>No notes here yet.</p>
          <p>
            {selectedFolderId === TO_BE_FILED
              ? 'New notes land here until they are filed.'
              : inVault
                ? 'Move a note here, or make a new one, to keep it private.'
                : 'Create a note or import a source to get started.'}
          </p>
        </div>
      ) : (
        <ul className="note-list">
          {notes.map((note) => (
            <li key={note.id}>
              <button
                className="note-row"
                onClick={() => void openNote(note.id)}
                onPointerDown={(e) =>
                  beginPointerDrag(e, {
                    kind: 'note',
                    id: note.id,
                    label: note.title,
                    fromId: note.folder_id,
                  })
                }
              >
                <span className="note-title">{note.title || 'Untitled'}</span>
                <span className="note-time">{relativeTime(note.updated_at)}</span>
              </button>
            </li>
          ))}
          {sources.map((source) => (
            <li key={source.id}>
              <button
                className="note-row"
                onClick={() => void openSource(source.id)}
                onPointerDown={(e) =>
                  beginPointerDrag(e, {
                    kind: 'source',
                    id: source.id,
                    label: source.title,
                    fromId: source.folder_id,
                  })
                }
              >
                <span className="note-title">
                  {source.title} <span className="badge">{source.kind}</span>
                </span>
                <span className="note-time">{relativeTime(source.imported_at)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {exportingWord && selectedFolderId && (
        <ExportFolderDialog
          folderId={selectedFolderId}
          folderName={folderName}
          onClose={() => setExportingWord(false)}
        />
      )}
      {importing && <ImportDialog folderId={importFolder} onClose={() => setImporting(false)} />}
    </>
  );
}
