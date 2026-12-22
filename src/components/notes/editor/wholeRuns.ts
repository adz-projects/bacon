// Every edit settled on what the reader sees. A keystroke, a deletion, a
// paste or a replacement acts on the markdown; this looks at the lines it
// touched as visible characters with formats (`@/lib/runs`), works out what
// the reader expects to see now, and mends the markdown when it says
// something else: a run left open or empty, a marker against a space, two
// runs side by side, a link cut through its hidden address, an italic that
// `_` cannot draw inside a word.
//
// It also holds the formats switched on for the next thing typed, and the
// format commands, which work on the same characters.

import {
  Annotation,
  EditorSelection,
  EditorState,
  StateEffect,
  StateField,
  Transaction,
  type ChangeSpec,
  type Text,
  type TransactionSpec,
} from '@codemirror/state';
import type { EditorView } from '@codemirror/view';
import { ensureSyntaxTree, syntaxTree } from '@codemirror/language';
import { blockPrefixEnd, type InlineMark } from '@/lib/markdown';
import { DEF_MARK } from '@/lib/footnotes';
import {
  BOLD,
  CODE,
  ITALIC,
  STRIKE,
  charOf,
  formatAt,
  hasMarkup,
  readRuns,
  runsToMarkdown,
  sameRuns,
  settleSpaces,
  withFormat,
  writeRuns,
  type Piece,
  type RunChar,
  type RunLink,
  type Runs,
} from '@/lib/runs';

type SyntaxNode = ReturnType<ReturnType<typeof syntaxTree>['resolveInner']>;

export const MARK_BITS: Record<InlineMark, number> = {
  bold: BOLD,
  italic: ITALIC,
  strike: STRIKE,
  code: CODE,
};
const MARKS = Object.keys(MARK_BITS) as InlineMark[];
const OWN = BOLD | ITALIC | STRIKE | CODE;

// --------------------------------------------- formats for what comes next

export type PendingMarks = Partial<Record<InlineMark, boolean>>;

export const setPending = StateEffect.define<PendingMarks>();

/** Formats switched on (true) or off (false) for the next text typed at the
    cursor. Forgotten as soon as the cursor moves or the text changes some
    other way. */
export const pendingField = StateField.define<PendingMarks>({
  create: () => ({}),
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(setPending)) return effect.value;
    return tr.docChanged || tr.selection ? {} : value;
  },
});

/** Typed text whose formats are already decided (bits). */
export const typedFormat = Annotation.define<number>();

// ------------------------------------------------------------ lines as runs

const linkLabels = new WeakMap<Text, Map<string, string>>();

/** Where `[label]: address` in the note sends a link, or null. */
export function linkTarget(doc: Text, label: string): string | null {
  let labels = linkLabels.get(doc);
  if (!labels) {
    labels = new Map();
    for (const line of doc.iterLines()) {
      const m = /^\s{0,3}\[(?!\^)([^\]]+)\]:\s*<?([^\s>]+)/.exec(line);
      const key = m?.[1].trim().toLowerCase();
      if (m && key && !labels.has(key)) labels.set(key, m[2]);
    }
    linkLabels.set(doc, labels);
  }
  return labels.get(label.trim().toLowerCase()) ?? null;
}

/** Whether the note defines a label. */
export function definesLink(doc: Text): (label: string) => boolean {
  return (label) => linkTarget(doc, label) !== null;
}

/** Where a line's text starts, after its block markup or footnote label. */
export function contentStart(text: string): number {
  return DEF_MARK.exec(text)?.[0].length ?? blockPrefixEnd(text);
}

/** Typing in a table cell, written to the note: undone like typing, but the
    rules for text typed in the note are not for it (it is a whole table). */
export const CELL_TYPING = 'input.type.table';

export const RAW_BLOCKS = new Set([
  'FencedCode',
  'CodeBlock',
  'Table',
  'LinkReference',
  'HorizontalRule',
  'CommentBlock',
  'ProcessingInstructionBlock',
]);

/** Whether a line is not prose: code, a table (its cells have rules of their
    own), a divider, a link definition. */
export function isRawLine(state: EditorState, lineNo: number): boolean {
  const line = state.doc.line(lineNo);
  ensureSyntaxTree(state, line.to, 50);
  const tree = syntaxTree(state);
  for (const start of [tree.resolveInner(line.from, 1), tree.resolveInner(line.to, -1)]) {
    for (let n: SyntaxNode | null = start; n; n = n.parent) {
      if (RAW_BLOCKS.has(n.name)) return true;
    }
  }
  return false;
}

/** Whether a line is inside a code block. */
export function isCodeLine(state: EditorState, lineNo: number): boolean {
  const line = state.doc.line(lineNo);
  ensureSyntaxTree(state, line.to, 50);
  for (const side of [-1, 1] as const) {
    const at = side < 0 ? line.to : line.from;
    for (let n: SyntaxNode | null = syntaxTree(state).resolveInner(at, side); n; n = n.parent) {
      if (n.name !== 'FencedCode') continue;
      const first = state.doc.lineAt(n.from).number;
      return lineNo > first || state.doc.lineAt(n.to).number > first;
    }
  }
  return false;
}

export interface LineRuns {
  /** Where the text starts (after the block markup), in the document. */
  start: number;
  to: number;
  runs: Runs;
}

export function lineRuns(doc: Text, lineNo: number): LineRuns {
  const line = doc.line(lineNo);
  const start = line.from + contentStart(line.text);
  const runs = readRuns(line.text.slice(start - line.from), {
    offset: start,
    defined: definesLink(doc),
  });
  // Imported text may end a line in `\`, markdown's own line break. It is not
  // drawn, and it goes when the line is next written.
  const last = runs.chars[runs.chars.length - 1];
  if (lineNo < doc.lines && last?.src === '\\' && !(last.fmt & CODE)) runs.chars.pop();
  return { start, to: line.to, runs };
}

/** A line's text without the markup of its formats; its bullet or `#` stays. */
export function lineAsRead(state: EditorState, lineNo: number, text: string): string {
  if (isRawLine(state, lineNo)) return text;
  const { start, runs } = lineRuns(state.doc, lineNo);
  const words = runs.chars.map((c) => c.vis || c.src).join('');
  return text.slice(0, start - state.doc.line(lineNo).from) + words;
}

/** `from..to` as markdown of its own: half a bold word is bold, a link's
    label brings its address, no marker comes without its pair. A bullet or
    heading comes along when the selection goes on past its line. */
export function copyMarkdown(state: EditorState, from: number, to: number): string {
  const first = state.doc.lineAt(from).number;
  const last = state.doc.lineAt(to).number;
  const out: string[] = [];
  for (let n = first; n <= last; n++) {
    const line = state.doc.line(n);
    const a = Math.max(from, line.from);
    const b = Math.min(to, line.to);
    if (isRawLine(state, n)) {
      out.push(state.sliceDoc(a, b));
      continue;
    }
    const { start, runs } = lineRuns(state.doc, n);
    const prefix = (n > first || a === line.from || first < last) && a <= start;
    const chars = runs.chars
      .filter((c) => c.from < b && c.to > a)
      // A link to an address kept elsewhere in the note takes it along.
      .map((c) => {
        const label = c.link && /^\]\[([^\]]+)\]$/.exec(c.link.close)?.[1];
        const target = label ? linkTarget(state.doc, label) : null;
        return target ? { ...c, link: { open: '[', close: `](${target})` } } : c;
      });
    out.push(
      (prefix ? line.text.slice(0, start - line.from) : '') +
        runsToMarkdown(chars, { defined: definesLink(state.doc) })
    );
  }
  return out.join('\n');
}

// ------------------------------------------------------- writing a line back

/** The edits that turn `text` (from `start`) into `pieces`, touching only the
    markers that differ — comments and carets around them stay put. */
function pieceEdits(text: string, start: number, pieces: Piece[]) {
  const edits: { from: number; to: number; insert: string }[] = [];
  let at = start;
  let marks = '';
  const gap = (to: number) => {
    const old = text.slice(at - start, to - start);
    if (old !== marks) edits.push({ from: at, to, insert: marks });
    marks = '';
  };
  for (const p of pieces) {
    if (p.kind === 'mark') {
      marks += p.text;
      continue;
    }
    gap(p.char.from);
    if (p.src !== text.slice(p.char.from - start, p.char.to - start)) {
      edits.push({ from: p.char.from, to: p.char.to, insert: p.src });
    }
    at = p.char.to;
  }
  gap(start + text.length);
  return edits;
}

const bitCount = (n: number) => {
  let c = 0;
  for (let b = n; b; b &= b - 1) c += 1;
  return c;
};

/** Where the caret goes after `count` characters so that typing there has
    the formats `fmt`, and what must be switched for it to have them. */
function caretAmong(
  pieces: Piece[],
  start: number,
  count: number,
  fmt: number,
  link: RunLink | null
): { pos: number; pending: PendingMarks } {
  let pos = start;
  let seen = 0;
  let cur = 0;
  let curLink: RunLink | null = null;
  let best = { score: Infinity, pos: start, fmt: 0 };
  const consider = () => {
    if (seen !== count) return;
    const score = bitCount((cur ^ fmt) & OWN) + (curLink?.close !== link?.close ? 20 : 0);
    // Tags have no switch, so the caret stays out of one it is not needed in.
    const tags = bitCount((cur ^ fmt) & ~OWN) * 10;
    if (score + tags < best.score) best = { score: score + tags, pos, fmt: cur };
  };
  consider();
  for (const p of pieces) {
    if (p.kind === 'char') {
      pos += p.src.length;
      seen += 1;
    } else {
      pos += p.text.length;
      if (p.link) curLink = p.open ? p.link : null;
      else cur = p.open ? cur | p.fmt : cur & ~p.fmt;
    }
    consider();
  }
  const pending: PendingMarks = {};
  for (const m of MARKS) {
    if ((best.fmt ^ fmt) & MARK_BITS[m]) pending[m] = (fmt & MARK_BITS[m]) !== 0;
  }
  return { pos: best.pos, pending };
}

// --------------------------------------------------------- after every edit

type Kind = 'type' | 'enter' | 'paste' | 'replace' | 'delete';

function kindOf(tr: Transaction): Kind | null {
  const event = tr.annotation(Transaction.userEvent) ?? '';
  if (event === 'input') return 'enter';
  if (tr.isUserEvent(CELL_TYPING)) return null;
  if (tr.isUserEvent('input.type')) return 'type';
  if (tr.isUserEvent('input.paste') || tr.isUserEvent('input.drop')) return 'paste';
  if (tr.isUserEvent('move') || tr.isUserEvent('input.move')) return 'paste';
  if (tr.isUserEvent('input.replace')) return 'replace';
  if (tr.isUserEvent('delete')) return 'delete';
  return null;
}

/** Characters that may be markup being typed on purpose (`**bold**`,
    `[label](address)`): they go in as typed. */
function mayBeMarkup(before: string, text: string): boolean {
  if (text === '\\') return false;
  return /[*_~`[\]<>\\]/.test(text) || (text === ')' && /\]\([^()\s]*$/.test(before));
}

export const MARKUP = /[*_~`[<\\&]/;

const spaces = (c: RunChar) => /^\s+$/.test(c.vis);

function settle(tr: Transaction): TransactionSpec | null {
  const kind = kindOf(tr);
  if (!kind) return null;
  const start = tr.startState;
  const doc = tr.newDoc;
  const planned = tr.annotation(typedFormat);
  const changes: { fromA: number; toA: number; fromB: number; toB: number; text: string }[] = [];
  tr.changes.iterChanges((fromA, toA, fromB, toB, inserted) => {
    // Only a line's worth is ever looked at.
    changes.push({ fromA, toA, fromB, toB, text: inserted.sliceString(0, 2000) });
  });
  if (changes.length > 3000) return null;

  const models = new Map<number, LineRuns>();
  const modelAt = (n: number) => {
    let m = models.get(n);
    if (!m) models.set(n, (m = lineRuns(start.doc, n)));
    return m;
  };

  const lines = new Set<number>();
  for (const c of changes) {
    lines.add(doc.lineAt(c.fromB).number);
    lines.add(doc.lineAt(c.toB).number);
  }
  const back = tr.changes.invertedDesc;
  const head = tr.newSelection.main.head;
  const single = tr.newSelection.ranges.length === 1 && tr.newSelection.main.empty;

  const edits: { from: number; to: number; insert: string }[] = [];
  let caret: number | null = null;
  let pending: PendingMarks | null = null;

  for (const lineNo of [...lines].sort((a, b) => a - b)) {
    const line = doc.line(lineNo);
    const firstOld = start.doc.lineAt(back.mapPos(line.from, -1));
    const lastOld = start.doc.lineAt(back.mapPos(line.to, 1));
    const oldNos = new Set([firstOld.number, lastOld.number]);
    const near = changes.filter((c) => c.toB >= line.from && c.fromB <= line.to);
    for (const c of near) {
      oldNos.add(start.doc.lineAt(c.fromA).number);
      oldNos.add(start.doc.lineAt(c.toA).number);
    }
    const olds = [...oldNos].sort((a, b) => a - b);
    if (
      planned === undefined &&
      !MARKUP.test(line.text) &&
      !olds.some((n) => MARKUP.test(start.doc.line(n).text))
    ) {
      continue;
    }
    if (olds.some((n) => isRawLine(start, n))) continue;

    const from = line.from + contentStart(line.text);
    const chars: RunChar[] = [];
    let cut = false; // something hidden or half a character is in the way
    let known = false; // there was markup here to look after
    let gone: RunChar | null = null;
    for (const n of olds) {
      const { runs } = modelAt(n);
      if (hasMarkup(runs)) known = true;
      for (const c of runs.chars) {
        const hit = near.find((x) =>
          x.toA > x.fromA ? x.fromA < c.to && x.toA > c.from : x.fromA > c.from && x.fromA < c.to
        );
        if (hit && hit.toA === hit.fromA) cut = true;
        if (hit) {
          gone ??= c;
          continue;
        }
        const a = tr.changes.mapPos(c.from, 1);
        const b = tr.changes.mapPos(c.to, -1);
        if (a >= from && b <= line.to) chars.push({ ...c, from: a, to: b });
      }
    }
    if (cut) continue;

    // What went in, with the formats it takes on.
    let at = 0; // the formats at the edit
    let literal = planned !== undefined;
    let skip = false;
    let lone = false; // a `\` just before a line break
    for (const c of near) {
      if (c.toB < from) continue;
      const model = modelAt(start.doc.lineAt(c.fromA).number);
      const { runs } = model;
      const after = runs.chars.findIndex((x) => x.from >= c.fromA);
      const next = after < 0 ? null : runs.chars[after];
      const prev = runs.chars[(after < 0 ? runs.chars.length : after) - 1] ?? null;
      let link: RunLink | null;
      let fmt: number;
      if (c.toA > c.fromA && gone) {
        fmt = gone.fmt | (formatAt(runs, c.fromA) & OWN);
        const own = gone.link;
        link = own && chars.some((x) => x.link === own) ? own : null;
      } else {
        const both = (prev?.fmt ?? 0) & (next?.fmt ?? 0);
        fmt = formatAt(runs, c.fromA);
        fmt = (fmt & OWN) | (both & ~OWN);
        link = prev?.link && prev.link === next?.link ? prev.link : null;
      }
      if (planned !== undefined) fmt = (fmt & ~OWN) | planned;
      at = fmt;
      if (c.fromB === c.toB) continue;

      const escaping = prev?.vis === '\\' && prev.src === '\\' && !(prev.fmt & CODE);
      if (kind === 'enter' && escaping && c.text.startsWith('\n')) lone = true;
      if (kind === 'type' && planned === undefined) {
        const slash = c.text === '\\' || (escaping && /^[!-/:-@[-`{-~]/.test(c.text));
        if (slash) literal = true;
        else if (
          c.toA === c.fromA &&
          mayBeMarkup(start.doc.sliceString(start.doc.lineAt(c.fromA).from, c.fromA), c.text)
        ) {
          skip = true;
        }
      }
      // Replaced text is text, whatever is in it.
      if (kind === 'replace' && MARKUP.test(c.text)) literal = true;
      const a = Math.max(c.fromB, from);
      const b = Math.min(c.toB, line.to);
      if (b <= a) continue;
      const text = doc.sliceString(a, b);
      if (kind === 'paste') {
        const own = readRuns(text, { offset: a, defined: definesLink(doc) });
        const plain = !own.chars.some((x) => x.fmt || x.link);
        if (!plain) known = true;
        for (const x of own.chars) {
          chars.push(plain && !(fmt & CODE && x.src !== x.vis) ? { ...x, fmt, link } : x);
        }
      } else {
        let p = a;
        for (const ch of text) {
          chars.push({ ...charOf(ch, fmt, link), from: p, to: p + ch.length });
          p += ch.length;
        }
      }
    }
    if (skip || (!known && !literal && !lone)) continue;
    chars.sort((x, y) => x.from - y.from);

    const count = chars.filter((c) => c.to <= head).length;
    // Typing on after a space at a run's end: the space joins the run.
    if (planned !== undefined && planned) {
      const c = near[0];
      let i = chars.findIndex((x) => x.from >= c.fromB) - 1;
      const gap: number[] = [];
      while (i >= 0 && spaces(chars[i])) gap.push(i--);
      const carry = i >= 0 ? chars[i].fmt & planned : 0;
      if (carry) for (const k of gap) chars[k] = { ...chars[k], fmt: chars[k].fmt | carry };
    }

    const text = doc.sliceString(from, line.to);
    const now = readRuns(text, { offset: from, defined: definesLink(doc) });
    const here = single && head >= line.from && head <= line.to;
    let fmt = at;
    if (kind === 'enter') fmt = chars[count]?.fmt ?? 0;
    else if (kind === 'delete' && gone) {
      fmt = spaces(gone) ? (chars[count - 1]?.fmt ?? gone.fmt) : gone.fmt;
      fmt = (fmt & OWN) | ((chars[count - 1]?.fmt ?? 0) & (chars[count]?.fmt ?? 0) & ~OWN);
    }
    const before = chars[count - 1]?.link ?? null;
    const link = before && before === chars[count]?.link ? before : null;

    if (sameRuns(settleSpaces(chars), now.chars) && !lone) {
      if (here && kind !== 'enter') {
        const written = formatAt(now, head);
        const next: PendingMarks = {};
        for (const m of MARKS) {
          if ((written ^ fmt) & MARK_BITS[m]) next[m] = (fmt & MARK_BITS[m]) !== 0;
        }
        if (Object.keys(next).length > 0) pending = next;
      }
      continue;
    }
    const pieces = writeRuns(chars, {
      defined: definesLink(doc),
      lineBreakAfter: lineNo < doc.lines,
    });
    if (!pieces) continue;
    const shift = edits.reduce((n, e) => n + e.insert.length - (e.to - e.from), 0);
    edits.push(...pieceEdits(text, from, pieces));
    if (here) {
      const place = caretAmong(pieces, from + shift, count, fmt, link);
      caret = place.pos;
      if (kind !== 'enter' && Object.keys(place.pending).length > 0) pending = place.pending;
    }
  }

  if (edits.length === 0 && !pending) return null;
  const mapped = caret ?? (single && edits.length > 0 ? mapThrough(edits, head) : null);
  return {
    changes: edits,
    sequential: true,
    ...(mapped !== null ? { selection: EditorSelection.cursor(mapped) } : {}),
    ...(pending ? { effects: setPending.of(pending) } : {}),
  };
}

function mapThrough(edits: { from: number; to: number; insert: string }[], pos: number): number {
  let out = pos;
  for (const e of edits) if (e.to <= pos) out += e.insert.length - (e.to - e.from);
  return out;
}

export const keepRunsWhole = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged) return tr;
  const fix = settle(tr);
  return fix ? [tr, fix] : tr;
});

// ---------------------------------------------------------- format commands

/** Type `text` at `from` with exactly the formats `fmt`. */
export function typeFormatted(view: EditorView, from: number, text: string, fmt: number): void {
  view.dispatch({
    changes: { from, insert: text },
    selection: EditorSelection.cursor(from + text.length),
    annotations: typedFormat.of(fmt),
    scrollIntoView: true,
    userEvent: 'input.type',
  });
}

/** The formats typing at `pos` gets, by the text alone. */
export function writtenFormat(state: EditorState, pos: number): number {
  const line = state.doc.lineAt(pos);
  if (!MARKUP.test(line.text) || isRawLine(state, line.number)) return 0;
  return formatAt(lineRuns(state.doc, line.number).runs, pos);
}

interface Picked {
  lineNo: number;
  model: LineRuns;
  chosen: Set<number>;
}

/** The characters `from..to` takes in, line by line (prose lines only). */
function pick(state: EditorState, from: number, to: number): Picked[] {
  const out: Picked[] = [];
  const last = state.doc.lineAt(to).number;
  for (let n = state.doc.lineAt(from).number; n <= last; n++) {
    if (state.doc.line(n).length === 0 || isRawLine(state, n)) continue;
    const model = lineRuns(state.doc, n);
    const chosen = new Set<number>();
    model.runs.chars.forEach((c, i) => {
      if (c.from < to && c.to > from) chosen.add(i);
    });
    if (chosen.size > 0) out.push({ lineNo: n, model, chosen });
  }
  return out;
}

/** The formats every selected word has (spaces do not count). */
export function selectedFormat(state: EditorState, from: number, to: number): number {
  let fmt = -1;
  for (const { model, chosen } of pick(state, from, to)) {
    for (const i of chosen) if (!spaces(model.runs.chars[i])) fmt &= model.runs.chars[i].fmt;
  }
  return fmt === -1 ? 0 : fmt;
}

const LETTER = /^[\p{L}\p{N}]$/u;

/** The word around `pos`, when there are letters on both sides of it. */
function wordAround(state: EditorState, pos: number): { from: number; to: number } | null {
  const line = state.doc.lineAt(pos);
  if (isRawLine(state, line.number)) return null;
  const { chars } = lineRuns(state.doc, line.number).runs;
  const next = chars.findIndex((c) => c.from >= pos);
  if (next <= 0 || !LETTER.test(chars[next].vis) || !LETTER.test(chars[next - 1].vis)) return null;
  let a = next - 1;
  let b = next;
  while (a > 0 && LETTER.test(chars[a - 1].vis)) a -= 1;
  while (b + 1 < chars.length && LETTER.test(chars[b + 1].vis)) b += 1;
  return { from: chars[a].from, to: chars[b].to };
}

/** Rewrite the characters `change` picks out of `from..to`, keeping the same
    words selected (or the caret in the same place, `caret`). */
function rewrite(
  view: EditorView,
  picked: Picked[],
  change: (c: RunChar) => RunChar,
  caret: number | null
): boolean {
  const { state } = view;
  const changes: ChangeSpec[] = [];
  let shift = 0;
  let from = -1;
  let to = -1;
  for (const { model, chosen } of picked) {
    const chars = model.runs.chars.map((c, i) => (chosen.has(i) ? change(c) : c));
    const pieces = writeRuns(chars, { defined: definesLink(state.doc) });
    if (!pieces) continue;
    const edits = pieceEdits(state.sliceDoc(model.start, model.to), model.start, pieces);
    let pos = model.start + shift;
    let i = 0;
    for (const p of pieces) {
      const end = pos + (p.kind === 'char' ? p.src.length : p.text.length);
      if (p.kind === 'char') {
        if (chosen.has(i)) {
          if (from < 0) from = pos;
          to = end;
        }
        if (caret !== null && model.runs.chars[i].from === caret) caret = -pos - 1;
        i += 1;
      }
      pos = end;
    }
    for (const e of edits) shift += e.insert.length - (e.to - e.from);
    changes.push(...edits);
  }
  if (from < 0) return false;
  const main = state.selection.main;
  const selection =
    caret !== null
      ? EditorSelection.cursor(caret < 0 ? -caret - 1 : caret)
      : main.anchor > main.head
        ? EditorSelection.range(to, from)
        : EditorSelection.range(from, to);
  view.dispatch({ changes, selection, scrollIntoView: true, userEvent: 'input.format' });
  return true;
}

/** Switch a format on or off: over the selection (off when all of it has the
    format), over the word the caret is in, or for what is typed next. */
export function toggleFormat(view: EditorView, mark: InlineMark): void {
  const { state } = view;
  const bit = MARK_BITS[mark];
  const sel = state.selection.main;
  const word = sel.empty ? wordAround(state, sel.head) : null;
  if (!sel.empty || word) {
    const { from, to } = word ?? sel;
    const picked = pick(state, from, to);
    const on = (selectedFormat(state, from, to) & bit) === 0;
    rewrite(view, picked, (c) => withFormat(c, bit, on), word ? sel.head : null);
  } else if (!isRawLine(state, state.doc.lineAt(sel.head).number)) {
    const pending = { ...(state.field(pendingField, false) ?? {}) };
    const written = (writtenFormat(state, sel.head) & bit) !== 0;
    const next = !(pending[mark] ?? written);
    if (next === written) delete pending[mark];
    else pending[mark] = next;
    view.dispatch({ effects: setPending.of(pending) });
  }
  view.focus();
}
