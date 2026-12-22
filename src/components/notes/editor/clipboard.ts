// Copy, cut and paste that carry formatting the way a word processor does
// (see `@/lib/clipboardText`): other apps get HTML and markup-free plain text,
// Bacon gets its own markdown back, and HTML pasted from elsewhere arrives
// formatted. A paste fits in where it lands: words into a sentence, lines
// into a list as items, into a quote as quoted lines, into code as they are.

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { EditorSelection, type EditorState, type Extension } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import Markdown from '@/components/shared/Markdown';
import {
  BACON_MIME,
  htmlHasFormatting,
  htmlToMarkdown,
  literalMarkdown,
  markdownToPlain,
} from '@/lib/clipboardText';
import { separateParagraphs } from '@/lib/markdown';
import { CODE } from '@/lib/runs';
import { expectPlainPaste, isPlainPasteKey, takePlainPaste } from '@/lib/pastePlain';
import { contentStart, copyMarkdown, isCodeLine, writtenFormat } from './wholeRuns';

/** Put the selections on the clipboard. Several carets copy all of theirs,
    joined as separate lines. */
function fill(event: ClipboardEvent, view: EditorView): boolean {
  const { state } = view;
  if (!event.clipboardData) return false;
  const ranges = state.selection.ranges.filter((r) => !r.empty);
  if (ranges.length === 0) return false;
  const markdown = ranges.map((r) => copyMarkdown(state, r.from, r.to)).join('\n');
  event.clipboardData.setData(BACON_MIME, markdown);
  event.clipboardData.setData('text/plain', markdownToPlain(markdown));
  event.clipboardData.setData(
    'text/html',
    renderToStaticMarkup(
      createElement(Markdown, { text: separateParagraphs(markdown), linesAsParagraphs: true })
    )
  );
  event.preventDefault();
  return true;
}

const LIST = /^(\s*)([-*+]|\d{1,9}[.)])[ \t]+(\[[ xX]\][ \t]+)?/;
const QUOTE = /^(?:[ \t]*>[ \t]?)+/;
/** A line that belongs to something bigger than itself, or is a divider. */
const RAW = /^\s*(?:```|~~~|\||(?:[-*_][ \t]*){3,}$)/;

const isBlock = (line: string) => RAW.test(line) || contentStart(line) > 0;

/** What to insert, and where, for `text` pasted over `from..to`. */
export function fitPaste(
  state: EditorState,
  from: number,
  to: number,
  text: string
): { from: number; to: number; insert: string; caret: number } {
  const { doc } = state;
  const lines = text.replace(/\r\n?/g, '\n').replace(/\n+$/, '').split('\n');
  const line = doc.lineAt(from);
  const prefix = line.text.slice(0, contentStart(line.text));
  // A line selected whole takes in its hidden bullet and the line break after
  // it: neither is what the paste replaces.
  if (to > line.to && to === doc.lineAt(to).from) to = doc.line(doc.lineAt(to).number - 1).to;
  if (from < line.from + prefix.length) from = Math.min(line.from + prefix.length, line.to);
  if (to < from) to = from;
  const before = doc.sliceString(line.from + prefix.length, from);
  const after = doc.sliceString(to, doc.lineAt(to).to);
  const bare = (s: string) => s.slice(contentStart(s));
  const done = (body: string, lead = '', tail = '') => ({
    from,
    to,
    insert: lead + body + tail,
    caret: from + lead.length + body.length,
  });

  if (lines.length === 1 && !RAW.test(lines[0])) {
    // Words into a line: the line stays the kind of line it is.
    const alone = prefix === '' && before.trim() === '' && after.trim() === '';
    return done(alone ? lines[0] : bare(lines[0]));
  }

  const inBlock = !lines.some((l) => RAW.test(l));
  const list = inBlock ? LIST.exec(prefix) : null;
  const quote = inBlock ? QUOTE.exec(prefix)?.[0] : undefined;
  if (list) {
    const [, indent, marker, task] = list;
    let number = parseInt(marker, 10);
    const out = [bare(lines[0])];
    for (const l of lines.slice(1)) {
      if (l.trim() === '') continue;
      if (LIST.test(l) || /^\s/.test(l)) out.push(indent + l);
      else {
        const mark = Number.isFinite(number) ? `${(number += 1)}${marker.slice(-1)}` : marker;
        out.push(`${indent}${mark} ${task ? '[ ] ' : ''}${bare(l)}`);
      }
    }
    return done(out.join('\n'));
  }
  if (quote) {
    const [first, ...rest] = lines;
    return done([bare(first), ...rest.map((l) => quote + l.replace(QUOTE, ''))].join('\n'));
  }
  const last = lines[lines.length - 1];
  const lead = (before.trim() !== '' || prefix !== '') && isBlock(lines[0]) ? '\n' : '';
  const tail = after.trim() !== '' && isBlock(last) ? (/^\s*\|/.test(last) ? '\n\n' : '\n') : '';
  // (The space that stood before what follows would start its new line.)
  if (tail && doc.sliceString(to, to + 1) === ' ') to += 1;
  return done(lines.join('\n'), lead, tail);
}

export interface PasteOptions {
  /** Keep a picture for this note; resolves to its address. */
  keepImage?: (picture: Blob) => Promise<string>;
  /** Something could not be pasted. */
  onProblem?: (message: string) => void;
}

function insert(view: EditorView, text: string) {
  const { state } = view;
  if (state.selection.ranges.length > 1) {
    view.dispatch(state.replaceSelection(text), { scrollIntoView: true, userEvent: 'input.paste' });
    return;
  }
  const sel = state.selection.main;
  const plan = fitPaste(state, sel.from, sel.to, text);
  view.dispatch({
    changes: { from: plan.from, to: plan.to, insert: plan.insert },
    selection: EditorSelection.cursor(plan.caret),
    scrollIntoView: true,
    userEvent: 'input.paste',
  });
}

/** Pictures on the clipboard: kept first, then written where the caret is. */
async function pastePictures(view: EditorView, files: File[], o: PasteOptions) {
  try {
    const out: string[] = [];
    for (const file of files) out.push(`![](${await o.keepImage!(file)})`);
    insert(view, out.join('\n'));
  } catch (e) {
    o.onProblem?.(e instanceof Error ? e.message : String(e));
  }
}

/** Pictures inside pasted HTML come as data, or as files only the other app
    can read: the first are kept, the second cannot be. */
async function pasteWithPictures(view: EditorView, html: string, o: PasteOptions) {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  let lost = 0;
  let why = '';
  for (const img of Array.from(doc.querySelectorAll('img'))) {
    const src = img.getAttribute('src') ?? '';
    if (/^https?:/i.test(src)) continue;
    const m = /^data:(image\/[a-z+]+);base64,(.+)$/i.exec(src);
    try {
      if (!m || !o.keepImage) throw new Error('');
      const bytes = Uint8Array.from(atob(m[2]), (ch) => ch.charCodeAt(0));
      img.setAttribute('src', await o.keepImage(new Blob([bytes], { type: m[1] })));
    } catch (e) {
      lost += 1;
      why = e instanceof Error ? e.message : String(e);
      img.remove();
    }
  }
  const text = htmlToMarkdown(doc.body.innerHTML);
  if (text) insert(view, text);
  if (lost > 0) {
    o.onProblem?.(
      why || (lost === 1 ? 'A picture could not be pasted' : `${lost} pictures could not be pasted`)
    );
  }
}

export function richClipboard(o: PasteOptions = {}): Extension {
  return EditorView.domEventHandlers({
    keydown: (event) => {
      if (isPlainPasteKey(event)) expectPlainPaste();
      return false;
    },
    copy: (event, view) => fill(event, view),
    cut: (event, view) => {
      if (!fill(event, view)) return false;
      const ranges = view.state.selection.ranges.filter((r) => !r.empty);
      view.dispatch({
        changes: ranges.map((r) => ({ from: r.from, to: r.to })),
        selection: EditorSelection.cursor(ranges[0].from),
        scrollIntoView: true,
        userEvent: 'delete.cut',
      });
      return true;
    },
    paste: (event, view) => {
      const data = event.clipboardData;
      if (!data) return false;
      const asPlain = takePlainPaste();
      const { state } = view;
      const plain = data.getData('text/plain').replace(/\r\n?/g, '\n');
      const sel = state.selection.main;
      const inCode =
        isCodeLine(state, state.doc.lineAt(sel.from).number) ||
        (writtenFormat(state, sel.from) & CODE) !== 0;
      if (inCode) {
        // Code takes the characters as they are. (Backticks hold one line.)
        if (!plain) return false;
        event.preventDefault();
        const block = isCodeLine(state, state.doc.lineAt(sel.from).number);
        view.dispatch(state.replaceSelection(block ? plain : plain.replace(/\n+/g, ' ')), {
          scrollIntoView: true,
          userEvent: block ? 'input.paste' : 'input.replace',
        });
        return true;
      }
      if (asPlain) {
        if (!plain) return false;
        event.preventDefault();
        insert(view, literalMarkdown(plain));
        return true;
      }
      const own = data.getData(BACON_MIME);
      const html = own ? '' : data.getData('text/html');
      const pictures = Array.from(data.files).filter((f) => f.type.startsWith('image/'));
      if (!own && pictures.length > 0 && o.keepImage && !plain.trim()) {
        event.preventDefault();
        void pastePictures(view, pictures, o);
        return true;
      }
      // Plain text — and HTML that is only a plain-text wrapper, as copying
      // markdown source produces — keeps its markers' meaning.
      const rich = html !== '' && htmlHasFormatting(html);
      if (rich && /<img\b[^>]*\bsrc=["']?(?!https?:)/i.test(html)) {
        event.preventDefault();
        void pasteWithPictures(view, html, o);
        return true;
      }
      const text = own || (rich ? htmlToMarkdown(html) : plain);
      if (!text) return false;
      event.preventDefault();
      insert(view, text);
      return true;
    },
  });
}
