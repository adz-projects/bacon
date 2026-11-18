/** Click selection in a list, as in a file manager: a plain click selects one
    row, Ctrl/Cmd+click adds or removes a row, Shift+click selects the run
    from the last plainly-clicked (or Ctrl-clicked) row. Rows are keys in
    display order. */
export interface ListSelection {
  selected: Set<string>;
  /** Where a Shift+click run starts from. */
  anchor: string | null;
}

export const EMPTY_SELECTION: ListSelection = { selected: new Set(), anchor: null };

export function clickSelect(
  order: string[],
  current: ListSelection,
  key: string,
  mods: { shift: boolean; toggle: boolean }
): ListSelection {
  if (mods.shift && current.anchor && order.includes(current.anchor)) {
    const a = order.indexOf(current.anchor);
    const b = order.indexOf(key);
    const [lo, hi] = a < b ? [a, b] : [b, a];
    const run = order.slice(lo, hi + 1);
    // Shift+Ctrl adds the run to what is selected; Shift alone replaces it.
    const selected = mods.toggle ? new Set([...current.selected, ...run]) : new Set(run);
    return { selected, anchor: current.anchor };
  }
  if (mods.toggle) {
    const selected = new Set(current.selected);
    if (selected.has(key)) selected.delete(key);
    else selected.add(key);
    return { selected, anchor: key };
  }
  return { selected: new Set([key]), anchor: key };
}

/** Drop rows that are no longer listed (moved away, deleted, filtered out). */
export function pruneSelection(order: string[], current: ListSelection): ListSelection {
  const listed = new Set(order);
  const selected = new Set([...current.selected].filter((k) => listed.has(k)));
  const anchor = current.anchor && listed.has(current.anchor) ? current.anchor : null;
  if (selected.size === current.selected.size && anchor === current.anchor) return current;
  return { selected, anchor };
}
