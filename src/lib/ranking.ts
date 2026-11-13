/** `ids` with the item at `index` moved by `delta` places (-1 = up, +1 = down).
    Out of range leaves it where it is. Never mutates its input. */
export function moveRanked(ids: string[], index: number, delta: number): string[] {
  const to = index + delta;
  if (index < 0 || index >= ids.length || to < 0 || to >= ids.length) return ids;
  const next = [...ids];
  const [item] = next.splice(index, 1);
  next.splice(to, 0, item);
  return next;
}
