import { useEffect, useMemo, useRef, useState, type PointerEvent } from 'react';
import { save } from '@tauri-apps/plugin-dialog';
import { ipc } from '@/lib/ipc';
import type { MenuEntry } from '@/lib/contextMenu';
import { useContextMenu } from '@/components/shared/ContextMenu';
import { useToastStore } from '@/stores/toastStore';
import ImportDialog from './ImportDialog';
import ExportFolderDialog from './ExportFolderDialog';
import Dialog from '@/components/shared/Dialog';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import { useAskStore } from '@/stores/askStore';
import LockIcon from '@/components/shared/LockIcon';
import ChatIcon from '@/components/shared/ChatIcon';
import { useRouteStore } from '@/stores/routeStore';
import { useNotesStore, GENERAL, TO_BE_FILED, VAULT } from '@/stores/notesStore';
import { useVaultStore } from '@/stores/vaultStore';
import { beginPointerDrag, ROOT_DROP, useDndStore } from '@/lib/dnd';
import type { Folder } from '@/lib/types';

interface FolderDialog {
  kind: 'new' | 'rename';
  parentId: string | null;
  folderId?: string;
  initial: string;
}

const HOVER_EXPAND_MS = 600;

function NewSubfolderIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path
        d="M1.5 4A1.5 1.5 0 0 1 3 2.5h3l1.5 1.5H13A1.5 1.5 0 0 1 14.5 5.5v6A1.5 1.5 0 0 1 13 13H3a1.5 1.5 0 0 1-1.5-1.5V4Z"
        stroke="currentColor"
        strokeWidth="1.2"
        strokeLinejoin="round"
      />
      <path
        d="M8 6.8v3.4M6.3 8.5h3.4"
        stroke="currentColor"
        strokeWidth="1.2"
        strokeLinecap="round"
      />
    </svg>
  );
}

export default function FolderTree() {
  const folders = useNotesStore((s) => s.folders);
  const tags = useNotesStore((s) => s.tags);
  const selectedFolderId = useNotesStore((s) => s.selectedFolderId);
  const selectedTagId = useNotesStore((s) => s.selectedTagId);
  const selectFolder = useNotesStore((s) => s.selectFolder);
  const selectTag = useNotesStore((s) => s.selectTag);
  const createFolder = useNotesStore((s) => s.createFolder);
  const renameFolder = useNotesStore((s) => s.renameFolder);
  const deleteFolder = useNotesStore((s) => s.deleteFolder);
  const deleteTag = useNotesStore((s) => s.deleteTag);
  const openAsk = useAskStore((s) => s.setOpen);
  const openChat = useRouteStore((s) => s.openChat);
  const vault = useVaultStore((s) => s.status);
  const vaultTitle = !vault
    ? 'Vault'
    : !vault.encrypted
      ? 'Vault — not encrypted; never read by the assistant'
      : vault.unlocked
        ? 'Vault — encrypted, unlocked'
        : 'Vault — encrypted, locked';

  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [dialog, setDialog] = useState<FolderDialog | null>(null);
  const [dialogName, setDialogName] = useState('');
  const [deleting, setDeleting] = useState<Folder | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [exporting, setExporting] = useState<Folder | null>(null);
  const [importing, setImporting] = useState<Folder | null>(null);
  const [deletingTag, setDeletingTag] = useState<{ id: string; name: string } | null>(null);
  const dragOverId = useDndStore((s) => s.overId);
  const fileHoverId = useDndStore((s) => s.fileHover?.folderId ?? null);
  const revealFolderId = useDndStore((s) => s.revealFolderId);

  const childrenOf = useMemo(() => {
    const map = new Map<string | null, Folder[]>();
    for (const f of folders) {
      const list = map.get(f.parent_id) ?? [];
      list.push(f);
      map.set(f.parent_id, list);
    }
    return map;
  }, [folders]);

  const openDialog = (d: FolderDialog) => {
    setDialog(d);
    setDialogName(d.initial);
    setError(null);
  };

  const submitDialog = async () => {
    if (!dialog) return;
    try {
      if (dialog.kind === 'new') await createFolder(dialogName, dialog.parentId);
      else if (dialog.folderId) await renameFolder(dialog.folderId, dialogName);
      setDialog(null);
    } catch (e) {
      setError(String(e));
    }
  };

  const toggleExpand = (id: string) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  // Dragging a folder starts from its row; the buttons inside keep their own
  // clicks (a plain click never reaches the drag threshold).
  const onRowPointerDown = (e: PointerEvent<HTMLElement>, folder: Folder) => {
    if (folder.is_system) return;
    if ((e.target as HTMLElement).closest('.row-actions, .tree-toggle')) return;
    beginPointerDrag(e, {
      kind: 'folder',
      id: folder.id,
      label: folder.name,
      fromId: folder.parent_id,
    });
  };

  // While something hovers a collapsed folder, open it so nested targets are reachable.
  useEffect(() => {
    if (!dragOverId || dragOverId === ROOT_DROP || expanded.has(dragOverId)) return;
    if (!(childrenOf.get(dragOverId)?.length ?? 0)) return;
    const timer = setTimeout(() => {
      setExpanded((prev) => new Set(prev).add(dragOverId));
    }, HOVER_EXPAND_MS);
    return () => clearTimeout(timer);
  }, [dragOverId, expanded, childrenOf]);

  // After a drop (or an import) into a folder, open the path down to it.
  useEffect(() => {
    if (!revealFolderId) return;
    const byId = new Map(folders.map((f) => [f.id, f]));
    setExpanded((prev) => {
      const next = new Set(prev);
      let parent = byId.get(revealFolderId)?.parent_id ?? null;
      while (parent) {
        next.add(parent);
        parent = byId.get(parent)?.parent_id ?? null;
      }
      return next;
    });
    useDndStore.setState({ revealFolderId: null });
  }, [revealFolderId, folders]);

  // Right-click on a folder: what its hover icons and the list header offer,
  // in one place. The vault offers only a new note (nothing else reaches it).
  const foldersRef = useRef<HTMLDivElement>(null);
  const warn = (e: unknown) => useToastStore.getState().show(String(e), 'warn');
  const item = (label: string, run: () => void, danger = false): MenuEntry => ({
    kind: 'item',
    label,
    run,
    danger,
  });
  const exportList = async (folder: Folder) => {
    const dest = await save({
      defaultPath: `${folder.name}.csv`,
      filters: [{ name: 'CSV', extensions: ['csv'] }],
    });
    if (dest) await ipc.exportFolderCsv(folder.id, dest).catch(warn);
  };
  useContextMenu(foldersRef, (ctx) => {
    const id = ctx.target.closest<HTMLElement>('[data-folder-id]')?.dataset.folderId;
    const folder = id ? folders.find((f) => f.id === id) : undefined;
    if (!folder) return null;
    const newNote = item('New note here', () => {
      void selectFolder(folder.id)
        .then(() =>
          useNotesStore.getState().createNote(folder.id === TO_BE_FILED ? null : folder.id)
        )
        .catch(warn);
    });
    if (folder.id === VAULT) return { groups: [[newNote]], clipboard: false, selectAll: false };
    const groups: MenuEntry[][] = [
      [
        newNote,
        ...(folder.id !== TO_BE_FILED
          ? [
              item('New subfolder…', () =>
                openDialog({ kind: 'new', parentId: folder.id, initial: '' })
              ),
            ]
          : []),
      ],
      [
        item('Chat with this folder', () => {
          void selectFolder(folder.id);
          openChat(folder.id);
        }),
      ],
      [
        item('Export to Word…', () => setExporting(folder)),
        item('Export note list (CSV)…', () => void exportList(folder)),
        item('Import into folder…', () => setImporting(folder)),
      ],
    ];
    if (!folder.is_system && folder.id !== GENERAL) {
      groups.push([
        item('Rename…', () =>
          openDialog({ kind: 'rename', parentId: null, folderId: folder.id, initial: folder.name })
        ),
        item('Delete…', () => setDeleting(folder), true),
      ]);
    }
    return { groups, clipboard: false, selectAll: false };
  });

  const tagsRef = useRef<HTMLDivElement>(null);
  useContextMenu(tagsRef, (ctx) => {
    const id = ctx.target.closest<HTMLElement>('[data-tag-id]')?.dataset.tagId;
    const tag = id ? tags.find((t) => t.id === id) : undefined;
    if (!tag) return null;
    return {
      groups: [
        [
          selectedTagId === tag.id
            ? item('Stop showing this tag', () => void selectTag(null))
            : item('Show notes with this tag', () => void selectTag(tag.id)),
        ],
        [item('Delete tag…', () => setDeletingTag(tag), true)],
      ],
      clipboard: false,
      selectAll: false,
    };
  });

  const renderFolder = (folder: Folder, depth: number) => {
    const children = childrenOf.get(folder.id) ?? [];
    const hasChildren = children.length > 0;
    const isOpen = expanded.has(folder.id);
    const rowClass =
      `tree-row${selectedFolderId === folder.id ? ' selected' : ''}` +
      `${dragOverId === folder.id || fileHoverId === folder.id ? ' drop-target' : ''}`;
    return (
      <li key={folder.id}>
        <div
          className={rowClass}
          style={{ paddingLeft: `${0.4 + depth * 0.9}rem` }}
          data-drop-folder={folder.id}
          data-folder-id={folder.id}
          onPointerDown={(e) => onRowPointerDown(e, folder)}
        >
          {hasChildren ? (
            <button
              className="tree-toggle"
              aria-label={isOpen ? `Collapse ${folder.name}` : `Expand ${folder.name}`}
              onClick={() => toggleExpand(folder.id)}
            >
              {isOpen ? '−' : '+'}
            </button>
          ) : (
            <span className="tree-toggle" aria-hidden="true" />
          )}
          <button
            className="folder-name"
            onClick={() => void selectFolder(folder.id)}
            aria-current={selectedFolderId === folder.id}
            // The full name on hover: a long one is cut short in the tree.
            title={folder.id === VAULT ? vaultTitle : folder.name}
          >
            {folder.id === VAULT && <LockIcon closed={!!vault?.encrypted} />}
            {folder.name}
          </button>
          <span className="row-actions">
            {/* The assistant never sees the vault, so it has no chat. */}
            {folder.id !== VAULT && (
              <button
                aria-label={`Chat about ${folder.name} and its subfolders`}
                title="Chat about this folder"
                onClick={() => {
                  void selectFolder(folder.id);
                  openChat(folder.id);
                }}
              >
                <ChatIcon />
              </button>
            )}
            {folder.id !== VAULT && folder.id !== TO_BE_FILED && (
              <button
                aria-label={`New subfolder in ${folder.name}`}
                title="New subfolder"
                onClick={() => openDialog({ kind: 'new', parentId: folder.id, initial: '' })}
              >
                <NewSubfolderIcon />
              </button>
            )}
            {!folder.is_system && folder.id !== GENERAL && (
              <>
                <button
                  aria-label={`Rename ${folder.name}`}
                  title="Rename"
                  onClick={() =>
                    openDialog({
                      kind: 'rename',
                      parentId: null,
                      folderId: folder.id,
                      initial: folder.name,
                    })
                  }
                >
                  ✎
                </button>
                <button
                  aria-label={`Delete ${folder.name}`}
                  title="Delete"
                  onClick={() => setDeleting(folder)}
                >
                  🗑
                </button>
              </>
            )}
          </span>
        </div>
        {isOpen && hasChildren && (
          <ul className="tree">{children.map((c) => renderFolder(c, depth + 1))}</ul>
        )}
      </li>
    );
  };

  const roots = childrenOf.get(null) ?? [];
  const toBeFiled = roots.find((f) => f.id === TO_BE_FILED);
  const vaultFolder = roots.find((f) => f.id === VAULT);
  const otherRoots = roots.filter((f) => f.id !== TO_BE_FILED && f.id !== VAULT);

  return (
    <>
      {/* Dropping a folder anywhere in the pane that is not another row moves
          it to the top level. */}
      <div
        ref={foldersRef}
        className={`folders-pane${dragOverId === ROOT_DROP ? ' drop-target' : ''}`}
        data-drop-folder={ROOT_DROP}
      >
        <div className="tree-header">
          <span>Folders</span>
          <span style={{ display: 'flex', gap: '0.25rem' }}>
            <button
              className="icon-btn"
              aria-label="New folder"
              title="New folder"
              onClick={() => openDialog({ kind: 'new', parentId: null, initial: '' })}
            >
              +
            </button>
            <button
              className="icon-btn"
              aria-label="Ask everything"
              title="Ask everything (Ctrl+K)"
              onClick={() => openAsk(true)}
            >
              <ChatIcon />
            </button>
          </span>
        </div>
        <ul className="tree">
          <li>
            <div className={`tree-row${selectedFolderId === null ? ' selected' : ''}`}>
              <span className="tree-toggle" aria-hidden="true" />
              <button className="folder-name" onClick={() => void selectFolder(null)}>
                All notes
              </button>
            </div>
          </li>
          {toBeFiled && renderFolder(toBeFiled, 0)}
          {otherRoots.map((f) => renderFolder(f, 0))}
          {vaultFolder && <li className="tree-divider" aria-hidden="true" />}
          {vaultFolder && renderFolder(vaultFolder, 0)}
        </ul>
      </div>
      <div className="tags-pane" ref={tagsRef}>
        <div className="tree-header">
          <span>Tags</span>
        </div>
        <div className="tag-chips">
          {tags.length === 0 && (
            <span className="tags-empty">Tags you add to notes appear here.</span>
          )}
          {tags.map((tag) => (
            <span
              key={tag.id}
              data-tag-id={tag.id}
              className={`tag-chip${selectedTagId === tag.id ? ' selected' : ''}`}
            >
              <button onClick={() => void selectTag(selectedTagId === tag.id ? null : tag.id)}>
                {tag.name}
              </button>
              <button aria-label={`Delete tag ${tag.name}`} onClick={() => void deleteTag(tag.id)}>
                ✕
              </button>
            </span>
          ))}
        </div>
      </div>

      {exporting && (
        <ExportFolderDialog
          folderId={exporting.id}
          folderName={exporting.name}
          onClose={() => setExporting(null)}
        />
      )}
      {importing && <ImportDialog folderId={importing.id} onClose={() => setImporting(null)} />}
      {deletingTag && (
        <ConfirmDialog
          title={`Delete the tag “${deletingTag.name}”?`}
          message="It is taken off every note that has it. The notes themselves stay."
          confirmLabel="Delete tag"
          danger
          onConfirm={() => void deleteTag(deletingTag.id).catch(warn)}
          onClose={() => setDeletingTag(null)}
        />
      )}
      {dialog && (
        <Dialog
          title={dialog.kind === 'new' ? 'New folder' : 'Rename folder'}
          onClose={() => setDialog(null)}
        >
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void submitDialog();
            }}
          >
            <div className="field">
              <label htmlFor="folder-name">Name</label>
              <input
                id="folder-name"
                value={dialogName}
                onChange={(e) => setDialogName(e.target.value)}
              />
              {error && <span className="form-error">{error}</span>}
            </div>
            <div className="form-actions">
              <button type="submit" className="primary-btn">
                {dialog.kind === 'new' ? 'Create' : 'Rename'}
              </button>
              <button
                type="button"
                className="ghost-btn"
                data-close
                onClick={() => setDialog(null)}
              >
                Cancel
              </button>
            </div>
          </form>
        </Dialog>
      )}

      {deleting && (
        <ConfirmDialog
          title={`Delete ${deleting.name}?`}
          message="Its notes move to To Be Filed and its subfolders move up one level. Nothing is deleted."
          confirmLabel="Delete folder"
          danger
          onConfirm={() => void deleteFolder(deleting.id)}
          onClose={() => setDeleting(null)}
        />
      )}
    </>
  );
}

export { TO_BE_FILED };
