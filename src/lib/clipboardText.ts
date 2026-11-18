// Moving formatted text between Bacon and other apps.
//
// Copy puts three things on the clipboard: Bacon's own markdown (so a paste
// back into Bacon keeps everything), HTML (so Word, mail and web editors keep
// the bold, headings and lists), and plain text with no markup at all (so a
// plain-text field never shows `**`). Paste takes Bacon's markdown first, then
// HTML converted to markdown, then plain text.

import { GFM, parser } from '@lezer/markdown';

const md = parser.configure(GFM);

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

/** Block structure as markdown lines. */
function blocks(node: Node, out: string[], depth: number, listKind: 'ul' | 'ol' | null): void {
  let run = '';
  const flush = () => {
    const text = run.replace(/[ \t]+\n/g, '\n').trim();
    if (text) for (const l of text.split('\n')) out.push(escapeLineStart(l.trim()));
    run = '';
  };
  let n = 0;
  for (const child of Array.from(node.childNodes)) {
    const el = child as HTMLElement;
    const tag = child.nodeType === Node.ELEMENT_NODE ? el.tagName : '';
    if (!BLOCKS.has(tag)) {
      run += inline(child);
      continue;
    }
    flush();
    if (/^H[1-6]$/.test(tag)) {
      const text = inline(el).replace(/\n/g, ' ').trim();
      if (text) out.push(`${'#'.repeat(Number(tag[1]))} ${text.replace(/^\*\*(.*)\*\*$/, '$1')}`);
    } else if (tag === 'UL' || tag === 'OL') {
      blocks(el, out, depth + (listKind ? 1 : 0), tag === 'UL' ? 'ul' : 'ol');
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
