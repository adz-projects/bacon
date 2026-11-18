/** A partner reply split into what is said and what is drafted: prose
    segments and the bodies of fenced ```draft blocks. The draft text is what
    Apply writes into the note; the prose carries the citations. */
export type DraftSegment =
  | { kind: 'prose'; text: string }
  | { kind: 'draft'; text: string }
  /** A ```newnote block: "Save as new note" put it in a note of its own. */
  | { kind: 'newnote'; text: string };

function parseFenceLine(line: string): { ticks: number; info: string } | null {
  const trimmed = line.replace(/^ {1,3}/, '');
  let ticks = 0;
  while (ticks < trimmed.length && trimmed[ticks] === '`') ticks += 1;
  if (ticks < 3) return null;
  const info = trimmed.slice(ticks);
  if (info.includes('`')) return null;
  return { ticks, info };
}

function findClosingFence(
  text: string,
  start: number,
  openTicks: number,
  trackInner: boolean
): { bodyEnd: number; fenceEnd: number } | null {
  let pos = start;
  let innerTicks: number | null = null;
  while (pos < text.length) {
    const rawEnd = text.indexOf('\n', pos);
    const lineEnd = rawEnd === -1 ? text.length : rawEnd;
    const line = text.slice(pos, lineEnd).replace(/\r$/, '');
    const nextPos = rawEnd === -1 ? text.length : rawEnd + 1;
    const fence = parseFenceLine(line);
    if (fence) {
      const info = fence.info.trim();
      if (innerTicks !== null) {
        if (fence.ticks >= innerTicks && info === '') innerTicks = null;
      } else if (fence.ticks >= openTicks && info === '') {
        return { bodyEnd: pos, fenceEnd: lineEnd };
      } else if (trackInner && info !== '') {
        innerTicks = fence.ticks;
      }
    }
    pos = nextPos;
  }
  return null;
}

/** Split on complete ```draft fences (label case-insensitive). Supports 3+
    backticks, CRLF line endings, and nested tagged code blocks inside a draft.
    Other fences stay in prose untouched; an unclosed draft fence — a reply
    still streaming — stays prose until it closes. */
export function splitDrafts(text: string): DraftSegment[] {
  const out: DraftSegment[] = [];
  let proseStart = 0;
  let offset = 0;
  while (offset < text.length) {
    const rawEnd = text.indexOf('\n', offset);
    const lineEnd = rawEnd === -1 ? text.length : rawEnd;
    const line = text.slice(offset, lineEnd).replace(/\r$/, '');
    const nextOffset = rawEnd === -1 ? text.length : rawEnd + 1;

    const fence = parseFenceLine(line);
    if (fence) {
      const label = fence.info.trim().toLowerCase();
      if (label === 'draft' || label === 'newnote') {
        const found = findClosingFence(text, nextOffset, fence.ticks, true);
        if (!found) break;
        const prose = text.slice(proseStart, offset);
        if (prose.trim().length > 0) out.push({ kind: 'prose', text: prose });
        const draft = text.slice(nextOffset, found.bodyEnd).replace(/[\r\n]+$/, '');
        if (draft.trim().length > 0) {
          out.push({ kind: label === 'draft' ? 'draft' : 'newnote', text: draft });
        }
        proseStart = found.fenceEnd;
        offset = found.fenceEnd;
        continue;
      }
      const found = findClosingFence(text, nextOffset, fence.ticks, false);
      if (!found) break;
      offset = found.fenceEnd;
      continue;
    }
    offset = nextOffset;
  }
  const tail = text.slice(proseStart);
  if (tail.trim().length > 0) out.push({ kind: 'prose', text: tail });
  return out;
}
