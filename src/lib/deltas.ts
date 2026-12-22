// A model's words arrive in pieces, many a second, and each one redraws the
// reply so far. Pieces for the same conversation are joined and handed on a
// few dozen times a second instead: no eye can tell, and typing beside a reply
// stays quick.

const FLUSH_MS = 40;

export interface Coalescer {
  push: (id: string, text: string) => void;
  /** Hand on what is waiting now (before the reply's end is announced). */
  flush: () => void;
}

export function coalesce(apply: (id: string, text: string) => void): Coalescer {
  const waiting = new Map<string, string>();
  let timer: ReturnType<typeof setTimeout> | null = null;
  const flush = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    const ready = [...waiting];
    waiting.clear();
    for (const [id, text] of ready) apply(id, text);
  };
  return {
    push: (id, text) => {
      waiting.set(id, (waiting.get(id) ?? '') + text);
      timer ??= setTimeout(flush, FLUSH_MS);
    },
    flush,
  };
}

/** The coalescers of one stream, so its "done" can empty them first. */
export class DeltaChannel {
  private open = new Set<Coalescer>();

  add(apply: (id: string, text: string) => void): Coalescer {
    const c = coalesce(apply);
    this.open.add(c);
    return c;
  }

  remove(c: Coalescer) {
    this.open.delete(c);
  }

  flush() {
    for (const c of this.open) c.flush();
  }
}
