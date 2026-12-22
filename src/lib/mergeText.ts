// Two writers, one note. Bacon's editor is not the only thing that changes a
// note: bacon-mcp appends to it, a second window edits it, an accepted
// suggestion rewrites it. When the stored text moved on while the user was
// typing, both changes are put together here instead of the later one
// replacing the earlier.

export interface Merged {
  text: string;
  /** Both changed the same passage: `text` keeps the user's side there. */
  conflict: boolean;
}

/** The one stretch where `next` differs from `base`: `base[from, to)` became
    `insert`. Everything outside it is identical. Never cuts a character in
    half (a surrogate pair stays whole). */
export function changedSpan(
  base: string,
  next: string
): { from: number; to: number; insert: string } | null {
  if (base === next) return null;
  const max = Math.min(base.length, next.length);
  let start = 0;
  while (start < max && base.charCodeAt(start) === next.charCodeAt(start)) start += 1;
  let end = 0;
  while (
    end < max - start &&
    base.charCodeAt(base.length - 1 - end) === next.charCodeAt(next.length - 1 - end)
  ) {
    end += 1;
  }
  const lowSurrogate = (s: string, at: number) => {
    const c = s.charCodeAt(at);
    return c >= 0xdc00 && c <= 0xdfff;
  };
  if (start > 0 && (lowSurrogate(base, start) || lowSurrogate(next, start))) start -= 1;
  if (end > 0 && (lowSurrogate(base, base.length - end) || lowSurrogate(next, next.length - end))) {
    end -= 1;
  }
  return { from: start, to: base.length - end, insert: next.slice(start, next.length - end) };
}

/** What `mine` and `theirs`, both grown from `base`, come to together. */
export function mergeText(base: string, mine: string, theirs: string): Merged {
  if (mine === theirs || theirs === base) return { text: mine, conflict: false };
  if (mine === base) return { text: theirs, conflict: false };
  const a = changedSpan(base, mine)!;
  const b = changedSpan(base, theirs)!;
  // Both added at the same spot (typing at the end of a note while a tool
  // appends to it): the user's words first, unbroken, then the other's.
  if (a.from === a.to && b.from === b.to && a.from === b.from) {
    return {
      text: base.slice(0, a.from) + a.insert + b.insert + base.slice(a.from),
      conflict: false,
    };
  }
  const [first, second] = a.from <= b.from ? [a, b] : [b, a];
  if (first.to > second.from || first.from === second.from) {
    return { text: mine, conflict: true };
  }
  return {
    text:
      base.slice(0, first.from) +
      first.insert +
      base.slice(first.to, second.from) +
      second.insert +
      base.slice(second.to),
    conflict: false,
  };
}

/** A title is too short to merge: the user's change wins, else the other's. */
export function mergeTitle(base: string, mine: string, theirs: string): string {
  return mine === base ? theirs : mine;
}
