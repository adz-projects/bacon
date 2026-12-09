// Copy, cut and paste that carry formatting the way a word processor does
// (see `@/lib/clipboardText`): other apps get HTML and markup-free plain text,
// Bacon gets its own markdown back, and HTML pasted from elsewhere arrives
// formatted.

import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { EditorSelection, type EditorState, type Extension } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { ensureSyntaxTree, syntaxTree } from '@codemirror/language';
import Markdown from '@/components/shared/Markdown';
import {
  BACON_MIME,
  htmlHasFormatting,
  htmlToMarkdown,
  markdownToPlain,
} from '@/lib/clipboardText';

const RUNS = new Set(['StrongEmphasis', 'Emphasis', 'Strikethrough', 'InlineCode', 'Link']);

/** The selection widened to whole formatted runs where it covers all of a
    run's text (selecting a bold word copies it bold, not with half its
    markup). */
function copyRange(state: EditorState, from: number, to: number): { from: number; to: number } {
  ensureSyntaxTree(state, Math.min(state.doc.length, to + 1), 100);
  let a = from;
  let b = to;
  syntaxTree(state).iterate({
    from,
    to,
    enter: (n) => {
      if (!RUNS.has(n.name)) return;
      const first = n.node.firstChild;
      const last = n.name === 'Link' ? n.node.firstChild?.nextSibling : n.node.lastChild;
      if (!first || !last) return;
      const textFrom = first.to;
      const textTo = n.name === 'Link' ? (last?.from ?? n.to) : last.from;
      if (from <= textFrom && to >= textTo) {
        a = Math.min(a, n.from);
        b = Math.max(b, n.to);
      }
    },
  });
  return { from: a, to: b };
}

/** The ranges to copy: each selection's, widened to whole runs. Several
    carets copy all of their selections, joined as separate lines. */
function fill(event: ClipboardEvent, view: EditorView): { from: number; to: number }[] | null {
  const { state } = view;
  if (!event.clipboardData) return null;
  const ranges = state.selection.ranges
    .filter((r) => r.to > r.from)
    .map((r) => copyRange(state, r.from, r.to));
  if (ranges.length === 0) return null;
  const markdown = ranges.map((r) => state.sliceDoc(r.from, r.to)).join('\n');
  event.clipboardData.setData(BACON_MIME, markdown);
  event.clipboardData.setData('text/plain', markdownToPlain(markdown));
  event.clipboardData.setData(
    'text/html',
    renderToStaticMarkup(createElement(Markdown, { text: markdown, linesAsParagraphs: true }))
  );
  event.preventDefault();
  return ranges;
}

export const richClipboard: Extension = EditorView.domEventHandlers({
  copy: (event, view) => fill(event, view) !== null,
  cut: (event, view) => {
    const ranges = fill(event, view);
    if (!ranges) return false;
    view.dispatch({
      changes: ranges,
      selection: EditorSelection.cursor(ranges[0].from),
      scrollIntoView: true,
      userEvent: 'delete.cut',
    });
    return true;
  },
  paste: (event, view) => {
    const data = event.clipboardData;
    if (!data) return false;
    const own = data.getData(BACON_MIME);
    const html = own ? '' : data.getData('text/html');
    // Plain text — and HTML that is only a plain-text wrapper, as copying
    // markdown source produces — is left to the default paste (and the address
    // auto-link), so its markers keep their meaning.
    const text = own || (html && htmlHasFormatting(html) ? htmlToMarkdown(html) : '');
    if (!text) return false;
    event.preventDefault();
    view.dispatch(view.state.replaceSelection(text), {
      scrollIntoView: true,
      userEvent: 'input.paste',
    });
    return true;
  },
});
