import { useEffect, useMemo, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import { ipc } from '@/lib/ipc';
import { beginPointerDrag, type DragItem } from '@/lib/dnd';
import {
  clickSelect,
  EMPTY_SELECTION,
  pruneSelection,
  type ListSelection,
} from '@/lib/listSelection';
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

  // One list of rows (notes, then sources) for selection, opening and dragging.
  interface Row {
    key: string;
    kind: 'note' | 'source';
    id: string;
    title: string;
    folderId: string;
    time: string;
    badge?: string;
  }
  const rows: Row[] = useMemo(
    () => [
      ...notes.map((n) => ({
        key: `note:${n.id}`,
        kind: 'note' as const,
        id: n.id,
        title: n.title,
        folderId: n.folder_id,
        time: n.updated_at,
      })),
      ...sources.map((src) => ({
        key: `source:${src.id}`,
        kind: 'source' as const,
        id: src.id,
        title: src.title,
        folderId: src.folder_id,
        time: src.imported_at,
        badge: src.kind,
      })),
    ],
    [notes, sources]
  );
  const order = useMemo(() => rows.map((r) => r.key), [rows]);
  const [selection, setSelection] = useState<ListSelection>(EMPTY_SELECTION);
  useEffect(() => setSelection((cur) => pruneSelection(order, cur)), [order]);

  const openRow = (row: Row) => {
    if (row.kind === 'note') void openNote(row.id);
    else void openSource(row.id);
  };

  // Keyboard: arrows move between rows (Shift extends the selection), Enter
  // opens the focused row, Ctrl+A selects everything.
  const onListKey = (e: ReactKeyboardEvent<HTMLUListElement>) => {
    const focused = (document.activeElement as HTMLElement | null)?.dataset.rowKey;
    const at = focused ? order.indexOf(focused) : -1;
    if (e.key === 'Enter' && at >= 0) {
      e.preventDefault();
      openRow(rows[at]);
    } else if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && order.length > 0) {
      e.preventDefault();
      const next = Math.min(order.length - 1, Math.max(0, at + (e.key === 'ArrowDown' ? 1 : -1)));
      const key = order[next];
      e.currentTarget.querySelector<HTMLElement>(`[data-row-key="${key}"]`)?.focus();
      setSelection((cur) => clickSelect(order, cur, key, { shift: e.shiftKey, toggle: false }));
    } else if (e.key.toLowerCase() === 'a' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      setSelection({ selected: new Set(order), anchor: order[0] ?? null });
    }
  };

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
        <ul
          className="note-list"
          role="listbox"
          aria-multiselectable="true"
          aria-label="Notes and sources. Enter or double-click opens; Shift and Ctrl select several."
          onKeyDown={onListKey}
        >
          {rows.map((row) => {
            const isSelected = selection.selected.has(row.key);
            return (
              <li key={row.key}>
                <button
                  className={`note-row${isSelected ? ' selected' : ''}`}
                  role="option"
                  aria-selected={isSelected}
                  data-row-key={row.key}
                  onClick={(e) =>
                    setSelection((cur) =>
                      clickSelect(order, cur, row.key, {
                        shift: e.shiftKey,
                        toggle: e.ctrlKey || e.metaKey,
                      })
                    )
                  }
                  onDoubleClick={() => openRow(row)}
                  onPointerDown={(e) => {
                    const self: DragItem = {
                      kind: row.kind,
                      id: row.id,
                      label: row.title,
                      fromId: row.folderId,
                    };
                    // Dragging a selected row takes the whole selection along.
                    const group =
                      isSelected && selection.selected.size > 1
                        ? rows
                            .filter((r) => selection.selected.has(r.key))
                            .map((r) => ({
                              kind: r.kind,
                              id: r.id,
                              label: r.title,
                              fromId: r.folderId,
                            }))
                        : undefined;
                    beginPointerDrag(e, { ...self, group });
                  }}
                >
                  <span className="note-title">
                    {row.kind === 'note' ? row.title || 'Untitled' : row.title}
                    {row.badge && (
                      <>
                        {' '}
                        <span className="badge">{row.badge}</span>
                      </>
                    )}
                  </span>
                  <span className="note-time">{relativeTime(row.time)}</span>
                </button>
              </li>
            );
          })}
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
