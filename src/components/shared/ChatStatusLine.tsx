import { useEffect, useRef, useState } from 'react';

const DEFAULT_MIN_DWELL_MS = 320;

/** Pace rapid status transitions so each intermediate step ("Reading note…",
    "Getting context…", "Checking Zotero…") stays readable for at least
    `minDwellMs`, while vanishing at once when `target` becomes `null`. */
export function usePacedStatus(
  target: string | null,
  minDwellMs = DEFAULT_MIN_DWELL_MS
): string | null {
  const [displayed, setDisplayed] = useState<string | null>(target);
  const shownAtRef = useRef<number>(target ? Date.now() : 0);
  const queueRef = useRef<string[]>([]);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const displayedRef = useRef<string | null>(displayed);
  displayedRef.current = displayed;

  const clearTimer = () => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  };

  useEffect(() => () => clearTimer(), []);

  useEffect(() => {
    if (target === null) {
      clearTimer();
      queueRef.current = [];
      if (displayedRef.current !== null) {
        displayedRef.current = null;
        shownAtRef.current = 0;
        setDisplayed(null);
      }
      return;
    }

    if (displayedRef.current === null) {
      clearTimer();
      queueRef.current = [];
      displayedRef.current = target;
      shownAtRef.current = Date.now();
      setDisplayed(target);
      return;
    }

    const q = queueRef.current;
    const latest = q.length > 0 ? q[q.length - 1] : displayedRef.current;
    if (target === latest) return;

    const elapsed = Date.now() - shownAtRef.current;
    if (q.length === 0 && elapsed >= minDwellMs) {
      displayedRef.current = target;
      shownAtRef.current = Date.now();
      setDisplayed(target);
      return;
    }

    if (q.length >= 2) {
      q[q.length - 1] = target;
    } else {
      q.push(target);
    }

    if (timerRef.current === null) {
      const scheduleNext = (delay: number) => {
        timerRef.current = setTimeout(() => {
          timerRef.current = null;
          const next = queueRef.current.shift();
          if (!next) return;
          displayedRef.current = next;
          shownAtRef.current = Date.now();
          setDisplayed(next);
          if (queueRef.current.length > 0) {
            scheduleNext(minDwellMs);
          }
        }, delay);
      };
      scheduleNext(Math.max(0, minDwellMs - elapsed));
    }
  }, [target, minDwellMs]);

  return target === null ? null : displayed;
}

interface ChatStatusLineProps {
  status: string | null;
  compact?: boolean;
}

/** Gemini-style updating 1-line live progress indicator across all chat surfaces. */
export default function ChatStatusLine({ status, compact = false }: ChatStatusLineProps) {
  const paced = usePacedStatus(status);
  if (!paced) return null;

  return (
    <div
      className={compact ? 'chat-status-line compact' : 'chat-status-line'}
      role="status"
      aria-live="polite"
      aria-atomic="true"
    >
      <svg
        className="chat-status-icon"
        width="13"
        height="13"
        viewBox="0 0 16 16"
        fill="none"
        aria-hidden="true"
      >
        <path
          d="M8 1.5C8.35 5.1 10.9 7.65 14.5 8C10.9 8.35 8.35 10.9 8 14.5C7.65 10.9 5.1 8.35 1.5 8C5.1 7.65 7.65 5.1 8 1.5Z"
          fill="currentColor"
        />
      </svg>
      <span key={paced} className="chat-status-text">
        {paced}
      </span>
    </div>
  );
}
