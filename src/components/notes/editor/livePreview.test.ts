// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { ensureSyntaxTree } from '@codemirror/language';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { Footnotes } from '@/lib/footnotes';
import { livePreview } from './livePreview';

interface Seen {
  text: string;
  className?: string;
  href?: string;
}

/** What the live preview decorates in `doc`, with the cursor at `cursor`. */
function decorations(doc: string, cursor: number): Seen[] {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      selection: { anchor: cursor },
      extensions: [markdown({ base: markdownLanguage, extensions: Footnotes }), livePreview],
    }),
    parent: document.body,
  });
  ensureSyntaxTree(view.state, doc.length, 1000);
  // Force a rebuild now that the tree is complete.
  view.dispatch({ selection: { anchor: cursor } });
  const plugin = view.plugin(livePreview);
  const out: Seen[] = [];
  plugin?.decorations.between(0, doc.length, (from, to, value) => {
    const spec = value.spec as {
      class?: string;
      attributes?: Record<string, string>;
    };
    out.push({
      text: doc.slice(from, to),
      className: spec.class,
      href: spec.attributes?.['data-href'],
    });
  });
  view.destroy();
  return out;
}

describe('live preview: links and strikethrough', () => {
  it('shows [label](url) as just the label, as a link', () => {
    const seen = decorations('see [the docs](https://x.com) now', 0);
    const label = seen.find((s) => s.className === 'cm-link-label');
    expect(label).toMatchObject({ text: 'the docs', href: 'https://x.com' });
    // The brackets and the target are hidden.
    const hidden = seen.filter((s) => s.className === undefined).map((s) => s.text);
    expect(hidden).toContain('[');
    expect(hidden).toContain('](https://x.com)');
  });

  it('keeps the link syntax hidden with the caret in the label (no jumping line)', () => {
    const seen = decorations('see [the docs](https://x.com) now', 8);
    expect(seen.find((s) => s.className === 'cm-link-label')?.text).toBe('the docs');
    const hidden = seen.filter((s) => s.className === undefined).map((s) => s.text);
    expect(hidden).toEqual(['[', '](https://x.com)']);
  });

  it('renders bare web and email addresses as links', () => {
    const seen = decorations('visit www.x.com or me@x.com', 0).filter(
      (s) => s.className === 'cm-link-label'
    );
    expect(seen.map((s) => [s.text, s.href])).toEqual([
      ['www.x.com', 'https://www.x.com'],
      ['me@x.com', 'mailto:me@x.com'],
    ]);
  });

  it('keeps block markers hidden when the caret is on their line', () => {
    const heading = decorations('# Title\nbody', 4);
    expect(heading.filter((s) => s.className === undefined).map((s) => s.text)).toEqual(['# ']);
    const quote = decorations('> said\nbody', 4);
    // The > and its space, so quoted text does not start indented.
    expect(quote.filter((s) => s.className === undefined).map((s) => s.text)).toEqual(['> ']);
    const code = decorations('use `x` here', 5);
    expect(code.filter((s) => s.className === undefined).map((s) => s.text)).toEqual(['`', '`']);
  });

  it('strikes through ~~text~~ and hides its markers', () => {
    const seen = decorations('a ~~gone~~ b', 0);
    expect(seen.find((s) => s.className === 'cm-strike')?.text).toBe('~~gone~~');
    expect(seen.filter((s) => s.className === undefined).map((s) => s.text)).toEqual(['~~', '~~']);
  });
});

describe('live preview: paragraph spacing', () => {
  /** The line classes on each line of `doc`. */
  function lineClasses(doc: string): string[][] {
    const view = new EditorView({
      state: EditorState.create({
        doc,
        extensions: [markdown({ base: markdownLanguage, extensions: Footnotes }), livePreview],
      }),
      parent: document.body,
    });
    ensureSyntaxTree(view.state, doc.length, 1000);
    view.dispatch({ selection: { anchor: 0 } });
    const out: string[][] = doc.split('\n').map(() => []);
    view.plugin(livePreview)?.decorations.between(0, doc.length, (from, to, value) => {
      const cls = (value.spec as { class?: string }).class;
      if (from === to && cls) out[view.state.doc.lineAt(from).number - 1].push(cls);
    });
    view.destroy();
    return out;
  }

  it('spaces lines split by a single break, not lines already split by a blank line', () => {
    const lines = lineClasses('one\ntwo\n\nthree');
    expect(lines[0]).toContain('cm-para-gap');
    expect(lines[1]).not.toContain('cm-para-gap');
    expect(lines[3]).not.toContain('cm-para-gap');
  });

  it('leaves list items alone', () => {
    const lines = lineClasses('- a\n- b');
    expect(lines.flat()).not.toContain('cm-para-gap');
  });
});

describe('live preview: lists and hidden markup', () => {
  it('* and - lists both get the bullet, on an indented, hanging line', () => {
    for (const doc of ['- item', '* item']) {
      const seen = decorations(doc, doc.length);
      // The marker and its space are one replaced range (the bullet widget).
      expect(seen.some((s) => s.text === doc.slice(0, 2) && s.className === undefined)).toBe(true);
      expect(seen.find((s) => s.className?.includes('cm-list-line'))).toBeTruthy();
      expect(seen.find((s) => s.className?.includes('cm-list-end'))).toBeTruthy();
    }
  });

  it('an empty bullet started under a paragraph shows as a bullet, not a heading underline', () => {
    const doc = 'Some text\n- ';
    const seen = decorations(doc, doc.length);
    expect(seen.some((s) => s.className?.includes('cm-list-line'))).toBe(true);
    expect(seen.some((s) => s.className?.includes('cm-heading'))).toBe(false);
  });

  it('code fences never show, even with the caret on them', () => {
    const doc = '```js\ncode\n```';
    const hidden = decorations(doc, 2)
      .filter((s) => s.className === undefined)
      .map((s) => s.text);
    expect(hidden).toContain('```');
    expect(hidden).toContain('js');
  });
});

/** A rendered view, for what the reader actually sees in the DOM. */
function render(doc: string, cursor = 0): EditorView {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      selection: { anchor: cursor },
      extensions: [markdown({ base: markdownLanguage, extensions: Footnotes }), livePreview],
    }),
    parent: document.body,
  });
  ensureSyntaxTree(view.state, doc.length, 1000);
  view.dispatch({});
  return view;
}

describe('live preview: lists as markdown numbers them', () => {
  it('an ordered list counts from its first item, whatever the later numbers say', () => {
    const v = render('3. a\n1. b\n1. c');
    const labels = Array.from(v.dom.querySelectorAll('.cm-list-number')).map(
      (el) => el.textContent
    );
    expect(labels).toEqual(['3.', '4.', '5.']);
    v.destroy();
  });

  it('a task item shows its checkbox alone, no bullet beside it', () => {
    const v = render('- [ ] todo\n- [x] done');
    expect(v.dom.querySelectorAll('.cm-task').length).toBe(2);
    expect(v.dom.querySelectorAll('.cm-bullet').length).toBe(0);
    v.destroy();
  });

  it('an ordinary bullet list keeps its bullets', () => {
    const v = render('- one\n- two');
    expect(v.dom.querySelectorAll('.cm-bullet').length).toBe(2);
    v.destroy();
  });
});

describe('live preview: footnotes', () => {
  it('a reference is a superscript chip; a definition shows a muted label', () => {
    const v = render('see[^1]\n\n[^1]: the note');
    expect(v.dom.querySelector('.cm-footnote-ref')?.textContent).toBe('1');
    expect(v.dom.querySelector('.cm-footnote-label')?.textContent).toBe('1');
    expect(v.dom.querySelector('.cm-footnote-def')).toBeTruthy();
    v.destroy();
  });

  it('clicking a reference goes to its definition', () => {
    const v = render('see[^1]\n\n[^1]: the note');
    const chip = v.dom.querySelector<HTMLElement>('.cm-footnote-ref')!;
    chip.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    const line = v.state.doc.lineAt(v.state.selection.main.head);
    expect(line.text).toBe('[^1]: the note');
    v.destroy();
  });
});

describe('live preview: spellcheck skips code and addresses', () => {
  it('code spans, code blocks and links carry spellcheck=false', () => {
    const v = render('use `x` and https://x.com\n\n```\ncode\n```');
    const spans = Array.from(v.dom.querySelectorAll('.cm-inline-code'));
    expect(spans.length).toBeGreaterThan(0);
    expect(spans.every((el) => el.getAttribute('spellcheck') === 'false')).toBe(true);
    const codeLines = Array.from(v.dom.querySelectorAll('.cm-codeblock'));
    expect(codeLines.length).toBeGreaterThan(0);
    expect(codeLines.every((el) => el.getAttribute('spellcheck') === 'false')).toBe(true);
    expect(v.dom.querySelector('.cm-link-label')?.getAttribute('spellcheck')).toBe('false');
    v.destroy();
  });
});

describe('a note opened before the parser finishes', () => {
  it('hides its markup once the background parse catches up, with no edit', () => {
    // Long lines: the bold one is on screen, but past where the first parse
    // stops (CodeMirror parses about 3,000 characters up front).
    const lead = `${'word '.repeat(1000)}\n\n${'more '.repeat(1000)}\n\n`;
    const doc = `${lead}The **end** here.\n\n${'tail '.repeat(1000)}`;
    const view = new EditorView({
      state: EditorState.create({
        doc,
        selection: { anchor: 0 },
        extensions: [markdown({ base: markdownLanguage, extensions: Footnotes }), livePreview],
      }),
      parent: document.body,
    });
    const boldHidden = () => {
      let hidden = false;
      view.plugin(livePreview)?.decorations.between(lead.length, lead.length + 12, (from, to) => {
        if (doc.slice(from, to) === '**') hidden = true;
      });
      return hidden;
    };
    // The parse finishing is a transaction that changes only the tree.
    ensureSyntaxTree(view.state, doc.length, 5000);
    view.dispatch({});
    expect(boldHidden()).toBe(true);
    view.destroy();
  });
});
