// In-app drag and drop (notes, sources and folders), built on pointer events.
//
// Why not HTML5 `draggable`: Tauri's native file-drop handler is enabled on
// the window (it is what hands us real file paths for OS drops), and on
// Windows WebView2 it swallows every HTML5 drag inside the page — `dragstart`
// fires but `dragover`/`drop` never reach the DOM. Pointer events are
// unaffected, so internal moves use them and OS file drops keep using
// `onDragDropEvent`.
//
// Drop targets are plain elements carrying `data-drop-folder="<folder id>"`;
// the top-level drop zone carries `data-drop-folder="__root__"`.

import type { PointerEvent as ReactPointerEvent } from 'react';
import { create } from 'zustand';
import type { Folder } from '@/lib/types';
import { TO_BE_FILED, useNotesStore, VAULT } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

export const ROOT_DROP = '__root__';
export const DROP_ATTR = 'data-drop-folder';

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

/** Everything a drag carries: the group, or the one item. */
export function dragMembers(item: DragItem): DragItem[] {
  return item.group && item.group.length > 0 ? item.group : [item];
}

interface DndState {
  /** The item being dragged, once the pointer has moved past the threshold. */
  item: DragItem | null;
  x: number;
  y: number;
  /** The valid drop target under the pointer (folder id or ROOT_DROP). */
  overId: string | null;
  /** An OS file drag is over the window; `folderId` is the folder row under it, if any. */
  fileHover: { folderId: string | null } | null;
  /** A folder the tree should reveal (expand to) after a drop. */
  revealFolderId: string | null;
}

export const useDndStore = create<DndState>(() => ({
  item: null,
  x: 0,
  y: 0,
  overId: null,
  fileHover: null,
  revealFolderId: null,
}));

/** Whether `candidate` sits at or below `ancestor` in the folder tree. */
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

/** The rules for what may be dropped where. The backend re-checks them. */
export function canDrop(item: DragItem, targetId: string, folders: Folder[]): boolean {
  if (item.group && item.group.length > 1) {
    // A group lands only where every member may go, and somewhere at least
    // one of them is not already.
    const members = item.group.map((m) => ({ ...m, group: undefined }));
    return (
      members.every(
        (m) => m.kind !== 'folder' && (m.fromId === targetId || canDrop(m, targetId, folders))
      ) && members.some((m) => m.fromId !== targetId)
    );
  }
  if (targetId === ROOT_DROP) return item.kind === 'folder' && item.fromId !== null;
  if (!folders.some((f) => f.id === targetId)) return false;
  // The vault holds notes and nothing else.
  if (targetId === VAULT && item.kind !== 'note') return false;
  if (item.kind === 'folder') {
    return (
      targetId !== TO_BE_FILED && // the inbox has no subfolders
      targetId !== item.fromId && // already its parent
      !isInside(folders, targetId, item.id) // not into itself or its own subtree
    );
  }
  return targetId !== item.fromId;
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

function dropTargetAt(x: number, y: number): HTMLElement | null {
  const el = document.elementFromPoint(x, y);
  return (el?.closest(`[${DROP_ATTR}]`) as HTMLElement | null) ?? null;
}

/** The folder row under a point in CSS pixels, ignoring the top-level zone. */
export function folderIdAtPoint(x: number, y: number): string | null {
  const id = dropTargetAt(x, y)?.getAttribute(DROP_ATTR) ?? null;
  return id && id !== ROOT_DROP ? id : null;
}

/** Tauri reports OS-drop positions in physical pixels. */
export function folderIdAtPhysicalPoint(x: number, y: number): string | null {
  const ratio = window.devicePixelRatio || 1;
  return folderIdAtPoint(x / ratio, y / ratio);
}

/** Move list rows to a folder exactly as dropping them there would (the
    vault asks first, once; a move that changes nothing is skipped). */
export async function moveItemsTo(items: DragItem[], targetId: string): Promise<void> {
  if (items.length === 0) return;
  await performDrop(items.length > 1 ? { ...items[0], group: items } : items[0], targetId);
}

async function performDrop(item: DragItem, targetId: string): Promise<void> {
  const store = useNotesStore.getState();
  if (item.group && item.group.length > 1) {
    try {
      const moving = item.group.filter((m) => m.fromId !== targetId);
      const notes = moving.filter((m) => m.kind === 'note');
      if (targetId === VAULT) {
        // One question for the whole group (only notes can go there).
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

/** Scroll the folder tree when the pointer hovers near its top or bottom edge. */
function autoScroll(x: number, y: number) {
  const el = document.querySelector<HTMLElement>('.folders-pane .tree');
  if (!el) return;
  const r = el.getBoundingClientRect();
  if (x < r.left || x > r.right) return;
  if (y >= r.top - EDGE_ZONE_PX && y < r.top + EDGE_ZONE_PX) el.scrollTop -= EDGE_SCROLL_PX;
  else if (y > r.bottom - EDGE_ZONE_PX && y <= r.bottom + EDGE_ZONE_PX)
    el.scrollTop += EDGE_SCROLL_PX;
}

/**
 * Start tracking a possible drag from a pointer-down. Nothing happens until
 * the pointer travels past a small threshold, so plain clicks are untouched;
 * after a real drag the trailing click is swallowed so it cannot open the row.
 * Escape, losing focus or a cancelled pointer abandons the drag.
 */
export function beginPointerDrag(e: ReactPointerEvent<HTMLElement>, item: DragItem): void {
  if (e.button !== 0 || e.pointerType === 'touch') return;
  const startX = e.clientX;
  const startY = e.clientY;
  let active = false;
  let x = startX;
  let y = startY;
  let raf = 0;

  const refresh = () => {
    const targetId = dropTargetAt(x, y)?.getAttribute(DROP_ATTR) ?? null;
    const folders = useNotesStore.getState().folders;
    const overId = targetId && canDrop(item, targetId, folders) ? targetId : null;
    useDndStore.setState({ x, y, overId });
  };

  // Hit-testing every frame (not just on pointer moves) keeps the highlight
  // right while the tree auto-scrolls under a stationary pointer.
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
      useDndStore.setState({ item, x, y, overId: null });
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
    const { overId } = useDndStore.getState();
    document.documentElement.classList.remove('is-dragging');
    useDndStore.setState({ item: null, overId: null });
    // The click that follows this pointer-up must not activate the row.
    const swallow = (ev: Event) => {
      ev.stopPropagation();
      ev.preventDefault();
    };
    window.addEventListener('click', swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener('click', swallow, true), 100);
    if (commit && overId) void performDrop(item, overId);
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
