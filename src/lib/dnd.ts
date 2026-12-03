// In-app drag and drop (notes, sources, and folders onto folders, genres, or
// subjects), built on pointer events.
//
// Why not HTML5 `draggable`: Tauri's native file-drop handler is enabled on
// the window (it is what hands us real file paths for OS drops), and on
// Windows WebView2 it swallows every HTML5 drag inside the page — `dragstart`
// fires but `dragover`/`drop` never reach the DOM. Pointer events are
// unaffected, so internal moves use them and OS file drops keep using
// `onDragDropEvent`.
//
// Drop targets carry `data-drop-folder="<id>"`, `data-drop-genre="<id>"`,
// or `data-drop-subject="<id>"`.

import type { PointerEvent as ReactPointerEvent } from 'react';
import { create } from 'zustand';
import type { Folder } from '@/lib/types';
import { useNotesStore, VAULT } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

export const ROOT_DROP = '__root__';
export const DROP_ATTR = 'data-drop-folder';
export const GENRE_DROP_ATTR = 'data-drop-genre';
export const SUBJECT_DROP_ATTR = 'data-drop-subject';

export type DragKind = 'note' | 'source' | 'folder';

export interface DragItem {
  kind: DragKind;
  id: string;
  label: string;
  /** Where it lives now: a note/source's folder, or a folder's parent (null = top level). */
  fromId: string | null;
  /** Several selected notes/sources dragged together (this item among them). */
  group?: DragItem[];
}

export type DropTarget =
  { kind: 'folder'; id: string } | { kind: 'genre'; id: string } | { kind: 'subject'; id: string };

/** Everything a drag carries: the group, or the one item. */
export function dragMembers(item: DragItem): DragItem[] {
  return item.group && item.group.length > 0 ? item.group : [item];
}

interface DndState {
  item: DragItem | null;
  x: number;
  y: number;
  /** The valid folder drop target under the pointer (folder id or ROOT_DROP). */
  overId: string | null;
  /** Any valid drop target (folder, genre, or subject) under the pointer. */
  overTarget: DropTarget | null;
  fileHover: { folderId: string | null } | null;
  revealFolderId: string | null;
}

export const useDndStore = create<DndState>(() => ({
  item: null,
  x: 0,
  y: 0,
  overId: null,
  overTarget: null,
  fileHover: null,
  revealFolderId: null,
}));

export function isInside(folders: Folder[], candidate: string, ancestor: string): boolean {
  const byId = new Map(folders.map((f) => [f.id, f]));
  const seen = new Set<string>();
  let current: string | null = candidate;
  while (current && !seen.has(current)) {
    if (current === ancestor) return true;
    seen.add(current);
    current = byId.get(current)?.parent_id ?? null;
  }
  return false;
}

/** Whether `item` may drop onto a folder `targetId`. */
export function canDrop(item: DragItem, targetId: string, folders: Folder[]): boolean {
  if (item.group && item.group.length > 1) {
    const members = item.group.map((m) => ({ ...m, group: undefined }));
    return (
      members.every(
        (m) => m.kind !== 'folder' && (m.fromId === targetId || canDrop(m, targetId, folders))
      ) && members.some((m) => m.fromId !== targetId)
    );
  }
  if (targetId === ROOT_DROP) return item.kind === 'folder' && item.fromId !== null;
  if (!folders.some((f) => f.id === targetId)) return false;
  if (targetId === VAULT && item.kind !== 'note') return false;
  if (item.kind === 'folder') {
    return targetId !== item.fromId && !isInside(folders, targetId, item.id);
  }
  return targetId !== item.fromId;
}

/** Whether `item` may drop onto a genre or subject target (non-vault notes/sources only). */
export function canDropTaxonomy(item: DragItem): boolean {
  return dragMembers(item).every((m) => m.kind !== 'folder' && m.fromId !== VAULT);
}

/** Folders a folder may be moved under (the keyboard-operable path). */
export function validParents(folder: Folder, folders: Folder[]): Folder[] {
  const item: DragItem = {
    kind: 'folder',
    id: folder.id,
    label: folder.name,
    fromId: folder.parent_id,
  };
  return folders.filter((f) => canDrop(item, f.id, folders));
}

function dropElementAt(x: number, y: number): { target: DropTarget } | null {
  const el = document.elementFromPoint(x, y);
  if (!el) return null;
  const genreEl = el.closest(`[${GENRE_DROP_ATTR}]`) as HTMLElement | null;
  if (genreEl) {
    const id = genreEl.getAttribute(GENRE_DROP_ATTR);
    if (id) return { target: { kind: 'genre', id } };
  }
  const subjectEl = el.closest(`[${SUBJECT_DROP_ATTR}]`) as HTMLElement | null;
  if (subjectEl) {
    const id = subjectEl.getAttribute(SUBJECT_DROP_ATTR);
    if (id) return { target: { kind: 'subject', id } };
  }
  const folderEl = el.closest(`[${DROP_ATTR}]`) as HTMLElement | null;
  const id = folderEl?.getAttribute(DROP_ATTR) ?? null;
  return id ? { target: { kind: 'folder', id } } : null;
}

/** The folder row under a point in CSS pixels, ignoring the top-level zone. */
export function folderIdAtPoint(x: number, y: number): string | null {
  const el = document.elementFromPoint(x, y);
  const id = (el?.closest(`[${DROP_ATTR}]`) as HTMLElement | null)?.getAttribute(DROP_ATTR) ?? null;
  return id && id !== ROOT_DROP ? id : null;
}

/** Tauri reports OS-drop positions in physical pixels. */
export function folderIdAtPhysicalPoint(x: number, y: number): string | null {
  const ratio = window.devicePixelRatio || 1;
  return folderIdAtPoint(x / ratio, y / ratio);
}

export async function moveItemsTo(items: DragItem[], targetId: string): Promise<void> {
  if (items.length === 0) return;
  await performDrop(items.length > 1 ? { ...items[0], group: items } : items[0], {
    kind: 'folder',
    id: targetId,
  });
}

async function performDrop(item: DragItem, target: DropTarget): Promise<void> {
  const store = useNotesStore.getState();

  if (target.kind === 'genre' || target.kind === 'subject') {
    if (!canDropTaxonomy(item)) return;
    const members = dragMembers(item);
    try {
      for (const m of members) {
        if (m.kind === 'folder') continue;
        if (target.kind === 'genre') {
          await store.setItemGenre(m.kind, m.id, target.id);
        } else {
          await store.addItemSubject(m.kind, m.id, target.id);
        }
      }
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
    return;
  }

  const targetId = target.id;
  if (item.group && item.group.length > 1) {
    try {
      const moving = item.group.filter((m) => m.fromId !== targetId);
      const notes = moving.filter((m) => m.kind === 'note');
      if (targetId === VAULT) {
        useNotesStore.setState({
          pendingVaultMove: {
            ids: notes.map((n) => n.id),
            title: notes.length === 1 ? notes[0].label : `${notes.length} notes`,
          },
        });
        return;
      }
      for (const m of moving) {
        if (m.kind === 'note') await store.moveNoteTo(m.id, targetId);
        else if (m.kind === 'source') await store.moveSourceTo(m.id, targetId);
      }
      useDndStore.setState({ revealFolderId: targetId });
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
    return;
  }
  try {
    if (item.kind === 'note')
      await store.requestMoveNote(item.id, item.label, item.fromId ?? '', targetId);
    else if (item.kind === 'source') await store.moveSourceTo(item.id, targetId);
    else await store.moveFolder(item.id, targetId === ROOT_DROP ? null : targetId);
    if (targetId !== ROOT_DROP) useDndStore.setState({ revealFolderId: targetId });
  } catch (e) {
    useToastStore.getState().show(String(e), 'warn');
  }
}

const DRAG_THRESHOLD_PX = 5;
const EDGE_ZONE_PX = 32;
const EDGE_SCROLL_PX = 12;

function autoScroll(x: number, y: number) {
  const el = document.querySelector<HTMLElement>('.folders-pane .tree');
  if (!el) return;
  const r = el.getBoundingClientRect();
  if (x < r.left || x > r.right) return;
  if (y >= r.top - EDGE_ZONE_PX && y < r.top + EDGE_ZONE_PX) el.scrollTop -= EDGE_SCROLL_PX;
  else if (y > r.bottom - EDGE_ZONE_PX && y <= r.bottom + EDGE_ZONE_PX)
    el.scrollTop += EDGE_SCROLL_PX;
}

export function beginPointerDrag(e: ReactPointerEvent<HTMLElement>, item: DragItem): void {
  if (e.button !== 0 || e.pointerType === 'touch') return;
  const startX = e.clientX;
  const startY = e.clientY;
  let active = false;
  let x = startX;
  let y = startY;
  let raf = 0;

  const refresh = () => {
    const found = dropElementAt(x, y);
    const folders = useNotesStore.getState().folders;
    let overTarget: DropTarget | null = null;
    let overId: string | null = null;
    if (found) {
      if (found.target.kind === 'folder') {
        if (canDrop(item, found.target.id, folders)) {
          overTarget = found.target;
          overId = found.target.id;
        }
      } else if (canDropTaxonomy(item)) {
        overTarget = found.target;
      }
    }
    useDndStore.setState({ x, y, overId, overTarget });
  };

  const tick = () => {
    autoScroll(x, y);
    refresh();
    raf = requestAnimationFrame(tick);
  };

  const onMove = (ev: PointerEvent) => {
    x = ev.clientX;
    y = ev.clientY;
    if (!active) {
      if (Math.hypot(x - startX, y - startY) < DRAG_THRESHOLD_PX) return;
      active = true;
      document.documentElement.classList.add('is-dragging');
      window.getSelection()?.removeAllRanges();
      useDndStore.setState({ item, x, y, overId: null, overTarget: null });
      raf = requestAnimationFrame(tick);
    }
  };

  const end = (commit: boolean) => {
    window.removeEventListener('pointermove', onMove, true);
    window.removeEventListener('pointerup', onUp, true);
    window.removeEventListener('pointercancel', onCancel, true);
    window.removeEventListener('keydown', onKey, true);
    window.removeEventListener('blur', onCancel);
    cancelAnimationFrame(raf);
    if (!active) return;
    const { overTarget } = useDndStore.getState();
    document.documentElement.classList.remove('is-dragging');
    useDndStore.setState({ item: null, overId: null, overTarget: null });
    const swallow = (ev: Event) => {
      ev.stopPropagation();
      ev.preventDefault();
    };
    window.addEventListener('click', swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener('click', swallow, true), 100);
    if (commit && overTarget) void performDrop(item, overTarget);
  };

  const onUp = () => end(true);
  const onCancel = () => end(false);
  const onKey = (ev: KeyboardEvent) => {
    if (ev.key === 'Escape') {
      ev.preventDefault();
      end(false);
    }
  };

  window.addEventListener('pointermove', onMove, true);
  window.addEventListener('pointerup', onUp, true);
  window.addEventListener('pointercancel', onCancel, true);
  window.addEventListener('keydown', onKey, true);
  window.addEventListener('blur', onCancel);
}
