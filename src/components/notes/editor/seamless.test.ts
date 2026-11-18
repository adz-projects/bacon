// @vitest-environment happy-dom
// The editor as a word processor: keys act on what the reader sees, and the
// document's structure stays whole. Each case drives the real extensions.
import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView, keymap, runScopeHandlers } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import { ensureSyntaxTree } from '@codemirror/language';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { livePreview } from './livePreview';
import { autolink, wordProcessorTyping } from './formatting';
import { seamlessEditing } from './seamless';

function make(doc: string, anchor: number, head = anchor) {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      selection: { anchor, head },
      extensions: [
        history(),
        markdown({ base: markdownLanguage }),
        keymap.of([...defaultKeymap, ...historyKeymap, indentWithTab]),
        livePreview,
        autolink,
        wordProcessorTyping,
        seamlessEditing,
      ],
    }),
    parent: document.body,
  });
  view.focus = () => {};
  ensureSyntaxTree(view.state, doc.length, 1000);
  view.dispatch({}); // decorations over the full tree
  return view;
}

function press(view: EditorView, spec: string) {
  const parts = spec.split('-');
  const key = parts.pop()!;
  runScopeHandlers(
    view,
    new KeyboardEvent('keydown', {
      key,
      ctrlKey: parts.includes('Ctrl'),
      shiftKey: parts.includes('Shift'),
    }),
    'editor'
  );
  ensureSyntaxTree(view.state, view.state.doc.length, 1000);
  view.dispatch({});
}

function type(view: EditorView, text: string) {
  for (const ch of text) {
    const { from, to } = view.state.selection.main;
    const handled = view.state
      .facet(EditorView.inputHandler)
      .some((h) => h(view, from, to, ch, () => view.state.update({})));
    if (!handled) {
      view.dispatch({
        changes: { from, to, insert: ch },
        selection: { anchor: from + 1 },
        userEvent: 'input.type',
      });
    }
    ensureSyntaxTree(view.state, view.state.doc.length, 1000);
    view.dispatch({});
  }
}

const text = (v: EditorView) => v.state.doc.toString();
const head = (v: EditorView) => v.state.selection.main.head;

describe('the cursor moves over what is visible', () => {
  it('one arrow press crosses hidden bold markers', () => {
    // a **bold** b — from before the d, right goes past the d (staying in
    // bold), then over the closing ** and the space in one press.
    const v = make('a **bold** b', 7);
    press(v, 'ArrowRight');
    expect(head(v)).toBe(8);
    press(v, 'ArrowRight');
    expect(head(v)).toBe(11);
    press(v, 'ArrowLeft');
    expect(head(v)).toBe(10);
    press(v, 'ArrowLeft');
    expect(head(v)).toBe(7);
  });

  it('one press crosses a link’s hidden address', () => {
    const v = make('[docs](https://x.com) next', 5);
    press(v, 'ArrowRight');
    expect(head(v)).toBe(22);
  });

  it('left from a list item’s text goes straight to the line above', () => {
    const v = make('para\n- item', 7);
    press(v, 'ArrowLeft');
    expect(head(v)).toBe(4);
  });
});

describe('deleting keeps markup whole', () => {
  it('backspacing a bold word away leaves nothing behind (no ****)', () => {
    const v = make('**ab**', 4);
    press(v, 'Backspace');
    press(v, 'Backspace');
    expect(text(v)).toBe('');
  });

  it('backspace just after bold deletes its last letter, not a *', () => {
    const v = make('**ab** c', 6);
    press(v, 'Backspace');
    expect(text(v)).toBe('**a** c');
  });

  it('delete just before bold deletes its first letter', () => {
    const v = make('x **ab**', 2);
    press(v, 'Delete');
    expect(text(v)).toBe('x **b**');
  });

  it('deleting a selection that ends in hidden markers keeps them', () => {
    const v = make('a **bold** b', 6, 11);
    press(v, 'Backspace');
    expect(text(v)).toBe('a **bo**b');
  });
});

describe('document structure', () => {
  it('Enter at the start of a heading moves the heading down whole', () => {
    const v = make('para\n# Title', 7);
    press(v, 'Enter');
    expect(text(v)).toBe('para\n\n# Title');
  });

  it('Enter in the middle of a heading makes two headings', () => {
    const v = make('# Title here', 7);
    press(v, 'Enter');
    expect(text(v)).toBe('# Title\n# here');
  });

  it('Backspace at the start of a heading makes it body text', () => {
    const v = make('para\n# Title', 7);
    press(v, 'Backspace');
    expect(text(v)).toBe('para\nTitle');
  });

  it('Delete at a line end never glues a heading’s or bullet’s markup on', () => {
    const h = make('para\n# Title', 4);
    press(h, 'Delete');
    expect(text(h)).toBe('paraTitle');
    const l = make('para\n- item', 4);
    press(l, 'Delete');
    expect(text(l)).toBe('paraitem');
  });

  it('Enter on an empty item or quote line leaves the list or quote, with no blank line', () => {
    const l = make('- one\n- ', 8);
    press(l, 'Enter');
    type(l, 'after');
    expect(text(l)).toBe('- one\nafter');
    const q = make('> said\n> ', 9);
    press(q, 'Enter');
    type(q, 'after');
    expect(text(q)).toBe('> said\nafter');
  });

  it('the paragraph after a list or quote reads and behaves as a paragraph', () => {
    for (const doc of ['- one\nafter', '> said\nafter']) {
      const v = make(doc, doc.length);
      // Not drawn as part of the list or quote …
      const line = v.dom.querySelectorAll('.cm-line')[1];
      expect(line.className).not.toMatch(/cm-list-line|cm-quote/);
      // … and Enter there starts a plain line, not a bullet or a `>`.
      press(v, 'Enter');
      type(v, 'next');
      expect(text(v)).toBe(`${doc}\nnext`);
    }
  });

  it('list items nest and un-nest, and the top level outdents out of the list', () => {
    const v = make('- one\n- two', 11);
    press(v, 'Ctrl-}');
    expect(text(v)).toBe('- one\n  - two');
    press(v, 'Ctrl-{');
    expect(text(v)).toBe('- one\n- two');
    press(v, 'Ctrl-{');
    expect(text(v)).toBe('- one\ntwo');
    // Numbered items nest under the parent's text (3 spaces under `1. `).
    const o = make('1. one\n2. two', 13);
    press(o, 'Tab');
    expect(text(o)).toBe('1. one\n   2. two');
    press(o, 'Shift-Tab');
    expect(text(o)).toBe('1. one\n2. two');
  });

  it('typing before a heading’s hidden markup goes into the heading', () => {
    const v = make('para\n# Title', 5);
    type(v, 'X');
    expect(text(v)).toBe('para\n# XTitle');
  });

  it('Tab in a paragraph is a wide space, never code indentation', () => {
    const v = make('para', 0);
    press(v, 'Tab');
    expect(text(v)).toBe(' para');
  });
});

describe('typing stays literal where it should', () => {
  it('2*3*4 keeps its asterisks', () => {
    const v = make('', 0);
    type(v, '2*3*4');
    expect(text(v)).toBe('2*3\\*4');
  });

  it('# and > formatting can be undone back to the characters typed', () => {
    const v = make('', 0);
    type(v, '# ');
    expect(text(v)).toBe('# ');
    press(v, 'Ctrl-z');
    expect(text(v)).toBe('\\# ');
  });
});
