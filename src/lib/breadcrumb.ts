import type { Folder } from '@/lib/types';

export interface Crumb {
  /** The folder this crumb opens, or null for the final, current item (the note). */
  folderId: string | null;
  label: string;
}

/** `Folder > Subfolder > Title`: the folders from the top down to the one that
    holds the item, then the item itself. Each folder crumb carries the folder
    to open when it is clicked. */
export function breadcrumbFor(
  folders: Folder[],
  folderId: string | null,
  title: string | null
): Crumb[] {
  const trail: Crumb[] = [];
  const seen = new Set<string>();
  let cursor = folderId ? (folders.find((f) => f.id === folderId) ?? null) : null;
  while (cursor && !seen.has(cursor.id)) {
    seen.add(cursor.id);
    trail.unshift({ folderId: cursor.id, label: cursor.name });
    cursor = cursor.parent_id ? (folders.find((f) => f.id === cursor!.parent_id) ?? null) : null;
  }
  if (title !== null) trail.push({ folderId: null, label: title.trim() || 'Untitled' });
  return trail;
}
