import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';

interface CollapsibleReplyProps {
  children: ReactNode;
  /** Open when it first appears (the newest reply); older ones start folded. */
  initiallyExpanded?: boolean;
  /** Changes whenever the content does, so overflow is measured again. */
  contentKey: string;
  className?: string;
}

/** A model reply in a comment thread. Long replies fold to four lines once
    you click anywhere else; clicking the reply (or "Show more") opens it. */
export default function CollapsibleReply({
  children,
  initiallyExpanded = false,
  contentKey,
  className = '',
}: CollapsibleReplyProps) {
  const [expanded, setExpanded] = useState(initiallyExpanded);
  const [overflows, setOverflows] = useState(false);
  const boxRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);

  // Folded height is four lines; anything taller can be folded.
  useLayoutEffect(() => {
    const body = bodyRef.current;
    if (!body) return;
    const measure = () => {
      const line = parseFloat(getComputedStyle(body).lineHeight) || 20;
      setOverflows(body.scrollHeight > line * 4 + 2);
    };
    measure();
    const observer = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(measure) : null;
    observer?.observe(body);
    return () => observer?.disconnect();
  }, [contentKey]);

  // Clicking away folds it.
  useEffect(() => {
    if (!expanded) return;
    const onDown = (e: PointerEvent) => {
      if (boxRef.current && !boxRef.current.contains(e.target as Node)) setExpanded(false);
    };
    document.addEventListener('pointerdown', onDown);
    return () => document.removeEventListener('pointerdown', onDown);
  }, [expanded]);

  const folded = overflows && !expanded;
  return (
    <div
      ref={boxRef}
      className={`collapsible-reply${folded ? ' folded' : ''} ${className}`}
      onClick={() => {
        if (folded) setExpanded(true);
      }}
    >
      <div ref={bodyRef} className="collapsible-reply-body">
        {children}
      </div>
      {overflows && (
        <button
          type="button"
          className="collapsible-reply-toggle"
          aria-expanded={expanded}
          onClick={(e) => {
            e.stopPropagation();
            setExpanded((v) => !v);
          }}
        >
          {expanded ? 'Show less' : 'Show more'}
        </button>
      )}
    </div>
  );
}
