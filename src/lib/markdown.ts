export type BlockStyle =
  | { kind: 'heading'; level: number }
  | { kind: 'quote' }
  | { kind: 'code' }
  | { kind: 'list'; ordered: boolean }
  | { kind: 'body' };

const HEADING_RE = /^(#{1,6})\s+/;
const QUOTE_RE = /^>\s?/;
// List markers may be indented: a nested item is still a list item (the
// ribbon must say so, and the list button must see it as one).
const BULLET_RE = /^\s*[-*+]\s+/;
const ORDERED_RE = /^\s*\d+[.)]\s+/;
const FENCE_RE = /^(```|~~~)/;

export function styleAtLine(text: string, lineIndex: number): BlockStyle {
  const lines = text.split('\n');
  return styleAtLineOf(lines.length, (i) => lines[i], lineIndex);
}

/**
 * `styleAtLine` over a line accessor (0-based), so an editor can ask without
 * turning the whole document into one string: only the lines up to
 * `lineIndex` are read.
 */
export function styleAtLineOf(
  lineCount: number,
  lineAt: (index: number) => string,
  lineIndex: number
): BlockStyle {
  let inFence = false;
  let fenceMarker = '';
  for (let i = 0; i <= lineIndex && i < lineCount; i++) {
    const line = lineAt(i);
    const fence = line.match(FENCE_RE);
    if (fence) {
      if (!inFence) {
        inFence = true;
        fenceMarker = fence[1];
      } else if (line.startsWith(fenceMarker)) {
        inFence = false;
      }
      if (i === lineIndex) return { kind: 'code' };
      continue;
    }
    if (i === lineIndex) {
      if (inFence) return { kind: 'code' };
      const heading = line.match(HEADING_RE);
      if (heading) return { kind: 'heading', level: heading[1].length };
      if (QUOTE_RE.test(line)) return { kind: 'quote' };
      if (BULLET_RE.test(line)) return { kind: 'list', ordered: false };
      if (ORDERED_RE.test(line)) return { kind: 'list', ordered: true };
      return { kind: 'body' };
    }
  }
  return { kind: 'body' };
}

/**
 * The fenced code block containing line `lineIndex` (0-based, the fence lines
 * themselves included): the opening fence's index and the closing fence's,
 * or `null` for a block left open to the end. `null` when the line is not in
 * a fenced block. Fences are paired from the top, so a cursor on a closing
 * fence finds its own block.
 */
export function fenceBlockAt(
  lineCount: number,
  lineAt: (index: number) => string,
  lineIndex: number
): { open: number; close: number | null } | null {
  let open = -1;
  let fenceMarker = '';
  for (let i = 0; i < lineCount; i++) {
    const fence = lineAt(i).match(FENCE_RE);
    if (!fence) continue;
    if (open < 0) {
      if (i > lineIndex) return null;
      open = i;
      fenceMarker = fence[1];
    } else if (lineAt(i).startsWith(fenceMarker)) {
      if (lineIndex >= open && lineIndex <= i) return { open, close: i };
      open = -1;
    }
  }
  return open >= 0 && lineIndex >= open ? { open, close: null } : null;
}

/**
 * The edits that remove a fenced block's fence lines (the code stays), as
 * document character ranges. `lineStart(i)`/`lineEnd(i)` are line `i`'s
 * (0-based) start and end offsets, excluding the newline. Ranges never
 * overlap and never run past the document.
 */
export function unfenceChanges(
  block: { open: number; close: number | null },
  lineCount: number,
  lineStart: (index: number) => number,
  lineEnd: (index: number) => number
): { from: number; to: number }[] {
  const { open, close } = block;
  const removeLine = (i: number) =>
    // The line and the newline after it; the last line takes the one before.
    i + 1 < lineCount
      ? { from: lineStart(i), to: lineStart(i + 1) }
      : { from: i > 0 ? lineEnd(i - 1) : lineStart(i), to: lineEnd(i) };
  if (close === null) return [removeLine(open)];
  if (close === open + 1) {
    // An empty block: both fences go in one range.
    return [
      close + 1 < lineCount
        ? { from: lineStart(open), to: lineStart(close + 1) }
        : { from: open > 0 ? lineEnd(open - 1) : lineStart(open), to: lineEnd(close) },
    ];
  }
  // Opening fence with its newline; closing fence with the newline before it.
  return [
    { from: lineStart(open), to: lineStart(open + 1) },
    { from: lineEnd(close - 1), to: lineEnd(close) },
  ];
}

export function stripBlockPrefix(line: string): string {
  return line
    .replace(HEADING_RE, '')
    .replace(QUOTE_RE, '')
    .replace(BULLET_RE, '')
    .replace(ORDERED_RE, '');
}

export function applyStyleToLine(line: string, style: BlockStyle): string {
  const bare = stripBlockPrefix(line);
  switch (style.kind) {
    case 'heading':
      return `${'#'.repeat(style.level)} ${bare}`;
    case 'quote':
      return `> ${bare}`;
    case 'list':
      return style.ordered ? `1. ${bare}` : `- ${bare}`;
    case 'code':
    case 'body':
      return bare;
  }
}

const LIST_LINE = /^(\s+)(?:[-*+]|\d{1,9}[.)])[ \t]/;
const TASK_LINE = /^\s*[-*+][ \t]+\[[ xX]\][ \t]/;

/** Turn lines into a list, or back into plain lines when they all already are
    one. Blank lines in a run are left alone — except when every line is
    blank (a list started on an empty line), which then gets its marker. */
export function toggleListPrefix(lines: string[], ordered: boolean): string[] {
  const re = ordered ? ORDERED_RE : BULLET_RE;
  if (lines.every((l) => l.trim() === '')) {
    return lines.map((_, i) => (ordered ? `${i + 1}. ` : '- '));
  }
  const allOn = lines.every((l) => (re.test(l) && !TASK_LINE.test(l)) || l.trim() === '');
  const numbers = new Map<number, number>();
  return lines.map((l) => {
    if (l.trim() === '') return l;
    if (allOn) return stripBlockPrefix(l);
    // An item stays as deep as it was; a checklist becomes a plain list.
    const indent = LIST_LINE.exec(l)?.[1] ?? '';
    const bare = stripBlockPrefix(l).replace(/^\[[ xX]\][ \t]+/, '');
    const k = (numbers.get(indent.length) ?? 0) + 1;
    numbers.set(indent.length, k);
    for (const deeper of numbers.keys()) if (deeper > indent.length) numbers.delete(deeper);
    return `${indent}${ordered ? `${k}.` : '-'} ${bare}`;
  });
}

/** Where the cursor goes after a line's block prefix changed from `before`
    to `after`: the same distance from the end of the line (it stays on the
    same word), and never inside the new prefix — so on an empty line it
    lands after `# ` / `- `, where the typing belongs. */
export function cursorAfterRestyle(before: string, after: string, column: number): number {
  const fromEnd = Math.max(0, before.length - column);
  const prefix = after.length - after.trimStart().length + blockPrefixLength(after.trimStart());
  return Math.max(prefix, after.length - fromEnd);
}

function blockPrefixLength(line: string): number {
  const m =
    line.match(HEADING_RE) ??
    line.match(QUOTE_RE) ??
    line.match(BULLET_RE) ??
    line.match(ORDERED_RE) ??
    line.match(/^#{1,6}$|^[-*+>]$|^\d+\.$/);
  return m ? m[0].length : 0;
}

/** A space typed after a bare marker at the start of a line formats the line
    (`- ` bullet, `1. ` numbered item, `# ` heading, `> ` quote). Returns the
    line's start as typed but kept literal (`literal`, the marker escaped — what
    Ctrl+Z goes back to) and as formatted (`formatted`); null when
    `beforeCursor` (the line up to the cursor, before the space) is not a bare
    marker. `*`/`+` bullets are written `-`, as the toolbar writes them. A
    number like `1986.` starts a sentence, not a list, unless the list above
    has come that far (`next`): it is kept as text (`formatted` null). */
export function blockAutoformat(
  beforeCursor: string,
  next: number | null = null
): { literal: string; formatted: string | null } | null {
  const m = /^(\s*)([-*+]|#{1,6}|>|\d{1,9}[.)])$/.exec(beforeCursor);
  if (!m) return null;
  const [, indent, marker] = m;
  // Headings and quotes do not nest under list indentation.
  if ((marker.startsWith('#') || marker === '>') && indent.length > 0) return null;
  const literal = /^\d/.test(marker)
    ? `${indent}${marker.slice(0, -1)}\\${marker.slice(-1)} `
    : `${indent}\\${marker} `;
  if (/^\d{3,}/.test(marker) && parseInt(marker, 10) !== next) return { literal, formatted: null };
  const formatted = /^[-*+]$/.test(marker) ? `${indent}- ` : `${indent}${marker} `;
  return { literal, formatted };
}

/** Whether typing `text` right after a line's bare heading hashes (`##`)
    should put the missing space in first, so the line becomes a heading:
    `##` + `T` → `## T`. More hashes, a space, or nothing typed: no; nor a
    single `#`, which starts `#1` and `#tag` as often as a heading. */
export function headingNeedsSpace(beforeCursor: string, text: string): boolean {
  return /^#{2,6}$/.test(beforeCursor) && text.length > 0 && !/^[\s#]/.test(text);
}

/** The length of a line's block markup (`# `, `> `, `- `, `12. `, `- [ ] `,
    with any indentation before a list marker, and one inside another as in
    `> - `); 0 for a plain line. */
export function blockPrefixEnd(line: string): number {
  const m =
    /^(?:>[ \t]?)*(?:#{1,6}[ \t]+|\s*(?:[-*+]|\d{1,9}[.)])[ \t]+(?:\[[ xX]\](?:[ \t]+|$))?)?/.exec(
      line
    );
  return m ? m[0].length : 0;
}

export function toggleQuotePrefix(lines: string[]): string[] {
  const allQuoted = lines.every((l) => QUOTE_RE.test(l) || l.trim() === '');
  return lines.map((l) => {
    if (l.trim() === '') return l;
    return allQuoted ? stripBlockPrefix(l) : `> ${stripBlockPrefix(l)}`;
  });
}

export type InlineMark = 'bold' | 'italic' | 'strike' | 'code';

/** The markdown each inline format is written with. Italic uses `_` so it can
    never be confused with the `**` of bold. */
export const INLINE_MARKERS: Record<InlineMark, string> = {
  bold: '**',
  italic: '_',
  strike: '~~',
  code: '`',
};

export interface TextChange {
  from: number;
  to: number;
  insert: string;
}

export interface InlineEdit {
  changes: TextChange[];
  /** Keep this range selected afterwards (mapped through the changes). */
  select: { from: number; to: number } | null;
  /** Or place the cursor here (absolute, after the changes) when nothing was selected. */
  cursor: number | null;
}

const WORD_CHAR = /[\p{L}\p{N}_]/u;

/** Toggle an inline format over a selection. One run per line (emphasis does
    not span paragraphs); spaces at the edges stay outside the markers, as
    markdown requires. If every run is already wrapped the markers come off,
    otherwise they go on. With no selection the word under the cursor is used;
    with no word, an empty pair is inserted and the cursor placed inside. */
export function toggleInline(doc: string, from: number, to: number, mark: InlineMark): InlineEdit {
  const m = INLINE_MARKERS[mark];
  const n = m.length;

  if (from === to) {
    let a = from;
    let b = to;
    while (a > 0 && WORD_CHAR.test(doc[a - 1])) a -= 1;
    while (b < doc.length && WORD_CHAR.test(doc[b])) b += 1;
    if (a === b) {
      return { changes: [{ from, to, insert: m + m }], select: null, cursor: from + n };
    }
    from = a;
    to = b;
  }

  // Runs: the non-blank part of each selected line.
  const runs: { a: number; b: number }[] = [];
  let lineStart = from;
  for (const line of doc.slice(from, to).split('\n')) {
    const lead = line.length - line.trimStart().length;
    const body = line.trim();
    if (body.length > 0) runs.push({ a: lineStart + lead, b: lineStart + lead + body.length });
    lineStart += line.length + 1;
  }
  if (runs.length === 0) {
    return { changes: [{ from, to, insert: m + m }], select: null, cursor: from + n };
  }

  const wrappedOutside = (r: { a: number; b: number }) =>
    r.a >= n && doc.slice(r.a - n, r.a) === m && doc.slice(r.b, r.b + n) === m;
  const wrappedInside = (r: { a: number; b: number }) =>
    r.b - r.a >= 2 * n && doc.slice(r.a, r.a + n) === m && doc.slice(r.b - n, r.b) === m;

  const changes: TextChange[] = [];
  if (runs.every((r) => wrappedOutside(r) || wrappedInside(r))) {
    for (const r of runs) {
      if (wrappedOutside(r)) {
        changes.push(
          { from: r.a - n, to: r.a, insert: '' },
          { from: r.b, to: r.b + n, insert: '' }
        );
      } else {
        changes.push(
          { from: r.a, to: r.a + n, insert: '' },
          { from: r.b - n, to: r.b, insert: '' }
        );
      }
    }
  } else {
    for (const r of runs) {
      changes.push({ from: r.a, to: r.a, insert: m }, { from: r.b, to: r.b, insert: m });
    }
  }
  return { changes, select: { from: runs[0].a, to: runs[runs.length - 1].b }, cursor: null };
}

export interface Heading {
  level: number;
  text: string;
  /** Offset of the heading line's first character (UTF-16, as CodeMirror counts). */
  from: number;
}

/** The ATX headings of a note in order, skipping fenced code. Inline markers
    (emphasis, links, trailing `#`s) are removed from the text shown. */
export function extractHeadings(text: string): Heading[] {
  const out: Heading[] = [];
  let inFence = false;
  let fenceMarker = '';
  let offset = 0;
  for (const line of text.split('\n')) {
    const fence = line.match(FENCE_RE);
    if (fence) {
      if (!inFence) {
        inFence = true;
        fenceMarker = fence[1];
      } else if (line.startsWith(fenceMarker)) {
        inFence = false;
      }
    } else if (!inFence) {
      const m = line.match(HEADING_RE);
      if (m) {
        const label = line
          .slice(m[0].length)
          .replace(/\s+#+\s*$/, '')
          .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
          .replace(/[*_`~]/g, '')
          .trim();
        if (label) out.push({ level: m[1].length, text: label, from: offset });
      }
    }
    offset += line.length + 1;
  }
  return out;
}

/** Which heading's section `pos` is in: the last heading at or before it, or -1. */
export function headingIndexAt(headings: Heading[], pos: number): number {
  let index = -1;
  for (let i = 0; i < headings.length; i++) {
    if (headings[i].from <= pos) index = i;
    else break;
  }
  return index;
}

export interface TextStats {
  words: number;
  /** Characters as read, spaces included (markup left out). */
  characters: number;
  charactersNoSpaces: number;
  /** Reading time in minutes at 238 words a minute (0 for an empty note). */
  minutes: number;
}

/** The note's prose as a reader sees it: markup, link targets, footnote
    markers, table delimiters, escapes and code blocks left out. */
export function readableText(md: string): string {
  return (
    md
      .replace(/^[ \t]*(```|~~~)[^\n]*\n[\s\S]*?^[ \t]*\1[^\n]*$/gm, '')
      .replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
      .replace(/^\[\^[^\]\s]+\]:[ \t]*/gm, '')
      .replace(/\[\^[^\]\s]+\]/g, '')
      .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
      // Table delimiter rows; pipes between cells.
      .replace(/^[ \t]*\|?[ \t]*:?-{3,}:?[ \t]*(\|[ \t]*:?-{3,}:?[ \t]*)*\|?[ \t]*$/gm, '')
      .replace(/\|/g, ' ')
      .replace(/^[ \t]{0,3}#{1,6}[ \t]+/gm, '')
      .replace(/^[ \t]*(>[ \t]?)+/gm, '')
      .replace(/^[ \t]*(?:[-+*]|\d{1,9}[.)])[ \t]+(?:\[[ xX]\][ \t]+)?/gm, '')
      .replace(/<[^>\n]+>/g, ' ')
      // Emphasis and code markers; an underscore inside a word (snake_case) stays.
      .replace(/(?<![\p{L}\p{N}])_+|_+(?![\p{L}\p{N}])/gu, '')
      .replace(/[*~`]/g, '')
      .replace(/\\(.)/g, '$1')
  );
}

/** Words, characters and reading time, counted the way a word processor
    does: hyphenated and contracted words are one word each. */
export function textStats(md: string): TextStats {
  const text = readableText(md);
  const words = text.split(/\s+/).filter((w) => /[\p{L}\p{N}]/u.test(w)).length;
  return {
    words,
    characters: text.replace(/\s+/g, ' ').trim().length,
    charactersNoSpaces: text.replace(/\s/g, '').length,
    minutes: words === 0 ? 0 : Math.max(1, Math.round(words / 238)),
  };
}

export function wordCount(text: string): number {
  return textStats(text).words;
}

export function styleLabel(style: BlockStyle): string {
  switch (style.kind) {
    case 'heading':
      return `Heading ${style.level}`;
    case 'quote':
      return 'Quote';
    case 'code':
      return 'Code';
    case 'list':
      return style.ordered ? 'Numbered list' : 'Bulleted list';
    case 'body':
      return 'Body';
  }
}

/** A line of text right under a list or a quote belongs to it in markdown,
    but the editor shows it as a paragraph of its own. With a blank line put
    between them, a renderer that reads markdown shows the same. */
export function separateParagraphs(text: string): string {
  const out: string[] = [];
  let fence = '';
  let inBlock = false;
  for (const line of text.split('\n')) {
    const mark = /^\s*(```+|~~~+)/.exec(line)?.[1] ?? '';
    if (fence) {
      if (mark.startsWith(fence)) fence = '';
    } else if (mark) {
      fence = mark;
      inBlock = false;
    } else if (/^\s*(?:>|[-*+][ \t]|\d{1,9}[.)][ \t])/.test(line)) inBlock = true;
    else if (line.trim() === '') inBlock = false;
    else if (inBlock && /^\S/.test(line)) {
      out.push('');
      inBlock = false;
    }
    out.push(line);
  }
  return out.join('\n');
}
