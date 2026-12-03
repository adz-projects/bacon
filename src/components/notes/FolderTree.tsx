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
import { useNotesStore, GENERAL, VAULT, type SidebarMode } from '@/stores/notesStore';
import { useVaultStore } from '@/stores/vaultStore';
import { beginPointerDrag, ROOT_DROP, useDndStore } from '@/lib/dnd';
import type { Folder, SidebarSubject, SmartView } from '@/lib/types';

interface FolderDialog {
  kind: 'new' | 'rename';
  parentId: string | null;
  folderId?: string;
  initial: string;
}

type SubjectDialog =
  | { kind: 'new' }
  | { kind: 'rename'; subject: SidebarSubject }
  | { kind: 'description'; subject: SidebarSubject }
  | { kind: 'merge'; subject: SidebarSubject };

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
  const sidebarMode = useNotesStore((s) => s.sidebarMode);
  const setSidebarMode = useNotesStore((s) => s.setSidebarMode);
  const sidebarTaxonomy = useNotesStore((s) => s.sidebarTaxonomy);
  const smartViews = useNotesStore((s) => s.smartViews);
  const filter = useNotesStore((s) => s.filter);
  const setFilter = useNotesStore((s) => s.setFilter);
  const clearFilter = useNotesStore((s) => s.clearFilter);
  const applySmartView = useNotesStore((s) => s.applySmartView);
  const deleteSmartView = useNotesStore((s) => s.deleteSmartView);
  const selectedFolderId = useNotesStore((s) => s.selectedFolderId);
  const selectFolder = useNotesStore((s) => s.selectFolder);
  const createFolder = useNotesStore((s) => s.createFolder);
  const renameFolder = useNotesStore((s) => s.renameFolder);
  const deleteFolder = useNotesStore((s) => s.deleteFolder);
  const createSubject = useNotesStore((s) => s.createSubject);
  const renameSubject = useNotesStore((s) => s.renameSubject);
  const updateSubjectDescription = useNotesStore((s) => s.updateSubjectDescription);
  const deleteSubject = useNotesStore((s) => s.deleteSubject);
  const mergeSubjects = useNotesStore((s) => s.mergeSubjects);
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
  const [viewsOpen, setViewsOpen] = useState(true);
  const [dialog, setDialog] = useState<FolderDialog | null>(null);
  const [dialogName, setDialogName] = useState('');
  const [deleting, setDeleting] = useState<Folder | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [exporting, setExporting] = useState<Folder | null>(null);
  const [importing, setImporting] = useState<Folder | null>(null);

  const [subjectDialog, setSubjectDialog] = useState<SubjectDialog | null>(null);
  const [subjectInput, setSubjectInput] = useState('');
  const [mergeTargetId, setMergeTargetId] = useState('');
  const [subjectError, setSubjectError] = useState<string | null>(null);
  const [deletingSubject, setDeletingSubject] = useState<SidebarSubject | null>(null);

  const dragOverId = useDndStore((s) => s.overId);
  const overTarget = useDndStore((s) => s.overTarget);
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

  const submitSubjectDialog = async () => {
    if (!subjectDialog) return;
    setSubjectError(null);
    try {
      if (subjectDialog.kind === 'new') {
        await createSubject(subjectInput, null);
      } else if (subjectDialog.kind === 'rename') {
        await renameSubject(subjectDialog.subject.id, subjectInput);
      } else if (subjectDialog.kind === 'description') {
        await updateSubjectDescription(subjectDialog.subject.id, subjectInput);
      } else if (subjectDialog.kind === 'merge') {
        if (!mergeTargetId) return;
        await mergeSubjects(subjectDialog.subject.id, mergeTargetId);
      }
      setSubjectDialog(null);
    } catch (e) {
      setSubjectError(String(e));
    }
  };

  const toggleExpand = (id: string) =>
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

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

  useEffect(() => {
    if (!dragOverId || dragOverId === ROOT_DROP || expanded.has(dragOverId)) return;
    if (!(childrenOf.get(dragOverId)?.length ?? 0)) return;
    const timer = setTimeout(() => {
      setExpanded((prev) => new Set(prev).add(dragOverId));
    }, HOVER_EXPAND_MS);
    return () => clearTimeout(timer);
  }, [dragOverId, expanded, childrenOf]);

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

  const sidebarRef = useRef<HTMLDivElement>(null);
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

  useContextMenu(sidebarRef, (ctx) => {
    const viewId = ctx.target.closest<HTMLElement>('[data-smart-view-id]')?.dataset.smartViewId;
    if (viewId) {
      const view = smartViews.find((v) => v.id === viewId);
      if (!view) return null;
      return {
        groups: [
          [item('Open view', () => void applySmartView(view))],
          [item('Delete view', () => void deleteSmartView(view.id).catch(warn), true)],
        ],
        clipboard: false,
        selectAll: false,
      };
    }

    const subjId = ctx.target.closest<HTMLElement>('[data-subject-id]')?.dataset.subjectId;
    if (subjId) {
      const subj = sidebarTaxonomy?.subjects.find((s) => s.id === subjId);
      if (!subj) return null;
      const others = (sidebarTaxonomy?.subjects ?? []).filter((s) => s.id !== subj.id);
      return {
        groups: [
          [
            item(
              'Show notes',
              () =>
                void setFilter({
                  genre_id: null,
                  folder_id: null,
                  needs_look: false,
                  subject_ids: [subj.id],
                })
            ),
          ],
          [
            item('Rename…', () => {
              setSubjectInput(subj.name);
              setSubjectError(null);
              setSubjectDialog({ kind: 'rename', subject: subj });
            }),
            item('Edit description…', () => {
              setSubjectInput(subj.description);
              setSubjectError(null);
              setSubjectDialog({ kind: 'description', subject: subj });
            }),
            ...(others.length > 0
              ? [
                  item('Merge into…', () => {
                    setMergeTargetId(others[0].id);
                    setSubjectError(null);
                    setSubjectDialog({ kind: 'merge', subject: subj });
                  }),
                ]
              : []),
          ],
          [item('Delete subject…', () => setDeletingSubject(subj), true)],
        ],
        clipboard: false,
        selectAll: false,
      };
    }

    const id = ctx.target.closest<HTMLElement>('[data-folder-id]')?.dataset.folderId;
    const folder = id ? folders.find((f) => f.id === id) : undefined;
    if (!folder) return null;
    const newNote = item('New note here', () => {
      void selectFolder(folder.id)
        .then(() => useNotesStore.getState().createNote(folder.id === GENERAL ? null : folder.id))
        .catch(warn);
    });
    if (folder.id === VAULT) return { groups: [[newNote]], clipboard: false, selectAll: false };
    const groups: MenuEntry[][] = [
      [
        newNote,
        item('New subfolder…', () => openDialog({ kind: 'new', parentId: folder.id, initial: '' })),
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

  const renderFolder = (folder: Folder, depth: number) => {
    const children = childrenOf.get(folder.id) ?? [];
    const hasChildren = children.length > 0;
    const isOpen = expanded.has(folder.id);
    const rowClass =
      `tree-row${selectedFolderId === folder.id && !filter.genre_id && filter.subject_ids.length === 0 && !filter.needs_look ? ' selected' : ''}` +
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
            title={folder.id === VAULT ? vaultTitle : folder.name}
          >
            {folder.id === VAULT && <LockIcon closed={!!vault?.encrypted} />}
            {folder.name}
          </button>
          <span className="row-actions">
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
            {folder.id !== VAULT && (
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
  const generalFolder = roots.find((f) => f.id === GENERAL);
  const vaultFolder = roots.find((f) => f.id === VAULT);
  const otherRoots = roots.filter((f) => f.id !== GENERAL && f.id !== VAULT);
  const isAllNotes =
    selectedFolderId === null &&
    !filter.genre_id &&
    filter.subject_ids.length === 0 &&
    !filter.needs_look;
  const needsLookCount = sidebarTaxonomy?.needs_look_count ?? 0;

  return (
    <>
      <div
        ref={sidebarRef}
        className={`folders-pane${sidebarMode === 'folders' && dragOverId === ROOT_DROP ? ' drop-target' : ''}`}
        data-drop-folder={sidebarMode === 'folders' ? ROOT_DROP : undefined}
      >
        {/* 3-mode switcher: Genre | Subject | Folders */}
        <div className="sidebar-mode-bar" role="tablist" aria-label="Browse by">
          {(['genre', 'subject', 'folders'] as SidebarMode[]).map((mode) => (
            <button
              key={mode}
              type="button"
              role="tab"
              aria-selected={sidebarMode === mode}
              className={`sidebar-mode-tab${sidebarMode === mode ? ' active' : ''}`}
              onClick={() => setSidebarMode(mode)}
            >
              {mode === 'genre' ? 'Genre' : mode === 'subject' ? 'Subject' : 'Folders'}
            </button>
          ))}
        </div>

        <div className="tree-header">
          <span>
            {sidebarMode === 'genre'
              ? 'Genres'
              : sidebarMode === 'subject'
                ? 'Subjects'
                : 'Folders'}
          </span>
          <span style={{ display: 'flex', gap: '0.25rem' }}>
            {sidebarMode === 'folders' && (
              <button
                className="icon-btn"
                aria-label="New folder"
                title="New folder"
                onClick={() => openDialog({ kind: 'new', parentId: null, initial: '' })}
              >
                +
              </button>
            )}
            {sidebarMode === 'subject' && (
              <button
                className="icon-btn"
                aria-label="New subject"
                title="New subject"
                onClick={() => {
                  setSubjectInput('');
                  setSubjectError(null);
                  setSubjectDialog({ kind: 'new' });
                }}
              >
                +
              </button>
            )}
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
          {/* Needs a look applies to Genre & Subject views; Folders omits it */}
          {sidebarMode !== 'folders' && (
            <li>
              <div className={`tree-row needs-look-row${filter.needs_look ? ' selected' : ''}`}>
                <span className="tree-toggle" aria-hidden="true" />
                <button
                  className="folder-name"
                  onClick={() =>
                    void setFilter({
                      genre_id: null,
                      schema_type: null,
                      subject_ids: [],
                      folder_id: null,
                      needs_look: true,
                    })
                  }
                >
                  <span>Needs a look</span>
                  {needsLookCount > 0 && <span className="tree-count">{needsLookCount}</span>}
                </button>
              </div>
            </li>
          )}
          <li>
            <div className={`tree-row${isAllNotes ? ' selected' : ''}`}>
              <span className="tree-toggle" aria-hidden="true" />
              <button className="folder-name" onClick={() => void clearFilter()}>
                All notes
              </button>
            </div>
          </li>

          {sidebarMode === 'genre' && (
            <>
              {(sidebarTaxonomy?.genres ?? []).length === 0 && (
                <li className="sidebar-empty-hint">
                  Genres with notes appear here automatically or as you set them.
                </li>
              )}
              {(sidebarTaxonomy?.genres ?? []).map((g) => {
                const key = `g:${g.id}`;
                const isOpen = expanded.has(key);
                const isDrop = overTarget?.kind === 'genre' && overTarget.id === g.id;
                const isSelected = filter.genre_id === g.id && filter.subject_ids.length === 0;
                return (
                  <li key={g.id}>
                    <div
                      className={`tree-row${isSelected ? ' selected' : ''}${isDrop ? ' drop-target' : ''}`}
                      data-drop-genre={g.id}
                    >
                      {g.subjects.length > 0 ? (
                        <button
                          className="tree-toggle"
                          aria-label={isOpen ? `Collapse ${g.name}` : `Expand ${g.name}`}
                          onClick={() => toggleExpand(key)}
                        >
                          {isOpen ? '−' : '+'}
                        </button>
                      ) : (
                        <span className="tree-toggle" aria-hidden="true" />
                      )}
                      <button
                        className="folder-name"
                        onClick={() =>
                          void setFilter({
                            genre_id: g.id,
                            schema_type: null,
                            subject_ids: [],
                            folder_id: null,
                            needs_look: false,
                          })
                        }
                      >
                        <span>{g.name}</span>
                        <span className="tree-count">{g.count}</span>
                      </button>
                    </div>
                    {isOpen && g.subjects.length > 0 && (
                      <ul className="tree">
                        {g.subjects.map((sub) => {
                          const subDrop =
                            overTarget?.kind === 'subject' && overTarget.id === sub.id;
                          const subSel =
                            filter.genre_id === g.id && filter.subject_ids.includes(sub.id);
                          return (
                            <li key={sub.id}>
                              <div
                                className={`tree-row${subSel ? ' selected' : ''}${subDrop ? ' drop-target' : ''}`}
                                style={{ paddingLeft: '1.3rem' }}
                                data-drop-subject={sub.id}
                              >
                                <span className="tree-toggle" aria-hidden="true" />
                                <button
                                  className="folder-name"
                                  onClick={() =>
                                    void setFilter({
                                      genre_id: g.id,
                                      schema_type: null,
                                      subject_ids: [sub.id],
                                      folder_id: null,
                                      needs_look: false,
                                    })
                                  }
                                >
                                  <span>{sub.name}</span>
                                  <span className="tree-count">{sub.count}</span>
                                </button>
                              </div>
                            </li>
                          );
                        })}
                      </ul>
                    )}
                  </li>
                );
              })}
            </>
          )}

          {sidebarMode === 'subject' && (
            <>
              {(sidebarTaxonomy?.subjects ?? []).length === 0 && (
                <li className="sidebar-empty-hint">
                  Subjects appear here as notes are sorted or as you add them.
                </li>
              )}
              {(sidebarTaxonomy?.subjects ?? []).map((s) => {
                const key = `s:${s.id}`;
                const isOpen = expanded.has(key);
                const isDrop = overTarget?.kind === 'subject' && overTarget.id === s.id;
                const isSelected =
                  !filter.genre_id &&
                  filter.subject_ids.length === 1 &&
                  filter.subject_ids[0] === s.id;
                return (
                  <li key={s.id}>
                    <div
                      className={`tree-row${isSelected ? ' selected' : ''}${isDrop ? ' drop-target' : ''}`}
                      data-drop-subject={s.id}
                      data-subject-id={s.id}
                    >
                      {s.genres.length > 0 ? (
                        <button
                          className="tree-toggle"
                          aria-label={isOpen ? `Collapse ${s.name}` : `Expand ${s.name}`}
                          onClick={() => toggleExpand(key)}
                        >
                          {isOpen ? '−' : '+'}
                        </button>
                      ) : (
                        <span className="tree-toggle" aria-hidden="true" />
                      )}
                      <button
                        className="folder-name"
                        title={s.description || s.name}
                        onClick={() =>
                          void setFilter({
                            genre_id: null,
                            schema_type: null,
                            subject_ids: [s.id],
                            folder_id: null,
                            needs_look: false,
                          })
                        }
                      >
                        <span>{s.name}</span>
                        <span className="tree-count">{s.count}</span>
                      </button>
                    </div>
                    {isOpen && s.genres.length > 0 && (
                      <ul className="tree">
                        {s.genres.map((g) => {
                          const gSel =
                            filter.genre_id === g.id && filter.subject_ids.includes(s.id);
                          return (
                            <li key={g.id}>
                              <div
                                className={`tree-row${gSel ? ' selected' : ''}`}
                                style={{ paddingLeft: '1.3rem' }}
                              >
                                <span className="tree-toggle" aria-hidden="true" />
                                <button
                                  className="folder-name"
                                  onClick={() =>
                                    void setFilter({
                                      genre_id: g.id,
                                      schema_type: null,
                                      subject_ids: [s.id],
                                      folder_id: null,
                                      needs_look: false,
                                    })
                                  }
                                >
                                  <span>{g.name}</span>
                                  <span className="tree-count">{g.count}</span>
                                </button>
                              </div>
                            </li>
                          );
                        })}
                      </ul>
                    )}
                  </li>
                );
              })}
            </>
          )}

          {sidebarMode === 'folders' && (
            <>
              {generalFolder && renderFolder(generalFolder, 0)}
              {otherRoots.map((f) => renderFolder(f, 0))}
            </>
          )}

          {vaultFolder && <li className="tree-divider" aria-hidden="true" />}
          {vaultFolder && renderFolder(vaultFolder, 0)}
        </ul>

        {smartViews.length > 0 && (
          <div className="smart-views-pane">
            <button
              type="button"
              className="tree-header smart-views-toggle"
              aria-expanded={viewsOpen}
              onClick={() => setViewsOpen((v) => !v)}
            >
              <span>Saved views</span>
              <span>{viewsOpen ? '−' : '+'}</span>
            </button>
            {viewsOpen && (
              <ul className="tree">
                {smartViews.map((v: SmartView) => (
                  <li key={v.id}>
                    <div className="tree-row" data-smart-view-id={v.id}>
                      <span className="tree-toggle" aria-hidden="true" />
                      <button className="folder-name" onClick={() => void applySmartView(v)}>
                        {v.name}
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </div>

      {exporting && (
        <ExportFolderDialog
          folderId={exporting.id}
          folderName={exporting.name}
          onClose={() => setExporting(null)}
        />
      )}
      {importing && <ImportDialog folderId={importing.id} onClose={() => setImporting(null)} />}
      {deletingSubject && (
        <ConfirmDialog
          title={`Delete subject “${deletingSubject.name}”?`}
          message="It is taken off every note and source that carries it. The notes themselves stay."
          confirmLabel="Delete subject"
          danger
          onConfirm={() => void deleteSubject(deletingSubject.id).catch(warn)}
          onClose={() => setDeletingSubject(null)}
        />
      )}
      {subjectDialog && (
        <Dialog
          title={
            subjectDialog.kind === 'new'
              ? 'New subject'
              : subjectDialog.kind === 'rename'
                ? 'Rename subject'
                : subjectDialog.kind === 'description'
                  ? 'Subject description'
                  : `Merge “${subjectDialog.subject.name}” into…`
          }
          onClose={() => setSubjectDialog(null)}
        >
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void submitSubjectDialog();
            }}
          >
            {subjectDialog.kind === 'merge' ? (
              <div className="field">
                <label htmlFor="merge-target">
                  Target subject (keeps “{subjectDialog.subject.name}” as an alias)
                </label>
                <select
                  id="merge-target"
                  value={mergeTargetId}
                  onChange={(e) => setMergeTargetId(e.target.value)}
                >
                  {(sidebarTaxonomy?.subjects ?? [])
                    .filter((s) => s.id !== subjectDialog.subject.id)
                    .map((s) => (
                      <option key={s.id} value={s.id}>
                        {s.name} ({s.count})
                      </option>
                    ))}
                </select>
              </div>
            ) : (
              <div className="field">
                <label htmlFor="subject-input">
                  {subjectDialog.kind === 'description' ? 'One-line description' : 'Name'}
                </label>
                <input
                  id="subject-input"
                  data-autofocus
                  value={subjectInput}
                  onChange={(e) => setSubjectInput(e.target.value)}
                />
              </div>
            )}
            {subjectError && <span className="form-error">{subjectError}</span>}
            <div className="form-actions">
              <button type="submit" className="primary-btn">
                {subjectDialog.kind === 'merge'
                  ? 'Merge'
                  : subjectDialog.kind === 'new'
                    ? 'Create'
                    : 'Save'}
              </button>
              <button
                type="button"
                className="ghost-btn"
                data-close
                onClick={() => setSubjectDialog(null)}
              >
                Cancel
              </button>
            </div>
          </form>
        </Dialog>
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
                data-autofocus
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
          message="Its notes move to General and its subfolders move up one level. Nothing is deleted."
          confirmLabel="Delete folder"
          danger
          onConfirm={() => void deleteFolder(deleting.id)}
          onClose={() => setDeleting(null)}
        />
      )}
    </>
  );
}
