// A table cell's text, formatted on the page and markdown in the note. The
// cell is drawn from its characters (`@/lib/runs`) and read back into them
// after each edit, so what is typed into bold is bold and no marker shows.

import { hrefFor } from '@/lib/linkify';
import {
  BOLD,
  CODE,
  ITALIC,
  STRIKE,
  charOf,
  drawnTag,
  hasMarkup,
  readRuns,
  runsToMarkdown,
  type RunChar,
  type RunLink,
} from '@/lib/runs';

const HTML_ESC: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' };
const esc = (s: string) => s.replace(/[&<>"]/g, (ch) => HTML_ESC[ch]);

/** The elements a cell's formats are drawn with, outermost first. */
const TAGS: [number, string][] = [
  [BOLD, 'strong'],
  [ITALIC, 'em'],
  [STRIKE, 's'],
  [CODE, 'code'],
  [16, 'sub'],
  [32, 'sup'],
  [64, 'u'],
  [128, 'ins'],
  [256, 'mark'],
  [512, 'small'],
  [1024, 'kbd'],
];
/** What an element in a cell means, the ones browsers make included. */
const BITS: Record<string, number> = {
  ...Object.fromEntries(TAGS.map(([bit, tag]) => [tag.toUpperCase(), bit])),
  B: BOLD,
  I: ITALIC,
  STRIKE,
  DEL: STRIKE,
};

const urlOf = (link: RunLink) => /^\]\(\s*<?([^\s>)]*)/.exec(link.close)?.[1] ?? '';

/** Something in the text that is not text: a footnote's number, a picture's
    name. It is one character to the caret, and goes whole. */
function thingHtml(c: RunChar): string {
  const at = `contenteditable="false" data-src="${esc(c.src)}"`;
  if (c.src.startsWith('[^')) return `<sup ${at}>${esc(c.src.slice(2, -1))}</sup>`;
  if (drawnTag(c.src)) return `<span ${at}> </span>`;
  const alt = /^!\[([^\]]*)\]/.exec(c.src)?.[1].trim();
  return `<span class="cm-image-missing" ${at}>${esc(alt ? `Picture: ${alt}` : 'Picture')}</span>`;
}

function textHtml(text: string, linked: boolean): string {
  if (linked) return esc(text);
  // Bare addresses are links to the reader, with nothing written for it.
  return text
    .split(/(\s+)/)
    .map((word) => {
      const url = /^(https?:\/\/|www\.)\S*[^\s.,;:!?)]/i.exec(word)?.[0];
      const href = url ? hrefFor(url) : null;
      if (!url || !href) return esc(word);
      return `<a data-bare href="${esc(href)}" title="${esc(href)}">${esc(url)}</a>${esc(word.slice(url.length))}`;
    })
    .join('');
}

export function charsHtml(chars: RunChar[]): string {
  let out = '';
  let i = 0;
  while (i < chars.length) {
    const { link } = chars[i];
    let end = i;
    while (end < chars.length && chars[end].link === link) end += 1;
    let inner = '';
    while (i < end) {
      const { fmt } = chars[i];
      let text = '';
      let part = '';
      while (i < end && chars[i].fmt === fmt) {
        const c = chars[i++];
        if (c.vis !== '') {
          text += c.vis;
          continue;
        }
        part += textHtml(text, link !== null) + thingHtml(c);
        text = '';
      }
      part += textHtml(text, link !== null);
      for (const [bit, tag] of [...TAGS].reverse()) {
        if (fmt & bit) part = `<${tag}>${part}</${tag}>`;
      }
      inner += part;
    }
    if (link) {
      const url = link.open === '<' ? 'x' : urlOf(link);
      const href = /^(https?:|mailto:)/i.test(url) ? ` href="${esc(url)}" title="${esc(url)}"` : '';
      out += `<a data-open="${esc(link.open)}" data-close="${esc(link.close)}"${href}>${inner}</a>`;
    } else out += inner;
  }
  return out;
}

/** A cell's markdown as inline HTML; everything in it that is not drawn is
    escaped text. */
export function cellHtml(text: string): string {
  return charsHtml(readRuns(text).chars);
}

interface Spot {
  char: RunChar;
  node: Node;
  /** Where in `node` the character is (a text node), or -1: the node itself. */
  at: number;
}

function walk(cell: HTMLElement): Spot[] {
  const out: Spot[] = [];
  const visit = (node: Node, fmt: number, link: RunLink | null) => {
    if (node.nodeType === Node.TEXT_NODE) {
      let at = 0;
      for (const ch of node.textContent ?? '') {
        // (Browsers type a space at an edge as a no-break one.)
        out.push({ char: charOf(/[\n\u00a0]/.test(ch) ? ' ' : ch, fmt, link), node, at });
        at += ch.length;
      }
      return;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) return;
    const el = node as HTMLElement;
    if (el.dataset.src !== undefined) {
      const char = { src: el.dataset.src, vis: '', fmt, link, from: -1, to: -1 };
      out.push({ char, node, at: -1 });
      return;
    }
    let own = link;
    if (el.tagName === 'A' && el.dataset.close !== undefined) {
      own = { open: el.dataset.open ?? '[', close: el.dataset.close };
    }
    for (const c of Array.from(el.childNodes)) visit(c, fmt | (BITS[el.tagName] ?? 0), own);
  };
  for (const c of Array.from(cell.childNodes)) visit(c, 0, null);
  return out;
}

export function readCell(cell: HTMLElement): RunChar[] {
  return walk(cell).map((s) => s.char);
}

export function charsMarkdown(chars: RunChar[]): string {
  return runsToMarkdown(chars).trim();
}

/** The selection in a cell, in characters; null when it is elsewhere. */
export function cellSelection(cell: HTMLElement): { from: number; to: number } | null {
  const sel = window.getSelection();
  if (!sel || sel.rangeCount === 0) return null;
  const range = sel.getRangeAt(0);
  if (!cell.contains(range.startContainer) || !cell.contains(range.endContainer)) return null;
  const spots = walk(cell);
  const index = (node: Node, offset: number) => {
    const here = document.createRange();
    here.setStart(node, offset);
    let n = 0;
    for (const s of spots) {
      const before =
        s.at < 0 ? here.comparePoint(s.node, 0) < 0 : here.comparePoint(s.node, s.at) < 0;
      if (!before) break;
      n += 1;
    }
    return n;
  };
  const from = index(range.startContainer, range.startOffset);
  return { from, to: range.collapsed ? from : index(range.endContainer, range.endOffset) };
}

export function selectInCell(cell: HTMLElement, from: number, to = from): void {
  const spots = walk(cell);
  const range = document.createRange();
  const place = (n: number, start: boolean) => {
    // Just after the character before it, so typing goes on in its format.
    const prev = spots[n - 1];
    const next = spots[n];
    const spot = (start && from !== to) || !prev ? next : prev;
    let node: Node = cell;
    let offset = 0;
    if (spot === undefined) offset = cell.childNodes.length;
    else if (spot.at < 0) {
      node = spot.node.parentNode ?? cell;
      offset =
        Array.from(node.childNodes).indexOf(spot.node as ChildNode) + (spot === prev ? 1 : 0);
    } else {
      node = spot.node;
      offset = spot.at + (spot === prev ? spot.char.vis.length : 0);
    }
    if (start) range.setStart(node, offset);
    else range.setEnd(node, offset);
  };
  place(from, true);
  place(to, false);
  const sel = window.getSelection();
  sel?.removeAllRanges();
  sel?.addRange(range);
}

/** After typing `typed` with the caret at `caret`: what to put right about
    it. Typing at a link's end is text after the link; `**x**` just closed is
    bold, and what follows has the format `after`. Null when the cell already shows what it should. */
export function settleTyping(
  chars: RunChar[],
  caret: number,
  typed: string
): { chars: RunChar[]; caret: number; after: number | null } | null {
  const count = [...typed].length;
  const at = caret - count;
  const link = chars[caret - 1]?.link ?? null;
  if (
    link &&
    chars[at - 1]?.link?.close === link.close &&
    chars[caret]?.link?.close !== link.close
  ) {
    return {
      chars: chars.map((c, i) => (i >= at && i < caret ? { ...c, link: null } : c)),
      caret,
      after: null,
    };
  }
  if (!/[*_~`)]$/.test(typed)) return null;
  // (Markers typed inside bold text add to the bold.)
  const around = chars[caret - 1]?.fmt ?? 0;
  if (around & CODE) return null;
  let start = caret;
  while (start > 0) {
    const c = chars[start - 1];
    if (c.fmt !== around || c.link || c.vis === '') break;
    start -= 1;
  }
  const text = chars
    .slice(start, caret)
    .map((c) => c.vis)
    .join('');
  const runs = readRuns(text);
  const last = runs.chars[runs.chars.length - 1];
  // Only when the marker just typed closed something.
  if (!hasMarkup(runs) || !last || last.to >= text.length) return null;
  // `**z*` is a `**z**` still being typed, not a star before an italic z.
  const opened = runs.chars.filter((c) => c.fmt !== 0)[0];
  const marker = text[text.length - 1];
  if (opened && !opened.link && runs.chars[runs.chars.indexOf(opened) - 1]?.src === marker) {
    return null;
  }
  return {
    chars: [
      ...chars.slice(0, start),
      ...runs.chars.map((c) => ({ ...c, fmt: c.fmt | around })),
      ...chars.slice(caret),
    ],
    caret: start + runs.chars.length,
    after: around,
  };
}
