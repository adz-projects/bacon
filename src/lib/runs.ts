// A line of note text as the reader sees it: characters, each with its
// formats and its link, and none of the markup. The editor's rules work on
// this and write it back as markdown, so a format is never half closed, never
// ends in a space, never crosses another one and never shows its markers —
// whatever was typed, deleted, pasted or toggled.
//
// Reading: `readRuns(text)`. Writing: `writeRuns(chars)`, which checks its own
// result by reading it back.

import type { Element } from '@lezer/markdown';
import { baconMarkdown } from './footnotes';
import { decodeEntity } from './entities';

/** Format bits. The first four are Bacon's own formats; the rest are HTML
    tags found in imported text, shown formatted and kept as they are. */
export const BOLD = 1;
export const ITALIC = 2;
export const STRIKE = 4;
export const CODE = 8;
export const SUB = 16;
export const SUP = 32;
const TAG_BITS: Record<string, number> = {
  sub: SUB,
  sup: SUP,
  u: 64,
  ins: 128,
  mark: 256,
  small: 512,
  kbd: 1024,
};
/** Tags that mean one of Bacon's own formats. */
const TAG_FORMATS: Record<string, number> = {
  b: BOLD,
  strong: BOLD,
  i: ITALIC,
  em: ITALIC,
  s: STRIKE,
  del: STRIKE,
  strike: STRIKE,
};
const EMPHASIS = BOLD | ITALIC | STRIKE;
const MARKERS = new Map<number, string>([
  [BOLD, '**'],
  [ITALIC, '_'],
  [STRIKE, '~~'],
]);

/** A link around some characters: what comes before and after its label. */
export interface RunLink {
  open: string;
  close: string;
}

/** One visible character, or one thing that is not text (a picture, a
    footnote reference, a line break): `vis` is then empty. */
export interface RunChar {
  /** As written in the markdown (an escaped `*` is `\*`). */
  src: string;
  vis: string;
  fmt: number;
  link: RunLink | null;
  from: number;
  to: number;
}

interface Zone {
  from: number;
  to: number;
  fmt: number;
}

export interface Runs {
  chars: RunChar[];
  /** Where each format's text starts and ends, inside its markers. */
  zones: Zone[];
}

export interface HtmlTag {
  name: string;
  kind: 'open' | 'close' | 'void';
}

/** An inline HTML tag Bacon draws (`<sub>`, `</u>`, `<br>`), or null. */
export function drawnTag(src: string): HtmlTag | null {
  const m = /^<(\/?)([a-z]+\d?)(?:\s[^<>]*)?(\/?)>$/i.exec(src);
  if (!m) return null;
  const name = m[2].toLowerCase();
  if (name === 'br' || name === 'wbr') return { name, kind: 'void' };
  if (!(name in TAG_BITS) && !(name in TAG_FORMATS)) return null;
  return { name, kind: m[1] ? 'close' : 'open' };
}

const types = baconMarkdown.nodeSet.types;
const nameOf = (e: Element) => types[(e as unknown as { type: number }).type]?.name ?? '';
const kids = (e: Element) => (e as unknown as { children?: Element[] }).children ?? [];

const isSpace = (c: RunChar) => c.vis !== '' && /^\s+$/.test(c.vis);

export interface ReadOptions {
  /** Whether `[label]` has a definition in the note, so `[text][label]` is a link. */
  defined?: (label: string) => boolean;
  /** Added to every position (where `text` starts in the document). */
  offset?: number;
}

/** Read one line's inline markdown (its block prefix already taken off). */
export function readRuns(text: string, opts: ReadOptions = {}): Runs {
  const base = opts.offset ?? 0;
  const chars: RunChar[] = [];
  const zones: Zone[] = [];
  const plain = (from: number, to: number, fmt: number, link: RunLink | null) => {
    let p = from;
    for (const ch of text.slice(from, to)) {
      chars.push({ src: ch, vis: ch, fmt, link, from: base + p, to: base + p + ch.length });
      p += ch.length;
    }
  };
  const thing = (e: Element, vis: string, fmt: number, link: RunLink | null) => {
    chars.push({
      src: text.slice(e.from, e.to),
      vis,
      fmt,
      link,
      from: base + e.from,
      to: base + e.to,
    });
  };
  const zone = (from: number, to: number, fmt: number) =>
    zones.push({ from: base + from, to: base + to, fmt });

  const walk = (els: Element[], from: number, to: number, fmt: number, link: RunLink | null) => {
    let pos = from;
    for (let i = 0; i < els.length; i++) {
      const e = els[i];
      if (e.from < pos || e.to > to) continue;
      plain(pos, e.from, fmt, link);
      pos = e.to;
      const name = nameOf(e);
      const inner = kids(e);
      if (name === 'StrongEmphasis' || name === 'Emphasis' || name === 'Strikethrough') {
        const bit = name === 'Emphasis' ? ITALIC : name === 'Strikethrough' ? STRIKE : BOLD;
        const a = inner[0].to;
        const b = inner[inner.length - 1].from;
        zone(a, b, bit);
        walk(inner.slice(1, -1), a, b, fmt | bit, link);
      } else if (name === 'InlineCode') {
        const a = inner[0].to;
        const b = inner[inner.length - 1].from;
        zone(a, b, CODE);
        plain(a, b, fmt | CODE, link);
      } else if (name === 'Escape') {
        thing(e, text.slice(e.from + 1, e.to), fmt, link);
      } else if (name === 'Entity') {
        const vis = decodeEntity(text.slice(e.from, e.to));
        if (vis === null) plain(e.from, e.to, fmt, link);
        else thing(e, vis, fmt, link);
      } else if (name === 'Image' || name === 'FootnoteReference') {
        const whole = name === 'FootnoteReference' || inner.some((c) => nameOf(c) === 'URL');
        if (whole) thing(e, '', fmt, link);
        else plain(e.from, e.to, fmt, link);
      } else if (name === 'Autolink') {
        const own = { open: '<', close: '>' };
        plain(e.from + 1, e.to - 1, fmt, own);
      } else if (name === 'Link') {
        const marks = inner.filter((c) => nameOf(c) === 'LinkMark');
        const label = inner.find((c) => nameOf(c) === 'LinkLabel');
        const target =
          inner.some((c) => nameOf(c) === 'URL') ||
          (label !== undefined &&
            (opts.defined?.(text.slice(label.from + 1, label.to - 1)) ?? false));
        if (marks.length >= 2 && target) {
          const a = marks[0].to;
          const b = marks[1].from;
          if (a >= b) thing(e, '', fmt, link);
          else {
            const own = { open: text.slice(e.from, a), close: text.slice(b, e.to) };
            walk(
              inner.filter((c) => c.from >= a && c.to <= b),
              a,
              b,
              fmt,
              own
            );
          }
        } else {
          walk(
            inner.filter((c) => !/^Link/.test(nameOf(c))),
            e.from,
            e.to,
            fmt,
            link
          );
        }
      } else if (name === 'HTMLTag') {
        const tag = drawnTag(text.slice(e.from, e.to));
        const end = tag?.kind === 'open' ? closingTag(text, els, i, tag.name) : -1;
        if (tag?.kind === 'void') thing(e, '', fmt, link);
        else if (tag && end > 0) {
          const bit = TAG_BITS[tag.name] ?? TAG_FORMATS[tag.name];
          zone(e.to, els[end].from, bit);
          walk(els.slice(i + 1, end), e.to, els[end].from, fmt | bit, link);
          pos = els[end].to;
          i = end;
        } else plain(e.from, e.to, fmt, link);
      } else {
        plain(e.from, e.to, fmt, link);
      }
    }
    plain(pos, to, fmt, link);
  };
  walk(baconMarkdown.parseInline(text, 0) as unknown as Element[], 0, text.length, 0, null);
  return { chars, zones };
}

function closingTag(text: string, els: Element[], open: number, name: string): number {
  let depth = 0;
  for (let i = open + 1; i < els.length; i++) {
    if (nameOf(els[i]) !== 'HTMLTag') continue;
    const tag = drawnTag(text.slice(els[i].from, els[i].to));
    if (tag?.name !== name) continue;
    if (tag.kind === 'open') depth += 1;
    else if (depth === 0) return i;
    else depth -= 1;
  }
  return -1;
}

/** The formats text typed at `pos` would get, going by the markers around it. */
export function formatAt(runs: Runs, pos: number): number {
  let fmt = 0;
  for (const z of runs.zones) if (z.from <= pos && pos <= z.to) fmt |= z.fmt;
  return fmt;
}

/** Whether the line has anything hidden in it at all. */
export function hasMarkup(runs: Runs): boolean {
  return runs.chars.some((c) => c.fmt !== 0 || c.link !== null || c.src !== c.vis);
}

/** The visible text (a thing that is not text counts as U+FFFC). */
export function visibleOf(chars: RunChar[]): string {
  return chars.map((c) => c.vis || '\ufffc').join('');
}

// ----------------------------------------------------------------- writing

export type Piece =
  | { kind: 'char'; char: RunChar; src: string }
  | { kind: 'mark'; text: string; open: boolean; fmt: number; link: RunLink | null; pair: number };

interface Style {
  /** Italic always as `*`. */
  stars: boolean;
  /** Escape the characters that could be read as markup. */
  escape: RegExp | null;
  /** Leave italic off punctuation at a run's edges. */
  trimItalic: boolean;
  /** Formats that cover just a link go inside its label. */
  inLabel: boolean;
}

const ESCAPES = /^[*_~`[\]<&]$/;
/** Ways of writing a line, the usual one first; the first that reads back
    right is used. */
const STYLES: Style[] = [null, /^[*_~`]$/, ESCAPES].flatMap((escape) =>
  [false, true].flatMap((trimItalic) =>
    [false, true].flatMap((inLabel) =>
      [false, true].map((stars) => ({ stars, escape, trimItalic, inLabel }))
    )
  )
);

const WORDISH = /[^\s\p{P}\p{S}]/u;
const ASCII_PUNCT = /^[!-/:-@[-`{-~]/;

export interface WriteOptions extends ReadOptions {
  /** A line break follows, so a `\` at the end would vanish into it. */
  lineBreakAfter?: boolean;
}

/** The markdown for `chars`, as pieces (characters and the markers between
    them), or null when no way of writing them reads back the same. Italic is
    given up before that: part of a word in italics can, rarely, sit against
    something `*` cannot. */
export function writeRuns(chars: RunChar[], opts: WriteOptions = {}): Piece[] | null {
  const settled = settleSpaces(chars);
  for (const style of STYLES) {
    const pieces = emit(settled, style, opts.lineBreakAfter ?? false);
    const back = readRuns(textOf(pieces), opts).chars;
    if (sameRuns(settled, back, style.trimItalic)) return pieces;
  }
  if (chars.some((c) => c.fmt & ITALIC)) {
    return writeRuns(
      chars.map((c) => ({ ...c, fmt: c.fmt & ~ITALIC })),
      opts
    );
  }
  return null;
}

export function textOf(pieces: Piece[]): string {
  return pieces.map((p) => (p.kind === 'char' ? p.src : p.text)).join('');
}

/** `chars` as a markdown string, falling back to their plain source. */
export function runsToMarkdown(chars: RunChar[], opts: WriteOptions = {}): string {
  const pieces = writeRuns(chars, opts);
  return pieces ? textOf(pieces) : chars.map((c) => c.src).join('');
}

/** Whether two lines read the same: the same characters with the same
    formats and links. Formats on spaces do not show, except the ones that
    draw a line or a box. */
export function sameRuns(a: RunChar[], b: RunChar[], looseItalic = false): boolean {
  if (a.length !== b.length) return false;
  const seen = (c: RunChar) => {
    if (isSpace(c)) return c.fmt & ~EMPHASIS;
    return looseItalic && !WORDISH.test(c.vis) ? c.fmt & ~ITALIC : c.fmt;
  };
  return a.every((x, i) => {
    const y = b[i];
    return (
      x.vis === y.vis &&
      (x.vis !== '' || x.src === y.src) &&
      seen(x) === seen(y) &&
      (x.link?.close ?? '') === (y.link?.close ?? '')
    );
  });
}

/** A space is bold (or italic) only between two bold characters: that is what
    joins two bold words into one run and keeps a run from ending in a space. */
export function settleSpaces(chars: RunChar[]): RunChar[] {
  const out = chars.slice();
  let i = 0;
  while (i < out.length) {
    if (!isSpace(out[i])) {
      i += 1;
      continue;
    }
    let j = i;
    while (j < out.length && isSpace(out[j])) j += 1;
    const around = i > 0 && j < out.length ? out[i - 1].fmt & out[j].fmt : 0;
    for (let k = i; k < j; k++) {
      const strike = out[k].fmt & around & STRIKE;
      const fmt = (out[k].fmt & ~EMPHASIS) | (around & (BOLD | ITALIC)) | strike;
      if (fmt !== out[k].fmt) out[k] = { ...out[k], fmt };
    }
    i = j;
  }
  return out;
}

type Item = { fmt: number; link: RunLink | null };

const sameLink = (a: RunLink | null, b: RunLink | null) =>
  a === b || (a !== null && b !== null && a.close === b.close && a.open === b.open);

function has(c: RunChar, item: Item): boolean {
  return item.link ? sameLink(c.link, item.link) : (c.fmt & item.fmt) !== 0;
}

function emit(input: RunChar[], style: Style, lineBreakAfter: boolean): Piece[] {
  const chars = style.trimItalic ? trimItalics(input) : input;
  const pieces: Piece[] = [];
  const stack: (Item & { pair: number })[] = [];
  let pairs = 0;
  const lengthFrom = (i: number, item: Item) => {
    let j = i;
    while (j < chars.length && has(chars[j], item)) j += 1;
    return j - i;
  };
  const mark = (item: Item & { pair: number }, open: boolean) =>
    pieces.push({ kind: 'mark', text: '', open, fmt: item.fmt, link: item.link, pair: item.pair });

  for (let i = 0; i <= chars.length; i++) {
    const c = i < chars.length ? chars[i] : null;
    let keep = 0;
    while (keep < stack.length && c && has(c, stack[keep])) keep += 1;
    // Code holds only text: it closes for anything that opens inside it.
    if (c && stack[keep - 1]?.fmt === CODE) {
      const held = stack.slice(0, keep).reduce((f, s) => f | s.fmt, 0);
      if (c.fmt & ~held || (c.link && !stack.slice(0, keep).some((s) => s.link))) keep -= 1;
    }
    while (stack.length > keep) mark(stack.pop()!, false);
    if (!c) break;
    const want: Item[] = [];
    if (c.link && !stack.some((s) => s.link)) want.push({ fmt: 0, link: c.link });
    for (let bit = 1; bit <= c.fmt; bit <<= 1) {
      if (c.fmt & bit && !stack.some((s) => s.fmt === bit)) want.push({ fmt: bit, link: null });
    }
    // Longest first, so what ends first is innermost; code holds only text.
    want.sort((x, y) => {
      if (x.fmt === CODE || y.fmt === CODE) return x.fmt === CODE ? 1 : -1;
      const lx = lengthFrom(i, x);
      const ly = lengthFrom(i, y);
      if (lx !== ly) return ly - lx;
      if (!!x.link !== !!y.link) return !!x.link === style.inLabel ? -1 : 1;
      return x.fmt - y.fmt;
    });
    for (const item of want) {
      const opened = { ...item, pair: pairs++ };
      stack.push(opened);
      mark(opened, true);
    }
    pieces.push({ kind: 'char', char: c, src: c.src });
  }
  return spell(moveOffSpaces(pieces), style, lineBreakAfter);
}

/** Emphasis markers never sit against a space inside their run: they move
    over it, and a run left empty goes. */
function moveOffSpaces(pieces: Piece[]): Piece[] {
  const space = (p: Piece | undefined) => p?.kind === 'char' && isSpace(p.char);
  const emphasis = (p: Piece) => p.kind === 'mark' && (p.fmt & EMPHASIS) !== 0;
  const out = pieces.slice();
  for (let i = 0; i < out.length; i++) {
    const p = out[i];
    if (!emphasis(p) || p.kind !== 'mark' || p.open) continue;
    let j = i;
    while (j > 0 && space(out[j - 1])) j -= 1;
    if (j < i) out.splice(j, 0, ...out.splice(i, 1));
  }
  for (let i = out.length - 1; i >= 0; i--) {
    const p = out[i];
    if (!emphasis(p) || p.kind !== 'mark' || !p.open) continue;
    let j = i;
    while (j + 1 < out.length && space(out[j + 1])) j += 1;
    if (j > i) out.splice(j, 0, ...out.splice(i, 1));
  }
  for (let i = 0; i + 1 < out.length;) {
    const a = out[i];
    const b = out[i + 1];
    if (a.kind === 'mark' && b.kind === 'mark' && a.open && !b.open && a.pair === b.pair) {
      out.splice(i, 2);
      i = Math.max(0, i - 1);
    } else i += 1;
  }
  return out;
}

function trimItalics(chars: RunChar[]): RunChar[] {
  const out = chars.slice();
  const on = (i: number) => i >= 0 && i < out.length && (out[i].fmt & ITALIC) !== 0;
  const clear = (i: number) => (out[i] = { ...out[i], fmt: out[i].fmt & ~ITALIC });
  for (let i = 0; i < out.length; i++) {
    if (on(i) && !on(i - 1) && !WORDISH.test(out[i].vis)) clear(i);
  }
  for (let i = out.length - 1; i >= 0; i--) {
    if (on(i) && !on(i + 1) && !WORDISH.test(out[i].vis)) clear(i);
  }
  return out;
}

const tagFor = (fmt: number) =>
  Object.keys(TAG_BITS).find((name) => TAG_BITS[name] === fmt) ?? 'span';

/** Give every marker its characters, now that its neighbours are known. */
function spell(pieces: Piece[], style: Style, lineBreakAfter: boolean): Piece[] {
  const out = pieces.map((p) => ({ ...p }));
  // Code: a fence longer than any run of backticks inside.
  for (let i = 0; i < out.length; i++) {
    const p = out[i];
    if (p.kind === 'char') {
      if (style.escape && p.src === p.char.vis && !(p.char.fmt & CODE) && style.escape.test(p.src))
        p.src = '\\' + p.src;
      continue;
    }
    if (p.link) p.text = p.open ? p.link.open : p.link.close;
    else if (p.fmt === CODE) {
      const j = p.open
        ? out.findIndex((q) => q.kind === 'mark' && !q.open && q.pair === p.pair)
        : i;
      const k = p.open ? i : out.findIndex((q) => q.kind === 'mark' && q.open && q.pair === p.pair);
      const text = out
        .slice(k + 1, j)
        .map((q) => (q.kind === 'char' ? q.src : ''))
        .join('');
      const longest = Math.max(0, ...(text.match(/`+/g) ?? []).map((r) => r.length));
      p.text = '`'.repeat(longest + 1);
    } else if (p.fmt === ITALIC) p.text = style.stars ? '*' : '_';
    else if (MARKERS.has(p.fmt)) p.text = MARKERS.get(p.fmt)!;
    else p.text = p.open ? `<${tagFor(p.fmt)}>` : `</${tagFor(p.fmt)}>`;
  }
  const str = (i: number) => {
    const p = out[i];
    return p === undefined ? '' : p.kind === 'char' ? p.src : p.text;
  };
  // `_` cannot format part of a word; `*` can.
  if (!style.stars) {
    for (let i = 0; i < out.length; i++) {
      const p = out[i];
      if (p.kind !== 'mark' || p.fmt !== ITALIC || !p.open) continue;
      const j = out.findIndex((q) => q.kind === 'mark' && !q.open && q.pair === p.pair);
      const close = out[j];
      if (close?.kind !== 'mark') continue;
      if (WORDISH.test(str(i - 1).slice(-1)) || WORDISH.test(str(j + 1).slice(0, 1))) {
        p.text = '*';
        close.text = '*';
      }
    }
  }
  // A backslash that is text must not escape what follows it.
  for (let i = 0; i < out.length; i++) {
    const p = out[i];
    if (p.kind !== 'char' || p.src !== '\\' || p.char.fmt & CODE) continue;
    const next = str(i + 1);
    if (next ? ASCII_PUNCT.test(next) : lineBreakAfter && i === out.length - 1) p.src = '\\\\';
  }
  return out;
}

// ------------------------------------------------------------ small helpers

/** A plain character for the model; `literal` escapes one that is markup. */
export function charOf(
  vis: string,
  fmt = 0,
  link: RunLink | null = null,
  literal = false
): RunChar {
  const src = literal && !(fmt & CODE) && /^[\\`*_~[\]<&]$/.test(vis) ? '\\' + vis : vis;
  return { src, vis, fmt, link, from: -1, to: -1 };
}

/** `c` with a format switched on or off. Going into code its escape goes,
    coming out of code it is escaped where needed. */
export function withFormat(c: RunChar, bit: number, on: boolean): RunChar {
  const fmt = on ? c.fmt | bit : c.fmt & ~bit;
  if (fmt === c.fmt || (bit === CODE && c.vis === '')) return c;
  if (bit !== CODE) return { ...c, fmt };
  return { ...c, fmt, src: on ? c.vis : charOf(c.vis, 0, null, true).src };
}
