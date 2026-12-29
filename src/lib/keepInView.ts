/** A box's top and bottom on screen (client y). */
export interface Span {
  top: number;
  bottom: number;
}

/** Room left between a box and the edge it was brought in from. */
const PAD = 8;

/** How far to scroll so `box` shows inside `view` (0 = it already does). A
    box taller than the view shows its `prefer` end. */
export function scrollToShow(box: Span, view: Span, prefer: 'top' | 'bottom' = 'top'): number {
  const toTop = box.top - view.top - PAD;
  const toBottom = box.bottom - view.bottom + PAD;
  if (box.top >= view.top && box.bottom <= view.bottom) return 0;
  if (toBottom > toTop) return prefer === 'top' ? toTop : toBottom;
  return box.top < view.top ? toTop : toBottom;
}
