import { useLayoutEffect, useState, type ReactNode, type RefObject } from 'react';
import { createPortal } from 'react-dom';

interface FloatingPanelProps {
  /** The element the panel opens from. */
  anchorRef: RefObject<HTMLElement>;
  /** Where the panel's own element goes, for outside-click checks. */
  panelRef: RefObject<HTMLDivElement>;
  /** Open downward (ribbon at the top) instead of upward. */
  below?: boolean;
  /** Centre on the anchor instead of lining up with its left edge. */
  centered?: boolean;
  /** Changes when the contents change size, so the panel is placed again. */
  layoutKey?: unknown;
  className: string;
  role?: string;
  ariaLabel?: string;
  children: ReactNode;
}

const GAP = 8;

/** A popup for the formatting bar, drawn over the page rather than inside the
    bar: the bar scrolls sideways when narrow, which would clip it. */
export default function FloatingPanel({
  anchorRef,
  panelRef,
  below,
  centered,
  layoutKey,
  className,
  role,
  ariaLabel,
  children,
}: FloatingPanelProps) {
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    const place = () => {
      const anchor = anchorRef.current?.getBoundingClientRect();
      const panel = panelRef.current;
      if (!anchor || !panel) return;
      const w = panel.offsetWidth;
      const h = panel.offsetHeight;
      let left = centered ? anchor.left + anchor.width / 2 - w / 2 : anchor.left;
      left = Math.min(Math.max(GAP, left), window.innerWidth - w - GAP);
      // Opens on its side unless there is no room there, then on the other.
      const above = anchor.top - h - GAP;
      const under = anchor.bottom + GAP;
      const fitsAbove = above >= GAP;
      const fitsBelow = under + h <= window.innerHeight - GAP;
      const top = below
        ? fitsBelow || !fitsAbove
          ? under
          : above
        : fitsAbove || !fitsBelow
          ? above
          : under;
      setPos({ left, top: Math.max(GAP, top) });
    };
    place();
    window.addEventListener('resize', place);
    window.addEventListener('scroll', place, true);
    return () => {
      window.removeEventListener('resize', place);
      window.removeEventListener('scroll', place, true);
    };
  }, [anchorRef, panelRef, below, centered, layoutKey]);

  return createPortal(
    <div
      ref={panelRef}
      className={`floating-panel ${className}`}
      role={role}
      aria-label={ariaLabel}
      style={{
        position: 'fixed',
        left: pos?.left ?? 0,
        top: pos?.top ?? 0,
        visibility: pos ? 'visible' : 'hidden',
      }}
    >
      {children}
    </div>,
    document.body
  );
}
