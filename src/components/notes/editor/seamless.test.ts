// @vitest-environment happy-dom
// The editor as a word processor: keys act on what the reader sees, and the
// document's structure stays whole. Each case drives the real extensions.
import { describe, expect, it } from 'vitest';
import { EditorSelection, EditorState } from '@codemirror/state';
import { EditorView, keymap, runScopeHandlers } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import { ensureSyntaxTree } from '@codemirror/language';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { Footnotes } from '@/lib/footnotes';
import { livePreview } from './livePreview';
import { tableEditing } from './tableWidget';
import { autolink, wordProcessorTyping } from './formatting';
import { seamlessEditing } from './seamless';

function make(doc: string, anchor: number, head = anchor, withTables = false) {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      selection: { anchor, head },
      extensions: [
        EditorState.allowMultipleSelections.of(true),
        history(),
        markdown({ base: markdownLanguage, extensions: Footnotes }),
        keymap.of([...defaultKeymap, ...historyKeymap, indentWithTab]),
        livePreview,
        withTables ? tableEditing : [],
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

  it('typing over a selection that takes in a hidden ** keeps the bold closed', () => {
    // The selection from the bold phrase's end to the line's end, then `--`.
    const v = make('A **bold phrase** and more.', 15, 27);
    type(v, '--');
    expect(text(v)).toBe('A **bold phrase—**');
    const w = make('A **bold phrase** and more.', 15, 27);
    type(w, 'x');
    expect(text(w)).toBe('A **bold phrasex**');
    expect(w.state.selection.main.head).toBe(16);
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

  it('Enter on an empty nested item outdents it, leaving no stray line', () => {
    const doc = '- one\n  - two';
    const v = make(doc, doc.length);
    press(v, 'Enter');
    press(v, 'Enter');
    expect(text(v)).toBe('- one\n  - two\n- ');
    type(v, 'x');
    expect(text(v)).toBe('- one\n  - two\n- x');
  });

  it('arrowing onto an empty top-level item after a nested one types into the item', () => {
    const v = make('- one\n  - two\n- ', 13);
    press(v, 'ArrowRight');
    type(v, 'q');
    expect(text(v)).toBe('- one\n  - two\n- q');
    const u = make('- one\n  - two\n- \nafter', 17);
    press(u, 'ArrowLeft');
    type(u, 'q');
    expect(text(u)).toBe('- one\n  - two\n- q\nafter');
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

describe('Backspace leaves a block in one press', () => {
  it('at a heading’s text start: the heading becomes body text', () => {
    const v = make('para\n# Title', 7);
    press(v, 'Backspace');
    expect(text(v)).toBe('para\nTitle');
  });

  it('at a heading line’s raw start: the # never glues onto the line above', () => {
    const v = make('para\n# Title', 5);
    press(v, 'Backspace');
    expect(text(v)).toBe('para\nTitle');
  });

  it('at a quote’s start: one level of > goes', () => {
    const v = make('> said', 2);
    press(v, 'Backspace');
    expect(text(v)).toBe('said');
  });

  it('at a top-level list item: the marker goes, the words stay', () => {
    const v = make('- one', 2);
    press(v, 'Backspace');
    expect(text(v)).toBe('one');
  });

  it('at a nested item: it outdents one level', () => {
    const v = make('- one\n  - two', 6);
    press(v, 'Backspace');
    expect(text(v)).toBe('- one\n- two');
  });

  it('at the start of a plain line: the lines join', () => {
    const v = make('one\ntwo', 4);
    press(v, 'Backspace');
    expect(text(v)).toBe('onetwo');
  });
});

describe('code blocks keep their fence', () => {
  it('Tab inside a code block indents code, not an em space', () => {
    const v = make('```js\ncode\n```', 6);
    press(v, 'Tab');
    expect(text(v)).toBe('```js\n  code\n```');
  });

  it('typing on the opening fence line goes into the block', () => {
    const v = make('```js\ncode\n```', 0);
    type(v, 'x');
    expect(text(v)).toBe('```js\nxcode\n```');
  });

  it('typing on the closing fence line appends to the block', () => {
    const v = make('```js\ncode\n```', 11);
    type(v, 'y');
    expect(text(v)).toBe('```js\ncodey\n```');
  });

  it('typing on an empty block’s fence line makes the first code line', () => {
    const v = make('```\n```', 0);
    type(v, 'x');
    expect(text(v)).toBe('```\nx\n```');
  });

  it('typing on an unclosed block’s fence line prepends to its only code line', () => {
    const v = make('```\ncode', 0);
    type(v, 'x');
    expect(text(v)).toBe('```\nxcode');
  });

  it('typing on a rule’s line starts a paragraph below it', () => {
    const v = make('one\n\n---\n\ntwo', 5);
    type(v, 'X');
    expect(text(v)).toBe('one\n\n---\nX\n\ntwo');
  });

  it('typing at the end of an empty task item stays in the item', () => {
    const v = make('- [ ]', 5);
    type(v, 'x');
    expect(text(v)).toBe('- [ ]x');
  });

  it('Delete never joins a line onto a fence', () => {
    const v = make('para\n```js\ncode\n```', 4);
    press(v, 'Delete');
    expect(text(v)).toBe('para\n```js\ncode\n```');
  });

  it('Backspace at a code line’s start never joins it onto the fence', () => {
    const v = make('```\n- item\n```', 4);
    press(v, 'Backspace');
    expect(text(v)).toBe('```\n- item\n```');
  });

  it('an empty line beside a fence can still be deleted', () => {
    const below = make('```\ncode\n```\n\nafter', 13);
    press(below, 'Backspace');
    expect(text(below)).toBe('```\ncode\n```\nafter');
    const above = make('para\n\n```\ncode\n```', 5);
    press(above, 'Delete');
    expect(text(above)).toBe('para\n```\ncode\n```');
  });

  it('a list-looking line inside code is literal to Tab', () => {
    const v = make('```\n- item\n```', 6);
    press(v, 'Tab');
    expect(text(v)).toBe('```\n  - item\n```');
  });

  it('typing at the start of a heading-looking code line stays in the code', () => {
    const v = make('```\n# not a heading\n```', 4);
    type(v, 'X');
    expect(text(v)).toBe('```\nX# not a heading\n```');
  });

  it('a word delete never takes half a fence line', () => {
    const v = make('```js\ncode\n```\nafter', 10);
    press(v, 'Ctrl-Delete');
    expect(text(v)).toBe('```js\ncode\n```\nafter');
  });
});

describe('typing where hidden markup sits', () => {
  it('at a nested item’s bullet goes into the item’s text', () => {
    const v = make('- one\n  - two', 8);
    type(v, 'X');
    expect(text(v)).toBe('- one\n  - Xtwo');
  });

  it('at the start of a continuation line keeps the indent', () => {
    const v = make('- item\n  more', 7);
    type(v, 'X');
    expect(text(v)).toBe('- item\n  Xmore');
  });
});

describe('multi-cursor', () => {
  it('arrows move every caret', () => {
    const doc = 'a **bold** x\nb **bold** y';
    const v = make(doc, 4);
    v.dispatch({
      selection: EditorSelection.create([EditorSelection.cursor(4), EditorSelection.cursor(17)], 0),
    });
    press(v, 'ArrowRight');
    expect(v.state.selection.ranges.map((r) => r.head)).toEqual([5, 18]);
  });
});

describe('drag-move keeps markup whole', () => {
  it('a moved bold word leaves no **** behind at the source', () => {
    const v = make('a **bold** b', 4);
    v.dispatch({
      changes: [
        { from: 4, to: 8, insert: '' },
        { from: 12, insert: ' bold' },
      ],
      selection: { anchor: 13 },
      userEvent: 'input.move',
    });
    expect(text(v)).toBe('a  b bold');
  });
});

describe('footnote chips', () => {
  it('Backspace after a reference deletes the chip', () => {
    const v = make('see[^1] x', 7);
    press(v, 'Backspace');
    expect(text(v)).toBe('see x');
  });

  it('Delete before a reference deletes the chip', () => {
    const v = make('see[^1] x', 3);
    press(v, 'Delete');
    expect(text(v)).toBe('see x');
  });

  it('arrows cross a chip in one press', () => {
    const v = make('see[^1] x', 3);
    press(v, 'ArrowRight');
    // Over the chip and the space after it, as over any hidden markup.
    expect(head(v)).toBe(8);
  });

  it('Backspace at a definition’s start leaves the note as a paragraph', () => {
    const v = make('para\n\n[^1]: the note', 6);
    press(v, 'Backspace');
    expect(text(v)).toBe('para\n\nthe note');
    const w = make('para\n\n[^1]: the note', 12);
    press(w, 'Backspace');
    expect(text(w)).toBe('para\n\nthe note');
  });

  it('Delete at the end of the line above a definition takes its marker, not its words', () => {
    const v = make('para\n[^1]: the note', 4);
    press(v, 'Delete');
    expect(text(v)).toBe('parathe note');
  });

  it('typing before a definition’s label goes into the note', () => {
    const v = make('[^1]: the note', 0);
    type(v, 'X');
    expect(text(v)).toBe('[^1]: Xthe note');
  });
});

describe('tables and the lines around them', () => {
  const doc = 'before\n| A |\n| --- |\n| 1 |\nafter';

  it('Delete at the end of the line above goes into the table’s first cell', () => {
    const v = make(doc, 6, 6, true);
    press(v, 'Delete');
    expect(text(v)).toBe(doc);
    expect(document.activeElement?.tagName).toBe('TH');
  });

  it('Backspace at the start of the line below goes into the last cell', () => {
    const v = make(doc, 27, 27, true);
    press(v, 'Backspace');
    expect(text(v)).toBe(doc);
    expect(document.activeElement?.tagName).toBe('TD');
  });
});
