import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import { ipc } from '@/lib/ipc';
import { beginPointerDrag, moveItemsTo, type DragItem } from '@/lib/dnd';
import type { MenuEntry } from '@/lib/contextMenu';
import { useContextMenu } from '@/components/shared/ContextMenu';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import { useToastStore } from '@/stores/toastStore';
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
import ExportNoteDialog from './ExportNoteDialog';
import MoveToFolderDialog from './MoveToFolderDialog';
import ItemTagsDialog from './ItemTagsDialog';
import type { TagTarget } from '@/lib/types';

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

  // Right-click on rows: the menu acts on the selection, as in a file
  // manager — a row outside it becomes the selection first.
  const listRef = useRef<HTMLUListElement>(null);
  const [moving, setMoving] = useState<Row[] | null>(null);
  const [deletingRows, setDeletingRows] = useState<Row[] | null>(null);
  const [exportingNote, setExportingNote] = useState<Row | null>(null);
  const [converting, setConverting] = useState<Row[] | null>(null);
  const [tagging, setTagging] = useState<TagTarget[] | null>(null);
  const warn = (e: unknown) => useToastStore.getState().show(String(e), 'warn');
  const asItems = (list: Row[]): DragItem[] =>
    list.map((r) => ({ kind: r.kind, id: r.id, label: r.title, fromId: r.folderId }));
  useContextMenu(listRef, (ctx) => {
    const key = ctx.target.closest<HTMLElement>('[data-row-key]')?.dataset.rowKey;
    const row = key ? rows.find((r) => r.key === key) : undefined;
    if (!row) return null;
    const picked = selection.selected.has(row.key)
      ? rows.filter((r) => selection.selected.has(r.key))
      : [row];
    if (!selection.selected.has(row.key)) {
      setSelection({ selected: new Set([row.key]), anchor: row.key });
    }
    const item = (label: string, run: () => void, danger = false): MenuEntry => ({
      kind: 'item',
      label,
      run,
      danger,
    });
    const single = picked.length === 1;
    const allNotes = picked.every((r) => r.kind === 'note');
    const pickedSources = picked.filter((r) => r.kind === 'source');
    const groups: MenuEntry[][] = [];
    if (single) {
      groups.push([
        item('Open', () => openRow(row)),
        ...(row.kind === 'note'
          ? [item('Open in new window', () => void ipc.newWindow(row.id).catch(warn))]
          : []),
      ]);
    }
    groups.push([
      item(single ? 'Move to folder…' : `Move ${picked.length} items to folder…`, () =>
        setMoving(picked)
      ),
      ...(allNotes && !inVault
        ? [item('Move to vault', () => void moveItemsTo(asItems(picked), VAULT).catch(warn))]
        : []),
    ]);
    if (!inVault) {
      groups.push([item(single ? 'Tags…' : `Tag ${picked.length} items…`, () => tagRows(picked))]);
    }
    if (single && row.kind === 'note') {
      groups.push([item('Export to Word…', () => setExportingNote(row))]);
    }
    if (pickedSources.length > 0) {
      groups.push([
        item(convertLabel(pickedSources.length), () => setConverting(pickedSources)),
        ...(single ? [item('Export text…', () => void exportSourceText(row))] : []),
      ]);
    }
    groups.push([
      item(
        single ? 'Delete…' : `Delete ${picked.length} items…`,
        () => setDeletingRows(picked),
        true
      ),
    ]);
    return { groups, clipboard: false, selectAll: false };
  });

  const tagRows = (list: Row[]) => setTagging(list.map((r) => ({ kind: r.kind, id: r.id })));
  const convertLabel = (n: number) =>
    n === 1 ? 'Convert to note…' : `Convert ${n} sources to notes…`;
  const selectedRows = rows.filter((r) => selection.selected.has(r.key));
  const selectedSources = selectedRows.filter((r) => r.kind === 'source');

  const exportSourceText = async (row: Row) => {
    const dest = await save({
      defaultPath: `${row.title || 'source'}.txt`,
      filters: [{ name: 'Text', extensions: ['txt'] }],
    });
    if (!dest) return;
    await ipc.exportSourceText(row.id, dest).catch(warn);
  };
  const deleteRows = async (list: Row[]) => {
    try {
      await useNotesStore
        .getState()
        .deleteNotes(list.filter((r) => r.kind === 'note').map((r) => r.id));
      for (const r of list.filter((x) => x.kind === 'source')) {
        await useNotesStore.getState().deleteSource(r.id);
      }
    } catch (e) {
      warn(e);
    }
  };

  // Keyboard: arrows move between rows (Shift extends the selection), Enter
  // opens the focused row, Ctrl+A selects everything.
  const onListKey = (e: ReactKeyboardEvent<HTMLUListElement>) => {
    const focused = (document.activeElement as HTMLElement | null)?.dataset.rowKey;
    const at = focused ? order.indexOf(focused) : -1;
    if (e.key === 'Enter' && at >= 0) {
      e.preventDefault();
      openRow(rows[at]);
    } else if (e.key === ' ' && at >= 0) {
      // Space ticks or unticks the focused row, like its box.
      e.preventDefault();
      const key = order[at];
      setSelection((cur) => clickSelect(order, cur, key, { shift: false, toggle: true }));
    } else if (e.key === 'Delete' && selectedRows.length > 0) {
      e.preventDefault();
      setDeletingRows(selectedRows);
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
        <>
          {/* The rows never move when the selection changes: the bar floats over
              the list's foot, and only for two or more (one row has its menu). */}
          <div className={`note-list-wrap${selectedRows.length > 1 ? ' with-bar' : ''}`}>
            <ul
              ref={listRef}
              className="note-list"
              role="listbox"
              aria-multiselectable="true"
              aria-label="Notes and sources. Enter or double-click opens; Space, Shift and Ctrl select several."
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
                      onDoubleClick={(e) => {
                        // Two quick clicks on the box are two toggles, not an open.
                        if (!(e.target as HTMLElement).closest('.row-check')) openRow(row);
                      }}
                      onPointerDown={(e) => {
                        if ((e.target as HTMLElement).closest('.row-check')) return;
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
                      <span
                        className="row-check"
                        aria-hidden="true"
                        title={isSelected ? 'Unselect' : 'Select'}
                        onClick={(e) => {
                          e.stopPropagation();
                          setSelection((cur) =>
                            clickSelect(order, cur, row.key, { shift: e.shiftKey, toggle: true })
                          );
                        }}
                      />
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
            {selectedRows.length > 1 && (
              <div className="list-selection-bar" role="toolbar" aria-label="Selected items">
                <span className="list-selection-count">{selectedRows.length} selected</span>
                {!inVault && (
                  <button className="ghost-btn" onClick={() => tagRows(selectedRows)}>
                    Tag…
                  </button>
                )}
                {selectedSources.length > 0 && (
                  <button className="ghost-btn" onClick={() => setConverting(selectedSources)}>
                    {selectedSources.length === 1 ? 'Convert' : 'Convert to notes'}
                  </button>
                )}
                <button
                  className="ghost-btn danger-text"
                  onClick={() => setDeletingRows(selectedRows)}
                >
                  Delete…
                </button>
                <button
                  className="ghost-btn icon-only"
                  onClick={() => setSelection(EMPTY_SELECTION)}
                  aria-label="Clear the selection"
                  title="Clear the selection"
                >
                  ✕
                </button>
              </div>
            )}
          </div>
        </>
      )}
      {moving && (
        <MoveToFolderDialog
          count={moving.length}
          currentFolderId={moving.length === 1 ? moving[0].folderId : null}
          allowVault={moving.every((r) => r.kind === 'note')}
          onMove={(folderId) => void moveItemsTo(asItems(moving), folderId).catch(warn)}
          onClose={() => setMoving(null)}
        />
      )}
      {deletingRows && (
        <ConfirmDialog
          title={
            deletingRows.length === 1
              ? `Delete “${deletingRows[0].title || 'Untitled'}”?`
              : `Delete ${deletingRows.length} items?`
          }
          message={
            deletingRows.some((r) => r.kind === 'note')
              ? 'Deleted notes go with their history and comments. This cannot be undone.'
              : 'The source and its notes are removed. This cannot be undone.'
          }
          confirmLabel="Delete"
          danger
          onConfirm={() => void deleteRows(deletingRows)}
          onClose={() => setDeletingRows(null)}
        />
      )}
      {converting && (
        <ConfirmDialog
          title={
            converting.length === 1
              ? `Convert “${converting[0].title}” to a note?`
              : `Convert ${converting.length} sources to notes?`
          }
          message={
            converting.length === 1
              ? 'The source becomes an editable note in its place, with your source notes added under “My notes” and its tags kept.'
              : 'Each source becomes an editable note in its place, with its source notes added under “My notes” and its tags kept.'
          }
          confirmLabel="Convert"
          onConfirm={() =>
            void (
              converting.length === 1
                ? useNotesStore.getState().editSource(converting[0].id)
                : useNotesStore.getState().convertSources(converting.map((r) => r.id))
            ).catch(warn)
          }
          onClose={() => setConverting(null)}
        />
      )}
      {tagging && <ItemTagsDialog items={tagging} onClose={() => setTagging(null)} />}
      {exportingNote && (
        <ExportNoteDialog
          note={{ id: exportingNote.id, title: exportingNote.title }}
          onClose={() => setExportingNote(null)}
        />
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
