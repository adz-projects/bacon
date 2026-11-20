// Moving formatted text between Bacon and other apps.
//
// Copy puts three things on the clipboard: Bacon's own markdown (so a paste
// back into Bacon keeps everything), HTML (so Word, mail and web editors keep
// the bold, headings and lists), and plain text with no markup at all (so a
// plain-text field never shows `**`). Paste takes Bacon's markdown first, then
// HTML converted to markdown, then plain text.

import { baconMarkdown } from './footnotes';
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
            const label = text.slice(marks[0].to, marks[1].from);
            const tail =
              url && url !== label && !url.startsWith('bacon-source:') ? ` (${url})` : '';
            cuts.push({ from: n.from, to: marks[0].to, insert: '' });
            cuts.push({ from: marks[1].from, to: n.to, insert: tail });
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

// ------------------------------------------------------------ HTML → markdown

/** Characters that would read as markup, escaped so pasted text stays text. */
function escapeInline(s: string): string {
  return s.replace(/([\\`*_~[\]])/g, '\\$1');
}

function escapeLineStart(s: string): string {
  return s.replace(/^(\s*)([#>+-]|\d+[.)])(?=\s)/, '$1\\$2');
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
  if (el.tagName === 'B' || el.tagName === 'STRONG') return true;
  const w = el.style?.fontWeight ?? '';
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

/** Inline content of an element as markdown on one line. */
function inline(node: Node): string {
  if (node.nodeType === Node.TEXT_NODE) {
    return escapeInline((node.textContent ?? '').replace(/\s+/g, ' '));
  }
  if (node.nodeType !== Node.ELEMENT_NODE) return '';
  const el = node as HTMLElement;
  if (el.tagName === 'BR') return '\n';
  if (el.tagName === 'STYLE' || el.tagName === 'SCRIPT' || el.tagName === 'HEAD') return '';
  let body = Array.from(el.childNodes).map(inline).join('');
  if (el.tagName === 'CODE') return body.trim() ? '`' + (el.textContent ?? '') + '`' : body;
  if (el.tagName === 'A') {
    const href = el.getAttribute('href') ?? '';
    if (/^(https?:|mailto:)/i.test(href) && body.trim()) return `[${body.trim()}](${href})`;
    return body;
  }
  // Markers go around the words, never around edge spaces.
  const wrap = (m: string) => {
    const lead = body.match(/^\s*/)![0];
    const trail = body.match(/\s*$/)![0];
    const core = body.trim();
    return core ? `${lead}${m}${core}${m}${trail}` : body;
  };
  if (isBold(el)) body = wrap('**');
  if (isItalic(el)) body = wrap('_');
  if (isStruck(el)) body = wrap('~~');
  return body;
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
function blocks(
  node: Node,
  out: string[],
  depth: number,
  listKind: 'ul' | 'ol' | null,
  start = 1
): void {
  let run = '';
  const flush = () => {
    const text = run.replace(/[ \t]+\n/g, '\n').trim();
    if (text) for (const l of text.split('\n')) out.push(escapeLineStart(l.trim()));
    run = '';
  };
  let n = start - 1;
  // Word's list paragraphs number per level, until a non-list block breaks
  // the run.
  const msoCounters = new Map<number, number>();
  for (const child of Array.from(node.childNodes)) {
    const el = child as HTMLElement;
    const tag = child.nodeType === Node.ELEMENT_NODE ? el.tagName : '';
    if (!BLOCKS.has(tag)) {
      run += inline(child);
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
      out.push(`${'  '.repeat(mso.level)}${marker}${mso.text}`);
      continue;
    }
    msoCounters.clear();
    if (/^H[1-6]$/.test(tag)) {
      const text = inline(el).replace(/\n/g, ' ').trim();
      if (text) out.push(`${'#'.repeat(Number(tag[1]))} ${text.replace(/^\*\*(.*)\*\*$/, '$1')}`);
    } else if (tag === 'UL' || tag === 'OL') {
      const s = tag === 'OL' ? parseInt(el.getAttribute('start') ?? '', 10) : NaN;
      blocks(
        el,
        out,
        depth + (listKind ? 1 : 0),
        tag === 'UL' ? 'ul' : 'ol',
        Number.isFinite(s) ? s : 1
      );
    } else if (tag === 'LI') {
      n += 1;
      const marker = listKind === 'ol' ? `${n}. ` : '- ';
      const indent = '  '.repeat(depth);
      const inner: string[] = [];
      blocks(el, inner, depth, listKind);
      const [first = '', ...rest] = inner;
      out.push(`${indent}${marker}${first.replace(/^\s+/, '')}`);
      for (const r of rest) out.push(/^\s*([-*+]|\d+\.) /.test(r) ? r : `${indent}  ${r}`);
    } else if (tag === 'BLOCKQUOTE') {
      const inner: string[] = [];
      blocks(el, inner, 0, null);
      for (const l of inner) out.push(`> ${l}`);
    } else if (tag === 'PRE') {
      out.push('```', ...(el.textContent ?? '').replace(/\n$/, '').split('\n'), '```');
    } else if (tag === 'TABLE') {
      const model = tableFromHtml(el);
      if (model) out.push(serializeTable(model));
      else blocks(el, out, depth, listKind);
    } else if (tag === 'TR') {
      const cells = Array.from(el.children).map((c) => inline(c).replace(/\n/g, ' ').trim());
      out.push(cells.join('\t'));
    } else {
      blocks(el, out, depth, listKind);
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
  blocks(doc.body, out, 0, null);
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
        'h1,h2,h3,h4,h5,h6,blockquote,pre,ul,ol,li,table,hr'
    ) !== null
  );
}

/** HTML as inline markdown on one line — for a table cell, which holds no
    blocks: emphasis, code and links kept, block boundaries become spaces. */
export function htmlToInlineMarkdown(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  const parts = Array.from(doc.body.childNodes).map((n) => {
    const s = inline(n);
    const el = n as HTMLElement;
    return n.nodeType === Node.ELEMENT_NODE && BLOCKS.has(el.tagName) ? `${s} ` : s;
  });
  return parts.join('').replace(/\s+/g, ' ').trim();
}
