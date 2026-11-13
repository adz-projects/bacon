// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { ensureSyntaxTree } from '@codemirror/language';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import {
  activeMarks,
  applyLink,
  autolink,
  linkContext,
  removeLink,
  toggleMark,
  toggleQuote,
} from './formatting';

/** A real editor over `doc` with the selection `[from, to]`, parsed as the app parses it. */
function makeView(doc: string, from: number, to = from) {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      selection: { anchor: from, head: to },
      extensions: [markdown({ base: markdownLanguage }), autolink],
    }),
    parent: document.body,
  });
  ensureSyntaxTree(view.state, view.state.doc.length, 1000);
  // happy-dom's selection events feed back into CodeMirror mid-update; the
  // commands under test only call focus() as a courtesy.
  view.focus = () => {};
  return view;
}

/** Type one character the way the browser would, honouring input handlers. */
function type(view: EditorView, text: string) {
  const { from, to } = view.state.selection.main;
  const handlers = view.state.facet(EditorView.inputHandler);
  const handled = handlers.some((h) => h(view, from, to, text, () => view.state.update({})));
  if (!handled) {
    view.dispatch({
      changes: { from, to, insert: text },
      selection: { anchor: from + text.length },
    });
  }
  ensureSyntaxTree(view.state, view.state.doc.length, 1000);
}

describe('toggling formats on a real view', () => {
  it('bolds a selection and reports it as bold', () => {
    const view = makeView('make it bold now', 8, 12);
    toggleMark(view, 'bold');
    expect(view.state.doc.toString()).toBe('make it **bold** now');
    ensureSyntaxTree(view.state, view.state.doc.length, 1000);
    const { from, to } = view.state.selection.main;
    expect(view.state.sliceDoc(from, to)).toBe('bold');
    expect(activeMarks(view.state).bold).toBe(true);
    // And toggling again takes it off.
    toggleMark(view, 'bold');
    expect(view.state.doc.toString()).toBe('make it bold now');
    view.destroy();
  });

  it('strikethrough, italic and code use their own markers', () => {
    const view = makeView('one two three', 4, 7);
    toggleMark(view, 'strike');
    expect(view.state.doc.toString()).toBe('one ~~two~~ three');
    ensureSyntaxTree(view.state, view.state.doc.length, 1000);
    expect(activeMarks(view.state).strike).toBe(true);
    toggleMark(view, 'strike');
    toggleMark(view, 'italic');
    expect(view.state.doc.toString()).toBe('one _two_ three');
    toggleMark(view, 'italic');
    toggleMark(view, 'code');
    expect(view.state.doc.toString()).toBe('one `two` three');
    view.destroy();
  });

  it('reports nothing for plain text', () => {
    const view = makeView('plain text', 2, 5);
    expect(activeMarks(view.state)).toEqual({
      bold: false,
      italic: false,
      strike: false,
      code: false,
      link: false,
    });
    view.destroy();
  });

  it('quotes and un-quotes the selected lines', () => {
    const view = makeView('one\ntwo', 0, 7);
    toggleQuote(view);
    expect(view.state.doc.toString()).toBe('> one\n> two');
    toggleQuote(view);
    expect(view.state.doc.toString()).toBe('one\ntwo');
    view.destroy();
  });
});

describe('links', () => {
  it('turns the selected text into a link and reports it', () => {
    const view = makeView('see the docs here', 8, 12);
    const ctx = linkContext(view.state);
    expect(ctx).toMatchObject({ text: 'docs', url: '', existing: false });
    applyLink(view, ctx, 'example.com', ctx.text);
    expect(view.state.doc.toString()).toBe('see the [docs](https://example.com) here');
    ensureSyntaxTree(view.state, view.state.doc.length, 1000);
    view.destroy();
  });

  it('edits and removes an existing link', () => {
    const doc = 'a [site](https://x.com) b';
    const view = makeView(doc, 5);
    expect(activeMarks(view.state).link).toBe(true);
    const ctx = linkContext(view.state);
    expect(ctx).toEqual({ from: 2, to: 23, text: 'site', url: 'https://x.com', existing: true });
    applyLink(view, ctx, 'https://y.org', 'site');
    expect(view.state.doc.toString()).toBe('a [site](https://y.org) b');
    ensureSyntaxTree(view.state, view.state.doc.length, 1000);
    removeLink(view, linkContext(view.state));
    expect(view.state.doc.toString()).toBe('a site b');
    view.destroy();
  });
});

describe('auto-linking as you type', () => {
  it('links a web address when a space follows it', () => {
    const view = makeView('see https://example.com', 23);
    type(view, ' ');
    expect(view.state.doc.toString()).toBe('see [https://example.com](https://example.com) ');
    expect(view.state.selection.main.head).toBe(view.state.doc.length);
    view.destroy();
  });

  it('links an email address and keeps sentence punctuation outside the link', () => {
    const view = makeView('write me@example.com.', 21);
    type(view, ' ');
    expect(view.state.doc.toString()).toBe('write [me@example.com](mailto:me@example.com). ');
    view.destroy();
  });

  it('leaves ordinary words, existing links and code alone', () => {
    for (const doc of [
      'hello',
      '[x](https://example.com)',
      '`https://example.com`',
      '```\nhttps://example.com',
    ]) {
      const view = makeView(doc, doc.length);
      type(view, ' ');
      expect(view.state.doc.toString()).toBe(doc + ' ');
      view.destroy();
    }
  });
});
