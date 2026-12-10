// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView, keymap, runScopeHandlers } from '@codemirror/view';
import { defaultKeymap, deleteCharBackward, history, undo } from '@codemirror/commands';
import { ensureSyntaxTree } from '@codemirror/language';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { Footnotes } from '@/lib/footnotes';
import { resolveBindings } from '@/lib/hotkeys';
import {
  activeMarks,
  applyLink,
  autolink,
  linkCardAt,
  linkContext,
  removeLink,
  toggleMark,
  citeContext,
  insertBelow,
  replaceRange,
  selectionBubble,
  toggleQuote,
  wordProcessorTyping,
  lineBreakPoint,
  smartDash,
  smartTypography,
} from './formatting';
import { useConfigStore } from '@/stores/configStore';
import type { Config } from '@/lib/types';

/** A real editor over `doc` with the selection `[from, to]`, parsed as the app parses it. */
function makeView(doc: string, from: number, to = from) {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      selection: { anchor: from, head: to },
      extensions: [
        markdown({ base: markdownLanguage, extensions: Footnotes }),
        keymap.of(defaultKeymap),
        autolink,
        wordProcessorTyping,
        history(),
      ],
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
      userEvent: 'input.type',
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

  it('formats a link whole, never cutting through its hidden syntax', () => {
    const doc = 'see [site](https://x.com) now';
    // The label alone, the label plus a hidden bracket, and text before it.
    for (const [from, to, want] of [
      [5, 9, 'see **[site](https://x.com)** now'],
      [4, 9, 'see **[site](https://x.com)** now'],
      [5, 25, 'see **[site](https://x.com)** now'],
      [0, 9, '**see [site](https://x.com)** now'],
      [6, 8, 'see [s**it**e](https://x.com) now'],
    ] as const) {
      const view = makeView(doc, from, to);
      toggleMark(view, 'bold');
      expect(view.state.doc.toString()).toBe(want);
      view.destroy();
    }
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

  it('quoting keeps a heading a heading, and un-quoting gives it back', () => {
    const view = makeView('# Title', 0, 7);
    toggleQuote(view);
    expect(view.state.doc.toString()).toBe('> # Title');
    toggleQuote(view);
    expect(view.state.doc.toString()).toBe('# Title');
    view.destroy();
  });

  it('quoting keeps list markers, including 1)', () => {
    const view = makeView('1) item', 0, 7);
    toggleQuote(view);
    expect(view.state.doc.toString()).toBe('> 1) item');
    toggleQuote(view);
    expect(view.state.doc.toString()).toBe('1) item');
    view.destroy();
  });

  it('a blank line inside a quoted selection keeps the quote one block', () => {
    const view = makeView('one\n\ntwo', 0, 8);
    toggleQuote(view);
    expect(view.state.doc.toString()).toBe('> one\n>\n> two');
    toggleQuote(view);
    expect(view.state.doc.toString()).toBe('one\n\ntwo');
    view.destroy();
  });
});

describe('the link hover card', () => {
  it('shows a written link with its target and a removal range', () => {
    const view = makeView('a [site](https://x.com) b', 5);
    const card = linkCardAt(view.state, 5);
    expect(card).toMatchObject({ href: 'https://x.com', caret: 3 });
    expect(card?.remove).toMatchObject({ from: 2, to: 23, text: 'site', existing: true });
    view.destroy();
  });

  it('shows a bare address with no removal (no markup to take off)', () => {
    const view = makeView('see https://x.com now', 8);
    const card = linkCardAt(view.state, 8);
    expect(card).toMatchObject({ href: 'https://x.com', remove: null });
    view.destroy();
  });

  it('shows an autolink and an email', () => {
    const view = makeView('<https://x.com>', 5);
    expect(linkCardAt(view.state, 5)?.href).toBe('https://x.com');
    view.destroy();
    const mail = makeView('write me@x.com', 8);
    expect(linkCardAt(mail.state, 8)?.href).toBe('mailto:me@x.com');
    mail.destroy();
  });

  it('shows nothing off a link, in code, or on an image', () => {
    const view = makeView('plain text', 3);
    expect(linkCardAt(view.state, 3)).toBeNull();
    view.destroy();
    const code = makeView('`https://x.com`', 5);
    expect(linkCardAt(code.state, 5)).toBeNull();
    code.destroy();
    const img = makeView('![alt](https://x.com/i.png)', 5);
    expect(linkCardAt(img.state, 5)).toBeNull();
    img.destroy();
  });
});

describe('the selection bubble in code', () => {
  function bubbleView(doc: string, from: number, to: number) {
    const view = new EditorView({
      state: EditorState.create({
        doc,
        selection: { anchor: from, head: to },
        extensions: [
          markdown({ base: markdownLanguage, extensions: Footnotes }),
          selectionBubble(
            { link: () => {}, comment: () => {}, cite: () => {}, canComment: () => true },
            () => resolveBindings(null)
          ),
        ],
      }),
      parent: document.body,
    });
    ensureSyntaxTree(view.state, doc.length, 1000);
    view.dispatch({});
    return view;
  }

  it('offers no inline formats inside a code span, but still a comment', () => {
    const view = bubbleView('a `code` b', 3, 7);
    const bubble = view.dom.querySelector('.cm-selection-bubble')!;
    const byLabel = (label: string) =>
      bubble.querySelector<HTMLButtonElement>(`[aria-label="${label}"]`)!;
    expect(byLabel('Bold').hidden).toBe(true);
    expect(byLabel('Italic').hidden).toBe(true);
    expect(byLabel('Strikethrough').hidden).toBe(true);
    expect(byLabel('Link').hidden).toBe(true);
    expect(byLabel('Comment').hidden).toBe(false);
    view.destroy();
  });

  it('offers the formats for ordinary text', () => {
    const view = bubbleView('a word b', 2, 6);
    const bubble = view.dom.querySelector('.cm-selection-bubble')!;
    expect(bubble.querySelector<HTMLButtonElement>('[aria-label="Bold"]')!.hidden).toBe(false);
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

  it('a link over partly italic text keeps the italics whole', () => {
    const doc = 'plain _italic words_ end';
    // [from, to, expected]: a selection ending at the hidden closing `_`,
    // starting at the hidden opening one, and cutting through the run.
    for (const [from, to, want] of [
      [0, 19, '[plain _italic words_](https://x.com) end'],
      [7, 24, 'plain [_italic words_ end](https://x.com)'],
      [0, 13, '[plain _italic_](https://x.com) _words_ end'],
      [13, 24, 'plain _italic_ [_words_ end](https://x.com)'],
      [9, 12, 'plain _it[ali](https://x.com)c words_ end'],
    ] as const) {
      const view = makeView(doc, from, to);
      const ctx = linkContext(view.state);
      applyLink(view, ctx, 'https://x.com', ctx.text);
      expect(view.state.doc.toString()).toBe(want);
      view.destroy();
    }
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

describe('citing the selection', () => {
  const entry = 'Smith, J. (2020). _A Study of Things_. Press.';

  it('offers a DOI, an ISBN or an author-and-title line, and nothing else', () => {
    let view = makeView('see 10.1038/nature14539 here', 4, 23);
    expect(citeContext(view.state)).toMatchObject({
      guess: { kind: 'doi', value: '10.1038/nature14539' },
    });
    view.destroy();

    view = makeView('Smith, J. (2020). The Study of Things\nnext line', 0, 37);
    expect(citeContext(view.state)).toMatchObject({ guess: { kind: 'text' }, from: 0, to: 37 });
    view.destroy();

    view = makeView('just some ordinary words here', 0, 29);
    expect(citeContext(view.state)).toBeNull();
    view.destroy();
    // Nothing selected, or a selection across lines: no.
    expect(citeContext(makeView('Smith, J. (2020). The Study of Things', 5).state)).toBeNull();
    expect(
      citeContext(makeView('Smith, J. (2020). A\nB. Jones (2019). C', 0, 36).state)
    ).toBeNull();
  });

  it('treats a triple-click (the line plus its newline) as the line', () => {
    const doc = 'Smith, J. (2020). The Study of Things\nnext line';
    const view = makeView(doc, 0, 38);
    const ctx = citeContext(view.state)!;
    expect(ctx.to).toBe(37); // the newline is left alone
    expect(ctx.lineEnd).toBe(37);
    replaceRange(view, ctx.from, ctx.to, entry);
    expect(view.state.doc.toString()).toBe(`${entry}\nnext line`);
    view.destroy();
  });

  it('can insert the entry on a new line beneath instead', () => {
    const doc = 'Smith, J. (2020). The Study of Things\nnext line';
    const view = makeView(doc, 0, 37);
    const ctx = citeContext(view.state)!;
    insertBelow(view, ctx.lineEnd, entry);
    expect(view.state.doc.toString()).toBe(
      `Smith, J. (2020). The Study of Things\n${entry}\nnext line`
    );
    view.destroy();
  });
});

describe('word-processor typing', () => {
  /** Press Enter the way the keymap would: our handler, then a plain newline. */
  function enter(view: EditorView) {
    const sel = view.state.selection.main;
    const end = lineBreakPoint(view.state, sel.head);
    if (end !== null) view.dispatch({ selection: { anchor: end } });
    const at = view.state.selection.main.head;
    view.dispatch({ changes: { from: at, insert: '\n' }, selection: { anchor: at + 1 } });
  }

  it('Enter at the end of a bold line breaks after the closing **', () => {
    const view = makeView('some **bold**', 11);
    enter(view);
    expect(view.state.doc.toString()).toBe('some **bold**\n');
    view.destroy();
  });

  it('Enter at the end of a link label keeps the link whole', () => {
    const view = makeView('[docs](https://x.com)', 5);
    expect(lineBreakPoint(view.state, 5)).toBe(21);
    view.destroy();
  });

  it('Enter inside a code span closes and reopens it on the next line', () => {
    const view = makeView('a `code` b', 6);
    runScopeHandlers(view, new KeyboardEvent('keydown', { key: 'Enter' }), 'editor');
    ensureSyntaxTree(view.state, view.state.doc.length, 1000);
    expect(view.state.doc.toString()).toBe('a `cod`\n`e` b');
    view.destroy();
  });

  it('Ctrl+B with nothing selected bolds what is typed next, with no visible ****', () => {
    const view = makeView('abc ', 4);
    toggleMark(view, 'bold');
    expect(view.state.doc.toString()).toBe('abc ');
    expect(activeMarks(view.state).bold).toBe(true);
    type(view, 'x');
    type(view, 'y');
    expect(view.state.doc.toString()).toBe('abc **xy**');
    view.destroy();
  });

  it('Ctrl+B at the end of a bold run switches bold off for what follows', () => {
    const view = makeView('**bold**', 6);
    toggleMark(view, 'bold');
    expect(activeMarks(view.state).bold).toBe(false);
    type(view, 'x');
    expect(view.state.doc.toString()).toBe('**bold**x');
    view.destroy();
  });

  it('a space at the end of a bold run keeps it bold and unbroken', () => {
    const view = makeView('**bold**', 6);
    type(view, ' ');
    expect(view.state.doc.toString()).toBe('**bold** ');
    type(view, 't');
    expect(view.state.doc.toString()).toBe('**bold t**');
    type(view, 'o');
    expect(view.state.doc.toString()).toBe('**bold to**');
    view.destroy();
  });

  it('a space at the end of an italic run keeps it italic and unbroken', () => {
    const view = makeView('_idea_', 5);
    type(view, ' ');
    expect(view.state.doc.toString()).toBe('_idea_ ');
    type(view, 'x');
    expect(view.state.doc.toString()).toBe('_idea x_');
    view.destroy();
  });

  it('a space at the end of a code run keeps it code and unbroken', () => {
    const view = makeView('a `code`', 7);
    type(view, ' ');
    expect(view.state.doc.toString()).toBe('a `code` ');
    type(view, 'x');
    expect(view.state.doc.toString()).toBe('a `code x`');
    view.destroy();
  });

  it('a period and a space in a bold sentence keep it bold (the space goes after **)', () => {
    const view = makeView('**One**', 5);
    type(view, '.');
    // The space as the browser delivers it: a plain typed change, with no
    // input handler involved.
    const at = view.state.selection.main.head;
    view.dispatch({
      changes: { from: at, insert: ' ' },
      selection: { anchor: at + 1 },
      userEvent: 'input.type',
    });
    expect(view.state.doc.toString()).toBe('**One.** ');
    type(view, 'T');
    type(view, 'wo');
    expect(view.state.doc.toString()).toBe('**One. Two**');
    view.destroy();
  });

  it('* then space at the start of a line becomes the same - bullet the toolbar makes', () => {
    const view = makeView('*', 1);
    type(view, ' ');
    expect(view.state.doc.toString()).toBe('- ');
    view.destroy();
  });
});

describe('smart dashes', () => {
  it('-- inside a paragraph becomes an em dash; Ctrl+Z gives the two dashes back', () => {
    const view = makeView('word', 4);
    type(view, '-');
    type(view, '-');
    expect(view.state.doc.toString()).toBe('word—');
    type(view, 'x');
    expect(view.state.doc.toString()).toBe('word—x');
    const back = makeView('word', 4);
    type(back, '-');
    type(back, '-');
    undo(back);
    expect(back.state.doc.toString()).toBe('word--');
    view.destroy();
    back.destroy();
  });

  it('a dash between numbers becomes an en dash, undoable', () => {
    const view = makeView('pages 12', 8);
    type(view, '-');
    type(view, '3');
    expect(view.state.doc.toString()).toBe('pages 12–3');
    expect(view.state.selection.main.head).toBe(10);
    undo(view);
    expect(view.state.doc.toString()).toBe('pages 12-3');
    view.destroy();
  });

  it('a dash between a time word and a number becomes an en dash', () => {
    const en = { back: 1, withTyped: false, dash: '–' };
    expect(smartDash('open noon-', '3')).toEqual(en);
    expect(smartDash('Noon-', '1')).toEqual(en);
    expect(smartDash('midnight-', '2')).toEqual(en);
    expect(smartDash('9am-', '5')).toEqual(en);
    expect(smartDash('10 p.m.-', '1')).toEqual(en);
    expect(smartDash('afternoon-', '3')).toBeNull();
    expect(smartDash('spoon-', '3')).toBeNull();
    expect(smartDash('room-', '4')).toBeNull();
  });

  it('leaves line-start dashes, words and code alone', () => {
    expect(smartDash('-', '-')).toBeNull(); // line start: markup rules apply
    expect(smartDash('- item -', 'x')).toBeNull();
    expect(smartDash('well-', 'k')).toBeNull(); // a hyphenated word
    const code = makeView('use `a-` here', 7);
    type(code, '-');
    expect(code.state.doc.toString()).toBe('use `a--` here');
    code.destroy();
  });
});

describe('smart quotes and ellipses', () => {
  const on = { quotes: true, ellipses: true };

  it('the third dot completes an ellipsis', () => {
    expect(smartTypography('wait..', '.', on)).toEqual({ back: 2, withTyped: true, text: '…' });
    expect(smartTypography('wait.', '.', on)).toBeNull();
    expect(smartTypography('..', '.', on)).toEqual({ back: 2, withTyped: true, text: '…' });
    // Escaped dots stay as typed; an escaped backslash (`\\`) lets `...` convert;
    // a fourth dot after `...` stays literal instead of making `.…`.
    expect(smartTypography('wait\\..', '.', on)).toBeNull();
    expect(smartTypography('wait\\.\\.', '.', on)).toBeNull();
    expect(smartTypography('wait\\\\..', '.', on)).toEqual({ back: 2, withTyped: true, text: '…' });
    expect(smartTypography('wait...', '.', on)).toBeNull();
    expect(smartTypography('wait..', '.', { quotes: true, ellipses: false })).toBeNull();
  });

  it('quotes open after space, brackets, dashes and opening emphasis, close elsewhere', () => {
    expect(smartTypography('', '"', on)?.text).toBe('“');
    expect(smartTypography('say ', '"', on)?.text).toBe('“');
    expect(smartTypography('say', '"', on)?.text).toBe('”');
    expect(smartTypography('(', "'", on)?.text).toBe('‘');
    expect(smartTypography('don', "'", on)?.text).toBe('’');
    expect(smartTypography('word—', '"', on)?.text).toBe('“');
    expect(smartTypography('“', "'", on)?.text).toBe('‘');
    expect(smartTypography('**', '"', on)?.text).toBe('“');
    expect(smartTypography('say **', '"', on)?.text).toBe('“');
    expect(smartTypography('**word**', "'", on)?.text).toBe('’');
    expect(smartTypography('>', '"', on)?.text).toBe('“');
    // Escaped quotes stay straight; `\\"` curls; the toggle turns it all off.
    expect(smartTypography('\\', '"', on)).toBeNull();
    expect(smartTypography('\\\\', '"', on)?.text).toBe('”');
    expect(smartTypography('say ', '"', { quotes: false, ellipses: true })).toBeNull();
  });

  it('a digit after an opening single quote makes it an apostrophe (decades)', () => {
    expect(smartTypography('‘', '9', on)).toEqual({ back: 1, withTyped: false, text: '’' });
    expect(smartTypography('‘', 'x', on)).toBeNull();
  });

  it('typing ... gives an ellipsis, and Ctrl+Z gives the dots back', () => {
    const view = makeView('wait', 4);
    type(view, '.');
    type(view, '.');
    type(view, '.');
    expect(view.state.doc.toString()).toBe('wait…');
    expect(view.state.selection.main.head).toBe(5);
    undo(view);
    expect(view.state.doc.toString()).toBe('wait...');
    view.destroy();
  });

  it('quotes curl as they are typed, each its own undo step', () => {
    const view = makeView('', 0);
    type(view, '"');
    type(view, 'H');
    type(view, 'i');
    type(view, '"');
    expect(view.state.doc.toString()).toBe('“Hi”');
    undo(view);
    expect(view.state.doc.toString()).toBe('“Hi"');
    view.destroy();
  });

  it('contractions and decades get apostrophes', () => {
    const view = makeView('don', 3);
    type(view, "'");
    type(view, 't');
    expect(view.state.doc.toString()).toBe('don’t');
    const decade = makeView('', 0);
    type(decade, "'");
    type(decade, '9');
    type(decade, '0');
    type(decade, 's');
    expect(decade.state.doc.toString()).toBe('’90s');
    view.destroy();
    decade.destroy();
  });

  it('code, links, web addresses and escaped quotes stay literal, while prose beside links curls', () => {
    const code = makeView('use `..` here', 7);
    type(code, '.');
    expect(code.state.doc.toString()).toBe('use `...` here');
    const block = makeView('```\n..\n```', 6);
    type(block, '.');
    expect(block.state.doc.toString()).toBe('```\n...\n```');
    const link = makeView('[a "b"](https://x.y)', 4);
    type(link, '"');
    expect(link.state.doc.toString()).toBe('[a ""b"](https://x.y)');
    const escaped = makeView('say \\', 5);
    type(escaped, '"');
    expect(escaped.state.doc.toString()).toBe('say \\"');
    const url = makeView('see https://example.com/2026-', 29);
    type(url, '1');
    expect(url.state.doc.toString()).toBe('see https://example.com/2026-1');
    const compareUrl = makeView('https://github.com/a/b/compare/v1..', 35);
    type(compareUrl, '.');
    expect(compareUrl.state.doc.toString()).toBe('https://github.com/a/b/compare/v1...');
    const afterLink = makeView('“[hi](https://x.y)', 18);
    type(afterLink, '"');
    expect(afterLink.state.doc.toString()).toBe('“[hi](https://x.y)”');
    code.destroy();
    block.destroy();
    link.destroy();
    escaped.destroy();
    url.destroy();
    compareUrl.destroy();
    afterLink.destroy();
  });

  it('table cells convert, delimiter rows do not', () => {
    const cell = makeView('| say |', 6);
    type(cell, '"');
    expect(cell.state.doc.toString()).toBe('| say “|');
    const delim = makeView('| --- |', 6);
    type(delim, '.');
    type(delim, '.');
    type(delim, '.');
    expect(delim.state.doc.toString()).toBe('| --- ...|');
    cell.destroy();
    delim.destroy();
  });

  it('the Appearance toggles turn each conversion off', () => {
    useConfigStore.setState({
      config: {
        smart_quotes: false,
        smart_ellipses: false,
        smart_dashes: false,
      } as unknown as Config,
    });
    try {
      const view = makeView('wait.. say', 6);
      type(view, '.');
      type(view, ' ');
      type(view, '"');
      expect(view.state.doc.toString()).toBe('wait... " say');
      const dash = makeView('word', 4);
      type(dash, '-');
      type(dash, '-');
      expect(dash.state.doc.toString()).toBe('word--');
      view.destroy();
      dash.destroy();
    } finally {
      useConfigStore.setState({ config: null });
    }
  });
});

describe('unformatting and dashes', () => {
  it('re-selecting bold text and pressing Bold unbolds it, hidden ** included or not', () => {
    for (const [from, to] of [
      [2, 6],
      [0, 8],
      [2, 8],
    ]) {
      const view = makeView('**bold** after', from, to);
      expect(activeMarks(view.state).bold).toBe(true);
      toggleMark(view, 'bold');
      expect(view.state.doc.toString()).toBe('bold after');
      view.destroy();
    }
  });

  it('unbolds just the selected part of a run', () => {
    const view = makeView('**abcd**', 3, 5);
    toggleMark(view, 'bold');
    expect(view.state.doc.toString()).toBe('**a**bc**d**');
    expect(view.state.sliceDoc(view.state.selection.main.from, view.state.selection.main.to)).toBe(
      'bc'
    );
    view.destroy();
  });

  it('re-selecting italic text unitalicizes it', () => {
    const view = makeView('an _idea_ here', 4, 8);
    toggleMark(view, 'italic');
    expect(view.state.doc.toString()).toBe('an idea here');
    view.destroy();
  });

  it('- then space makes a bullet, and Ctrl+Z leaves a plain dash', () => {
    const view = makeView('-', 1);
    type(view, ' ');
    expect(view.state.doc.toString()).toBe('- ');
    undo(view);
    // The dash is escaped so it stays a dash (the backslash is never shown).
    expect(view.state.doc.toString()).toBe('\\- ');
    view.destroy();
  });

  it('deleting a dash kept literal takes its hidden backslash too', () => {
    const view = makeView('-', 1);
    type(view, ' ');
    undo(view);
    deleteCharBackward(view); // the space
    deleteCharBackward(view); // the dash
    expect(view.state.doc.toString()).toBe('');
    view.destroy();
  });

  it('a -- line under a paragraph stays a double dash, not a heading underline', () => {
    const view = makeView('Some text\n-', 11);
    type(view, '-');
    expect(view.state.doc.toString()).toBe('Some text\n\\--');
    view.destroy();
  });
});

describe('bold inside and across runs', () => {
  const cases: [string, number, number, string][] = [
    // One word out of the middle of a bold run: markers never sit by a space.
    ['**one two three**', 6, 9, '**one** two **three**'],
    ['**one two three**', 6, 10, '**one** two **three**'],
    ['**one two three**', 5, 9, '**one** two **three**'],
    ['- **one two three** plain', 8, 11, '- **one** two **three** plain'],
    ['**one two three**', 2, 6, 'one **two three**'],
    ['**one two three**', 9, 15, '**one two** three'],
    // A selection overlapping bold runs becomes one run.
    ['- plain **bold** more', 4, 15, '- pl**ain bold** more'],
    ['- plain **bold** more', 10, 21, '- plain **bold more**'],
    ['a **b** c **d** e', 0, 17, '**a b c d e**'],
    ['a **b** c **d** e', 5, 13, 'a **b c d** e'],
  ];
  for (const [doc, from, to, want] of cases) {
    it(`${doc} [${from}, ${to}] → ${want}`, () => {
      const view = makeView(doc, from, to);
      toggleMark(view, 'bold');
      expect(view.state.doc.toString()).toBe(want);
      view.destroy();
    });
  }

  it('Bold with the caret in a word of a run unbolds just that word', () => {
    const view = makeView('**one two three**', 7);
    toggleMark(view, 'bold');
    expect(view.state.doc.toString()).toBe('**one** two **three**');
    expect(view.state.selection.main.head).toBe(9); // still between t and w
    view.destroy();
  });
});

describe('heading hashes', () => {
  it('## then a letter puts the space in, and Ctrl+Z leaves it as typed', () => {
    const view = makeView('##', 2);
    type(view, 'T');
    expect(view.state.doc.toString()).toBe('## T');
    expect(view.state.selection.main.head).toBe(4);
    undo(view);
    expect(view.state.doc.toString()).toBe('##T');
    view.destroy();
  });

  it('leaves hashes inside a line and in code alone', () => {
    const view = makeView('a ##', 4);
    type(view, 'T');
    expect(view.state.doc.toString()).toBe('a ##T');
    view.destroy();
    const code = makeView('```\n##\n```', 6);
    type(code, 'x');
    expect(code.state.doc.toString()).toBe('```\n##x\n```');
    code.destroy();
  });
});
