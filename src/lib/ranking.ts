/** Where a dragged item ends up if dropped at height `y`: `mids` are the
    vertical centres of the items in order, `from` is the dragged item's index.
    The result is its final index in the new order. */
export function dropIndex(mids: number[], from: number, y: number): number {
  // How many centres lie above the pointer is the insertion slot (0..n)...
  const slot = mids.filter((mid) => mid < y).length;
  // ...which, once the dragged item is lifted out, is one less past its own place.
  const to = slot > from ? slot - 1 : slot;
  return Math.max(0, Math.min(mids.length - 1, to));
}

/** `ids` with the item at `from` moved so it sits at index `to`. */
export function moveToIndex(ids: string[], from: number, to: number): string[] {
  if (from < 0 || from >= ids.length || to < 0 || to >= ids.length || from === to) return ids;
  const next = [...ids];
  const [item] = next.splice(from, 1);
  next.splice(to, 0, item);
  return next;
}
