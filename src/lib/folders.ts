import type { Folder } from './types';

/** A folder's full path ("Work / Clients / Acme"). */
export function folderPath(folders: Folder[], id: string): string {
  const names: string[] = [];
  const seen = new Set<string>();
  for (let f = folders.find((x) => x.id === id); f && !seen.has(f.id);) {
    seen.add(f.id);
    names.unshift(f.name);
    const parent = f.parent_id;
    f = parent ? folders.find((x) => x.id === parent) : undefined;
  }
  return names.join(' / ') || 'Unknown';
}
