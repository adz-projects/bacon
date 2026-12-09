/** A partner reply split into what is said and what is drafted: prose
    segments and the bodies of fenced ```draft blocks. The draft text is what
    Apply writes into the note; the prose carries the citations. */
export type DraftSegment =
  | { kind: 'prose'; text: string }
  | { kind: 'draft'; text: string }
  /** A ```newnote block: "Save as new note" put it in a note of its own. */
  | { kind: 'newnote'; text: string }
  /** A critique run's working (```critique-notes): never shown. */
  | { kind: 'notes'; text: string }
  /** A critique run's findings (```bacon-critique JSON): Bacon marked them
      in the note; the chat shows a line instead. */
  | { kind: 'critique'; text: string };

/** Fence labels that are not prose, and the segment each becomes. */
const HIDDEN: Record<string, 'draft' | 'newnote' | 'notes' | 'critique'> = {
  draft: 'draft',
  // A revision's SEARCH/REPLACE edits (`revision.rs`): written into the
  // note like a draft, so the chat shows the same line.
  edits: 'draft',
  newnote: 'newnote',
  'critique-notes': 'notes',
  'bacon-critique': 'critique',
};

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
      const kind = HIDDEN[label];
      if (kind) {
        const found = findClosingFence(text, nextOffset, fence.ticks, true);
        if (!found) break;
        const prose = text.slice(proseStart, offset);
        if (prose.trim().length > 0) out.push({ kind: 'prose', text: prose });
        const draft = text.slice(nextOffset, found.bodyEnd).replace(/[\r\n]+$/, '');
        if (draft.trim().length > 0) {
          out.push({ kind, text: draft });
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

/** A reply as it streams, as the chat shows it: the prose only. Complete
    hidden blocks (a draft, a critique's working or findings) are left out,
    and so is everything from a hidden block still being written - and a
    fence line still arriving, whose label is not known yet. */
export function streamingProse(text: string): string {
  const prose = splitDrafts(text)
    .filter((s) => s.kind === 'prose')
    .map((s) => s.text)
    .join('');
  const open = prose.search(
    /^ {0,3}(`{3,}(draft|edits|newnote|critique-notes|bacon-critique)\b|<{5,} *SEARCH\b)/im
  );
  const shown = open === -1 ? prose : prose.slice(0, open);
  return shown.replace(/(^|\n) {0,3}`+[\w-]*$/, '$1').replace(/^\s+/, '');
}

/** How many findings a ```bacon-critique block lists (0 when unreadable). */
export function critiqueFindingCount(json: string): number {
  try {
    const parsed: unknown = JSON.parse(json);
    const list = Array.isArray(parsed)
      ? parsed
      : (parsed as { findings?: unknown } | null)?.findings;
    return Array.isArray(list) ? list.length : 0;
  } catch {
    return 0;
  }
}

function isEditLabel(info: string): boolean {
  const trimmed = info.trim().toLowerCase();
  if (trimmed === 'edit') return true;
  if (!trimmed.startsWith('edit')) return false;
  const ch = trimmed[4];
  return ch === ' ' || ch === '\t' || ch === ':' || ch === '-';
}

/** Strip complete ```edit / ```edit <label> fences from a comment reply,
    returning the prose outside them and how many edit blocks were found. */
export function splitCommentEdits(text: string): { prose: string; editCount: number } {
  const proseParts: string[] = [];
  let editCount = 0;
  let proseStart = 0;
  let offset = 0;
  while (offset < text.length) {
    const rawEnd = text.indexOf('\n', offset);
    const lineEnd = rawEnd === -1 ? text.length : rawEnd;
    const line = text.slice(offset, lineEnd).replace(/\r$/, '');
    const nextOffset = rawEnd === -1 ? text.length : rawEnd + 1;

    const fence = parseFenceLine(line);
    if (fence) {
      if (isEditLabel(fence.info)) {
        const found = findClosingFence(text, nextOffset, fence.ticks, true);
        if (!found) break;
        const before = text.slice(proseStart, offset);
        if (before.trim().length > 0) proseParts.push(before);
        const body = text.slice(nextOffset, found.bodyEnd).replace(/[\r\n]+$/, '');
        if (body.trim().length > 0) editCount += 1;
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
  if (tail.trim().length > 0) proseParts.push(tail);
  return { prose: proseParts.join('\n').replace(/^\n+|\n+$/g, ''), editCount };
}

/** A comment reply as it streams: complete or in-progress ```edit blocks and
    half-written fence headers are hidden until the turn completes. */
export function streamingCommentProse(text: string): string {
  const { prose } = splitCommentEdits(text);
  const open = prose.search(/^ {0,3}`{3,}edit(?=$|[\s:-])/im);
  const shown = open === -1 ? prose : prose.slice(0, open);
  return shown.replace(/(^|\n) {0,3}`+[\w:-]*$/, '$1').replace(/^\s+|\n+$/g, '');
}

/** Live status while a hidden partner/critique fence is actively streaming in. */
export function streamingPartnerFenceStatus(text: string): string | null {
  const prose = splitDrafts(text)
    .filter((s) => s.kind === 'prose')
    .map((s) => s.text)
    .join('');
  const match = prose.match(
    /^ {0,3}(?:`{3,}(draft|edits|newnote|critique-notes|bacon-critique)\b|<{5,} *SEARCH\b)/im
  );
  if (!match) return null;
  switch ((match[1] ?? '').toLowerCase()) {
    case 'draft':
      return 'Writing your note…';
    case 'newnote':
      return 'Writing new note…';
    case 'critique-notes':
      return 'Mapping structure and lenses…';
    case 'bacon-critique':
      return 'Preparing margin comments and edit sketches…';
    case 'edits':
    default:
      return 'Writing revisions…';
  }
}

/** Live status while an ```edit fence is streaming inside a comment reply. */
export function streamingCommentFenceStatus(text: string): string | null {
  const { prose } = splitCommentEdits(text);
  const match = prose.match(/^ {0,3}`{3,}edit(?=$|[\s:-])([^\r\n]*)/im);
  if (!match || match.index === undefined) return null;
  const afterLine = prose.slice(match.index + match[0].length);
  const hasNewline = afterLine.startsWith('\n') || afterLine.startsWith('\r\n');
  const rawLabel = hasNewline ? match[1].replace(/^[\s:-]+/, '').trim() : '';
  return rawLabel ? `Drafting “${rawLabel}” edit…` : 'Drafting proposed edit…';
}

/** Live status while an Ask ```bacon-actions block is streaming in. Uses the
    same 3+-backtick and nested-fence rules as `splitDrafts`. */
export function streamingAskFenceStatus(text: string): string | null {
  let offset = 0;
  while (offset < text.length) {
    const rawEnd = text.indexOf('\n', offset);
    const lineEnd = rawEnd === -1 ? text.length : rawEnd;
    const line = text.slice(offset, lineEnd).replace(/\r$/, '');
    const nextOffset = rawEnd === -1 ? text.length : rawEnd + 1;

    const fence = parseFenceLine(line);
    if (fence) {
      const label = fence.info.trim().toLowerCase();
      const isActions = label === 'bacon-actions';
      const isRead = label === 'bacon-read';
      const found = findClosingFence(text, nextOffset, fence.ticks, isActions || isRead);
      if (!found) {
        return isActions ? 'Organizing your library…' : isRead ? 'Looking for more…' : null;
      }
      offset = found.fenceEnd;
      continue;
    }
    offset = nextOffset;
  }
  return null;
}

const WRITE_CLAIMS: RegExp[] = [
  /\bI(?:'ve|’ve| have)\s+(?:now\s+|just\s+|also\s+|already\s+|gone ahead and\s+)?(?:written|added|inserted|revised|updated|edited|changed|rewritten|replaced|applied|saved|incorporated|folded|tightened|trimmed|cut|removed|deleted|moved|merged|reworked|restructured|polished|fixed|made the (?:changes?|edits?))\b/i,
  /\bI\s+(?:just\s+)?(?:wrote|added|inserted|revised|updated|edited|changed|rewrote|replaced|applied|saved|incorporated)\b[^.\n]*\b(?:note|draft|document|section|paragraph)\b/i,
  /\b(?:the|your|this)\s+(?:note|draft|document)\s+(?:has been|is now|now)\s+(?:updated|revised|written|saved|edited|changed|rewritten)\b/i,
  /\b(?:changes?|edits?|revisions?)\s+(?:have been|has been|are now|is now)\s+(?:made|applied|saved|written|added)\b/i,
  /\b(?:done|updated|revised)\s*[—–:-]\s*(?:the|your)\s+(?:note|draft)\b/i,
];

/** Whether a chat reply (one with no draft/edits/new-note block) says the
    note was written or changed. A chat turn never writes, so the panel says
    so beside such a reply and offers Revise. False positives are harmless:
    the line it triggers is always true. */
export function claimsNoteWritten(text: string): boolean {
  const segs = splitDrafts(text);
  if (segs.some((s) => s.kind !== 'prose')) return false;
  const prose = segs
    .map((s) => s.text)
    .join('\n')
    // quoted passages and code are not the partner's own claims
    .replace(/```[\s\S]*?```/g, '')
    .replace(/^>.*$/gm, '');
  return WRITE_CLAIMS.some((re) => re.test(prose));
}
