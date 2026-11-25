import type { StatusPhase } from './types';

export interface StatusTracker {
  /** Latest status emitted for this turn. */
  status: string | null;
  /** Non-null when an active tool, post-stream step, or post-tool thought
      should keep the status line visible alongside already-streamed prose. */
  midStreamStatus: string | null;
}

export function initialStatus(label: string): StatusTracker {
  return { status: label, midStreamStatus: null };
}

export function applyStatusEvent(
  prev: StatusTracker | undefined,
  status: string,
  phase: StatusPhase
): StatusTracker {
  if (phase === 'clear' || !status.trim()) {
    return { status: null, midStreamStatus: null };
  }
  const midStreamStatus =
    phase === 'tool' || phase === 'post' || (phase === 'thinking' && Boolean(prev?.midStreamStatus))
      ? status
      : (prev?.midStreamStatus ?? null);
  return { status, midStreamStatus };
}

export function applyDeltaEvent(prev: StatusTracker | undefined): StatusTracker {
  return {
    status: prev?.status ?? null,
    midStreamStatus: null,
  };
}

export function resolveVisibleStatus(
  busy: boolean,
  visibleProse: string,
  fenceStatus: string | null,
  tracker: StatusTracker | undefined,
  fallback: string
): string | null {
  if (!busy) return null;
  if (fenceStatus) return fenceStatus;
  if (tracker?.midStreamStatus) return tracker.midStreamStatus;
  if (visibleProse.trim() !== '') return null;
  return tracker?.status || fallback;
}
