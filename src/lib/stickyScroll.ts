/** Pure helpers for a chat transcript that follows new streamed output while
    at the bottom, but lets the reader scroll back up without being yanked
    down on every token. */

export const STICKY_THRESHOLD_PX = 40;

export interface ScrollMetrics {
  scrollTop: number;
  scrollHeight: number;
  clientHeight: number;
}

/** True when the viewport is already at (or within `threshold` px of) the
    bottom of the scrollable transcript. */
export function isNearBottom(m: ScrollMetrics, threshold = STICKY_THRESHOLD_PX): boolean {
  return m.scrollHeight - m.scrollTop - m.clientHeight <= threshold;
}

/** Decide the next sticky-to-bottom state after a scroll event:
    - scrolling upward always disengages auto-scroll, even within the threshold,
      so the very first wheel notch up stops the transcript from snapping back;
    - scrolling downward re-engages auto-scroll once the reader reaches the
      bottom again. */
export function nextStickyState(
  prevSticky: boolean,
  prevScrollTop: number,
  current: ScrollMetrics,
  threshold = STICKY_THRESHOLD_PX
): boolean {
  if (current.scrollTop < prevScrollTop) {
    return false;
  }
  if (isNearBottom(current, threshold)) {
    return true;
  }
  // If scrollTop did not move (content height grew between a programmatic
  // scroll and the async scroll event), preserve the existing sticky state.
  if (current.scrollTop === prevScrollTop) {
    return prevSticky;
  }
  return false;
}
