// What Ctrl+F opens when the keyboard is not in the note's own text (the
// note list, the folder tree…): the find bar of the note or source on screen.
// The browser's own find is switched off (`context_menu.rs`). The view shown
// most recently wins; with none, Ctrl+F does nothing.

type Find = () => void;

const targets: Find[] = [];

/** Offer `find` to Ctrl+F while shown. Returns the unregister. */
export function registerFindTarget(find: Find): () => void {
  targets.push(find);
  return () => {
    const at = targets.lastIndexOf(find);
    if (at >= 0) targets.splice(at, 1);
  };
}

/** Open the current find bar; whether there was one. */
export function openFind(): boolean {
  const find = targets[targets.length - 1];
  if (!find) return false;
  find();
  return true;
}
