// Moving formatted text between Bacon and other apps.
//
// Copy puts three things on the clipboard: Bacon's own markdown (so a paste
// back into Bacon keeps everything), HTML (so Word, mail and web editors keep
// the bold, headings and lists), and plain text with no markup at all (so a
// plain-text field never shows `**`). Paste takes Bacon's markdown first, then
// HTML converted to markdown, then plain text.

import { baconMarkdown } from './footnotes';
import { blockPrefixEnd } from './markdown';
import { decodeEntity } from './entities';
import {
  BOLD,
  CODE,
  ITALIC,
  STRIKE,
  SUB,
  SUP,
  charOf,
  drawnTag,
  readRuns,
  runsToMarkdown,
  type RunChar,
  type RunLink,
} from './runs';
import { serializeTable, type Align, type TableModel } from './table';

const md = baconMarkdown;

/** Bacon's own clipboard type: the markdown itself. */
export const BACON_MIME = 'application/x-bacon-markdown';

/** Markdown as plain text: every mark removed, bullets drawn as "•". */
export function markdownToPlain(text: string): string {
  const tree = md.parse(text);
  const cuts: { from: number; to: number; insert: string }[] = [];
  const spaceAfter = (to: number) => (text[to] === ' ' ? to + 1 : to);
  tree.iterate({
    enter: (n) => {
      switch (n.name) {
        case 'HeaderMark':
          cuts.push({ from: n.from, to: spaceAfter(n.to), insert: '' });
          break;
        case 'QuoteMark':
          cuts.push({ from: n.from, to: spaceAfter(n.to), insert: '' });
          break;
        case 'EmphasisMark':
        case 'StrikethroughMark':
        case 'CodeInfo':
          cuts.push({ from: n.from, to: n.to, insert: '' });
          break;
        case 'CodeMark':
          // A fence line goes whole; inline backticks just go.
          cuts.push({ from: n.from, to: n.to, insert: '' });
          break;
        case 'Escape':
          cuts.push({ from: n.from, to: n.from + 1, insert: '' });
          break;
        case 'HardBreak':
          if (text[n.from] === '\\') cuts.push({ from: n.from, to: n.from + 1, insert: '' });
          break;
        case 'Entity': {
          const ch = decodeEntity(text.slice(n.from, n.to));
          if (ch !== null) cuts.push({ from: n.from, to: n.to, insert: ch });
          break;
        }
        case 'HTMLTag': {
          const tag = drawnTag(text.slice(n.from, n.to));
          if (tag) cuts.push({ from: n.from, to: n.to, insert: tag.name === 'br' ? '\n' : '' });
          break;
        }
        case 'LinkReference':
          cuts.push({ from: n.from, to: n.to, insert: '' });
          return false;
        case 'ListMark':
          if (n.node.parent?.parent?.name === 'BulletList') {
            cuts.push({ from: n.from, to: n.to, insert: '•' });
          }
          break;
        case 'Link':
        case 'Image': {
          // [label](url) → label (url), unless the label is the address.
          const marks: { from: number; to: number }[] = [];
          let url = '';
          for (let c = n.node.firstChild; c; c = c.nextSibling) {
            if (c.name === 'LinkMark') marks.push({ from: c.from, to: c.to });
            else if (c.name === 'URL') url = text.slice(c.from, c.to);
          }
          if (marks.length >= 2) {
            const label = markdownToPlain(text.slice(marks[0].to, marks[1].from));
            const hidden = /^(bacon-|data:)/.test(url);
            const tail = url && url !== label && !hidden ? ` (${url})` : '';
            cuts.push({ from: n.from, to: n.to, insert: label + tail });
            return false;
          }
          break;
        }
        case 'Autolink':
          for (let c = n.node.firstChild; c; c = c.nextSibling) {
            if (c.name === 'LinkMark') cuts.push({ from: c.from, to: c.to, insert: '' });
          }
          return false;
        case 'Table': {
          // Rows as tab-separated text, the delimiter row gone, each cell
          // stripped of its own marks (a cell is a little document of its own).
          const rows: string[] = [];
          for (let r = n.node.firstChild; r; r = r.nextSibling) {
            if (r.name !== 'TableHeader' && r.name !== 'TableRow') continue;
            const cells: string[] = [];
            for (let c = r.firstChild; c; c = c.nextSibling) {
              if (c.name === 'TableCell') {
                cells.push(markdownToPlain(text.slice(c.from, c.to)).trim());
              }
            }
            rows.push(cells.join('\t'));
          }
          cuts.push({ from: n.from, to: n.to, insert: rows.join('\n') });
          return false;
        }
      }
      return undefined;
    },
  });
  cuts.sort((a, b) => a.from - b.from);
  let out = '';
  let pos = 0;
  for (const c of cuts) {
    if (c.from < pos) continue;
    out += text.slice(pos, c.from) + c.insert;
    pos = c.to;
  }
  out += text.slice(pos);
  return out.replace(/\n{3,}/g, '\n\n');
}

/** The start of a passage, for a card. */
export const shorten = (s: string, max = 120): string =>
  s.length > max ? `${s.slice(0, max)}…` : s;

/** A passage of a note as read, for quoting it back (a comment's card). The
    passage may start or stop inside formatting, so a marker without its pair
    goes too, and a link is its words alone. */
export function quoteText(passage: string): string {
  return passage
    .split('\n')
    .map((line) => {
      const { chars } = readRuns(line.slice(blockPrefixEnd(line)));
      return chars
        .map((c) => (c.src.length > 1 && c.src !== c.vis ? '\ue000' + c.vis : c.vis))
        .join('')
        .replace(/\]\((?:https?:|mailto:|bacon-)[^\s)]*\)?/g, '')
        .replace(/(?<!\ue000)(?:\*\*|~~)/g, '')
        .replace(/\ue000/g, '');
    })
    .join(' ')
    .replace(/\s+/g, ' ')
    .trim();
}

// ------------------------------------------------------------ HTML → markdown

/** A line's first characters, escaped where they would make it a list, a
    heading, a quote, a divider or a row under a heading. */
function escapeLineStart(s: string): string {
  return s
    .replace(/^(\s*)([#>+-]|#{2,6})(?=\s|$)/, '$1\\$2')
    .replace(/^(\s*)>/, '$1\\>')
    .replace(/^(\s*\d{1,9})([.)])(?=\s|$)/, '$1\\$2')
    .replace(/^(\s*)(?=[-=]{2,}[-=\s|:]*$)/, '$1\\')
    .replace(/^(\s*)\|/, '$1\\|');
}

/** Plain text as markdown that reads exactly as the text does: nothing in it
    is taken for markup, and spaces it starts with stay. */
export function literalMarkdown(text: string): string {
  return text
    .split('\n')
    .map((line) => {
      const lead = /^[ \t]*/.exec(line)![0];
      const rest = runsToMarkdown(
        [...line.slice(lead.length)].map((ch) => charOf(ch, 0, null, true))
      );
      return lead.replace(/\t/g, '\u2003').replace(/ /g, '\u00a0') + escapeLineStart(rest);
    })
    .join('\n');
}

const BLOCKS = new Set([
  'P',
  'DIV',
  'H1',
  'H2',
  'H3',
  'H4',
  'H5',
  'H6',
  'UL',
  'OL',
  'LI',
  'BLOCKQUOTE',
  'PRE',
  'TABLE',
  'TR',
  'SECTION',
  'ARTICLE',
  'HEADER',
  'FOOTER',
  'MAIN',
  'FIGURE',
]);

function isBold(el: HTMLElement): boolean {
  // (Google Docs wraps all it copies in a `<b>` of normal weight.)
  const w = el.style?.fontWeight ?? '';
  if (w === 'normal' || Number(w) < 600) return w === '' && /^(B|STRONG)$/.test(el.tagName);
  if (el.tagName === 'B' || el.tagName === 'STRONG') return true;
  return w === 'bold' || w === 'bolder' || Number(w) >= 600;
}

function isItalic(el: HTMLElement): boolean {
  return el.tagName === 'I' || el.tagName === 'EM' || el.style?.fontStyle === 'italic';
}

function isStruck(el: HTMLElement): boolean {
  return (
    el.tagName === 'S' ||
    el.tagName === 'DEL' ||
    el.tagName === 'STRIKE' ||
    (el.style?.textDecoration ?? '').includes('line-through')
  );
}

/** Inline content as formatted characters (a line break is a `\n`). Kept as
    characters until a whole line is known, so words half bold, spaces inside
    the bold and formats that overlap all come out as clean markdown. */
function collect(node: Node, fmt: number, link: RunLink | null, out: RunChar[]): void {
  if (node.nodeType === Node.TEXT_NODE) {
    for (const ch of (node.textContent ?? '').replace(/[^\S\u00a0]+/g, ' ')) {
      out.push(charOf(ch, fmt, link, true));
    }
    return;
  }
  if (node.nodeType !== Node.ELEMENT_NODE) return;
  const el = node as HTMLElement;
  const tag = el.tagName;
  if (tag === 'STYLE' || tag === 'SCRIPT' || tag === 'HEAD') return;
  if (tag === 'BR') {
    out.push(charOf('\n'));
    return;
  }
  if (tag === 'IMG') {
    const src = el.getAttribute('src') ?? '';
    if (!/^(https?:|bacon-image:)/i.test(src)) return;
    const alt = (el.getAttribute('alt') ?? '').replace(/[[\]\\\s]+/g, ' ').trim();
    const url = src.replace(/ /g, '%20').replace(/\(/g, '%28').replace(/\)/g, '%29');
    out.push({ src: `![${alt}](${url})`, vis: '', fmt: 0, link: null, from: -1, to: -1 });
    return;
  }
  let f = fmt;
  if (isBold(el)) f |= BOLD;
  if (isItalic(el)) f |= ITALIC;
  if (isStruck(el)) f |= STRIKE;
  if (tag === 'SUB') f |= SUB;
  if (tag === 'SUP') f |= SUP;
  if (tag === 'CODE') f |= CODE;
  let to = link;
  if (tag === 'A') {
    const href = el.getAttribute('href') ?? '';
    if (/^(https?:|mailto:)/i.test(href)) {
      const url = href.replace(/ /g, '%20').replace(/\(/g, '%28').replace(/\)/g, '%29');
      to = { open: '[', close: `](${url})` };
    }
  }
  for (const child of Array.from(el.childNodes)) collect(child, f, to, out);
}

/** Formatted characters as markdown, one line for each `\n` among them. */
function linesOf(chars: RunChar[]): string {
  const lines: RunChar[][] = [[]];
  for (const c of chars) {
    if (c.vis === '\n') lines.push([]);
    else lines[lines.length - 1].push(c);
  }
  return lines.map((l) => runsToMarkdown(l)).join('\n');
}

function inline(node: Node): string {
  const out: RunChar[] = [];
  collect(node, 0, null, out);
  return linesOf(out);
}

/** A Word list paragraph (`mso-list:l0 level1 lfo1` in its style): its
    nesting level, whether it is numbered, and its text without the bullet
    glyph Word puts in a span of its own. */
function msoListItem(el: HTMLElement): { level: number; ordered: boolean; text: string } | null {
  const m = /mso-list:\s*l\d+\s+level(\d+)/i.exec(el.getAttribute('style') ?? '');
  if (!m) return null;
  const clone = el.cloneNode(true) as HTMLElement;
  const ignores = Array.from(clone.querySelectorAll('span')).filter((s) =>
    /mso-list:\s*Ignore/i.test(s.getAttribute('style') ?? '')
  );
  let marker = '';
  for (const s of ignores) {
    if (ignores.some((o) => o !== s && o.contains(s))) continue;
    marker += s.textContent ?? '';
    s.remove();
  }
  return {
    level: Math.max(0, Number(m[1]) - 1),
    ordered: /^\s*[\da-z]+[.)]/i.test(marker),
    text: inline(clone).replace(/\s+/g, ' ').trim(),
  };
}

/** An HTML table as a pipe-table model: its first row becomes the header
    (GFM requires one), the cells' alignment kept. */
function tableFromHtml(el: HTMLElement): TableModel | null {
  const rows: string[][] = [];
  const aligns: Align[] = [];
  let first = true;
  for (const tr of Array.from(el.querySelectorAll('tr'))) {
    const cells = Array.from(tr.children).filter((c) => c.tagName === 'TD' || c.tagName === 'TH');
    if (cells.length === 0) continue;
    if (first) {
      for (const c of cells) {
        const a = (
          c.getAttribute('align') ||
          (c as HTMLElement).style?.textAlign ||
          ''
        ).toLowerCase();
        aligns.push(
          a === 'center' ? 'center' : a === 'right' ? 'right' : a === 'left' ? 'left' : null
        );
      }
      first = false;
    }
    rows.push(
      cells.map((c) =>
        inline(c)
          .replace(/\s*\n\s*/g, ' ')
          .trim()
      )
    );
  }
  if (rows.length === 0) return null;
  const width = Math.max(...rows.map((r) => r.length), aligns.length);
  while (aligns.length < width) aligns.push(null);
  const fit = (r: string[]) => Array.from({ length: width }, (_, i) => r[i] ?? '');
  return { rows: rows.map(fit), aligns };
}

/** Block structure as markdown lines. `start` is an ordered list's first
    number, so an `<ol start>` keeps its numbering. */
function blocks(node: Node, out: string[], listKind: 'ul' | 'ol' | null, start = 1): void {
  let run: RunChar[] = [];
  const flush = () => {
    const text = linesOf(run).trim();
    if (text) for (const l of text.split('\n')) out.push(escapeLineStart(l.trim()));
    run = [];
  };
  let n = start - 1;
  // Word's list paragraphs number per level, until a non-list block breaks
  // the run. Each level's text column is where the next level starts.
  const msoCounters = new Map<number, number>();
  const msoColumns: number[] = [0];
  for (const child of Array.from(node.childNodes)) {
    const el = child as HTMLElement;
    const tag = child.nodeType === Node.ELEMENT_NODE ? el.tagName : '';
    if (!BLOCKS.has(tag)) {
      // (A wrapper drawn inline may hold paragraphs, as Google Docs' does.)
      if (tag && el.querySelector('p,div,h1,h2,h3,h4,h5,h6,ul,ol,table,blockquote,pre')) {
        flush();
        blocks(el, out, listKind);
      } else collect(child, 0, null, run);
      continue;
    }
    flush();
    const mso = msoListItem(el);
    if (mso) {
      let marker = '- ';
      if (mso.ordered) {
        const k = (msoCounters.get(mso.level) ?? 0) + 1;
        msoCounters.set(mso.level, k);
        marker = `${k}. `;
      }
      const indent = msoColumns[mso.level] ?? 2 * mso.level;
      msoColumns.length = Math.min(msoColumns.length, mso.level + 1);
      msoColumns[mso.level + 1] = indent + marker.length;
      for (const level of msoCounters.keys()) if (level > mso.level) msoCounters.delete(level);
      out.push(`${' '.repeat(indent)}${marker}${mso.text}`);
      continue;
    }
    msoCounters.clear();
    if (/^H[1-6]$/.test(tag)) {
      const text = inline(el).replace(/\n/g, ' ').trim();
      if (text) out.push(`${'#'.repeat(Number(tag[1]))} ${text.replace(/^\*\*(.*)\*\*$/, '$1')}`);
    } else if (tag === 'UL' || tag === 'OL') {
      const s = tag === 'OL' ? parseInt(el.getAttribute('start') ?? '', 10) : NaN;
      const inner: string[] = [];
      blocks(el, inner, tag === 'UL' ? 'ul' : 'ol', Number.isFinite(s) ? s : 1);
      // A list put straight inside another belongs to the item before it.
      const indent = listKind === 'ol' ? '   ' : listKind === 'ul' ? '  ' : '';
      for (const l of inner) out.push(indent + l);
    } else if (tag === 'LI') {
      n += 1;
      const marker = listKind === 'ol' ? `${n}. ` : '- ';
      const inner: string[] = [];
      blocks(el, inner, null);
      const [first = '', ...rest] = inner;
      out.push(`${marker}${first.trimStart()}`);
      for (const r of rest) out.push(' '.repeat(marker.length) + r);
    } else if (tag === 'BLOCKQUOTE') {
      const inner: string[] = [];
      blocks(el, inner, null);
      for (const l of inner) out.push(`> ${l}`);
    } else if (tag === 'PRE') {
      out.push('```', ...(el.textContent ?? '').replace(/\n$/, '').split('\n'), '```');
    } else if (tag === 'TABLE') {
      const model = tableFromHtml(el);
      // (Blank lines: a table runs on into a line right below it.)
      if (model) out.push('', serializeTable(model), '');
      else blocks(el, out, listKind);
    } else if (tag === 'TR') {
      const cells = Array.from(el.children).map((c) => inline(c).replace(/\n/g, ' ').trim());
      out.push(cells.join('\t'));
    } else {
      blocks(el, out, listKind);
    }
  }
  flush();
}

/** HTML from another app as Bacon markdown: headings, bold, italic,
    strikethrough, links, lists, quotes and code kept; everything else as
    text (escaped, so stray `*` or `#` stay characters). */
export function htmlToMarkdown(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  const out: string[] = [];
  blocks(doc.body, out, null);
  return out
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** Whether HTML carries formatting of its own, or is just a plain-text
    wrapper (as copying markdown source from another editor produces). A
    plain wrapper's text is taken as it is, so its markers keep their meaning
    instead of being escaped into literal characters. */
export function htmlHasFormatting(html: string): boolean {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  return (
    doc.body.querySelector(
      'b,strong,i,em,a,code,s,del,strike,font,mark,sub,sup,span[style],' +
        'h1,h2,h3,h4,h5,h6,blockquote,pre,ul,ol,li,table,hr,img'
    ) !== null
  );
}

/** HTML as inline markdown on one line — for a table cell, which holds no
    blocks: emphasis, code and links kept, block boundaries become spaces. */
export function htmlToInlineMarkdown(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  const chars: RunChar[] = [];
  const visit = (node: Node) => {
    const el = node as HTMLElement;
    const holdsBlocks = node.nodeType === Node.ELEMENT_NODE && el.querySelector('p,div,li,tr');
    if (BLOCKS.has(el.tagName) || holdsBlocks) {
      chars.push(charOf(' '));
      if (holdsBlocks) Array.from(node.childNodes).forEach(visit);
      else for (const child of Array.from(node.childNodes)) collect(child, 0, null, chars);
      chars.push(charOf(' '));
    } else collect(node, 0, null, chars);
  };
  Array.from(doc.body.childNodes).forEach(visit);
  const line = chars.map((c) => (c.vis === '\n' ? charOf(' ') : c));
  const once = line.filter((c, i) => c.vis !== ' ' || (i > 0 && line[i - 1].vis !== ' '));
  return runsToMarkdown(once).trim();
}
