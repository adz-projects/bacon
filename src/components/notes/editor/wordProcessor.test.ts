// @vitest-environment happy-dom
// The note as a word processor shows it: whatever is typed, deleted or
// formatted, no markdown comes into sight and no formatting is lost.
// (`seamless.test.ts` has the keys that move and split; `runs.test.ts` the
// model underneath.)
import { readFileSync } from 'node:fs';
import { describe, expect, it, vi } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView, keymap, runScopeHandlers } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import { ensureSyntaxTree } from '@codemirror/language';
import { autolink, toggleMark, wordProcessorTyping } from './formatting';
import { noteMarkdown } from './language';
import { livePreview } from './livePreview';
import { seamlessEditing } from './seamless';

vi.mock('@/lib/ipc', async (real) => {
  const actual = await real<typeof import('@/lib/ipc')>();
  return {
    ...actual,
    ipc: { ...actual.ipc, loadImage: vi.fn(() => Promise.resolve('data:image/png;base64,AA==')) },
  };
});

const settle = (v: EditorView) => {
  ensureSyntaxTree(v.state, v.state.doc.length, 1000);
  v.dispatch({});
};

function open(marked: string) {
  const at = marked.search(/[¦‹]/);
  const anchor = at < 0 ? marked.length : at;
  const head = marked.includes('›') ? marked.indexOf('›') - 1 : anchor;
  const view = new EditorView({
    state: EditorState.create({
      doc: marked.replace(/[¦‹›]/g, ''),
      selection: { anchor, head },
      extensions: [
        history(),
        noteMarkdown(),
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
  settle(view);
  return view;
}

const KEYS: Record<string, () => KeyboardEventInit> = {
  '⏎': () => ({ key: 'Enter' }),
  '⇧⏎': () => ({ key: 'Enter', shiftKey: true }),
  '⌫': () => ({ key: 'Backspace' }),
  '⌦': () => ({ key: 'Delete' }),
  '^⌫': () => ({ key: 'Backspace', ctrlKey: true }),
  '^←': () => ({ key: 'ArrowLeft', ctrlKey: true }),
  '⇥': () => ({ key: 'Tab' }),
  '^Z': () => ({ key: 'z', ctrlKey: true }),
};

/** Each step is a key above, a format to switch, or text to type. */
function run(marked: string, ...steps: string[]) {
  const v = open(marked);
  for (const step of steps) {
    if (KEYS[step]) {
      runScopeHandlers(v, new KeyboardEvent('keydown', KEYS[step]()), 'editor');
      settle(v);
    } else if (step === 'bold' || step === 'italic') {
      toggleMark(v, step);
      settle(v);
    } else {
      for (const ch of step) {
        const { from, to } = v.state.selection.main;
        const insert = () =>
          v.state.update({
            changes: { from, to, insert: ch },
            selection: { anchor: from + ch.length },
            userEvent: 'input.type',
          });
        const took = v.state.facet(EditorView.inputHandler).some((h) => h(v, from, to, ch, insert));
        if (!took) v.dispatch(insert());
        settle(v);
      }
    }
  }
  const md = v.state.doc.toString();
  const { head } = v.state.selection.main;
  const seen = Array.from(v.contentDOM.querySelectorAll('.cm-line')).map(
    (l) => l.textContent ?? ''
  );
  v.destroy();
  return { md, at: `${md.slice(0, head)}¦${md.slice(head)}`, seen: seen.join('\n') };
}
const after = (marked: string, ...steps: string[]) => run(marked, ...steps).at;
const seen = (doc: string) => run(`¦${doc}`).seen;

describe('punctuation stays with the word before it', () => {
  it('the editor’s invisible placeholders take no place in a line', () => {
    // An inline picture is a place a line may break: beside a hidden marker
    // it let a comma after a link wrap to the next line on its own.
    const css = readFileSync('src/themes/base.css', 'utf8');
    expect(/\.cm-widgetBuffer\s*\{[^}]*position:\s*absolute\s*!important/.test(css)).toBe(true);
  });
});

describe('formats while typing', () => {
  it.each([
    ['¦', ['bold', 'word', 'bold', ' next'], '**word** next¦'],
    ['¦', ['bold', 'word ', 'bold', 'next'], '**word** next¦'],
    ['¦', ['italic', 'Title', 'italic', ', next'], '_Title_, next¦'],
    ['a **‹bold›** b', ['new'], 'a **new¦** b'],
    ['a [link](http://x.y)¦', [' b'], 'a [link](http://x.y) b¦'],
    ['un‹believ›able', ['bold'], 'un**‹believ›**able'.replace(/[‹›]/g, '')],
  ])('%j %j', (doc, steps, want) => {
    const r = run(doc, ...steps);
    expect(want.includes('¦') ? r.at : r.md).toBe(want);
  });
  it('a format over several lines goes on and off line by line', () => {
    expect(run('- ‹one\n- two›', 'bold').md).toBe('- **one**\n- **two**');
    expect(run('- ‹one\n- two›', 'bold', 'bold').md).toBe('- one\n- two');
  });
});

describe('deleting inside formatting', () => {
  it.each([
    ['**two w¦**', ['⌫'], '**two** ¦'],
    ['**two w¦**', ['⌫', 'x'], '**two x¦**'],
    ['_two w¦_ after', ['⌫'], '_two_ ¦ after'],
    ['**¦w two**', ['⌦'], '¦ **two**'],
    ['**two words¦**', ['^⌫'], '**two** ¦'],
    ['a [link](http://x.y/zed)¦ after', ['^⌫'], 'a ¦ after'],
    ['a **b¦** c', ['⌫'], 'a ¦ c'],
  ])('%j %j', (doc, steps, want) => expect(after(doc, ...steps)).toBe(want));
});

describe('what is typed is what is seen', () => {
  it.each([
    '\\\\server\\share',
    'C:\\.ssh\\_x',
    'a*b*c',
    'f(*args, **kwargs)',
    'x_1 and y_2',
    '3 < 4 and 5 > 2',
    '~/.config/~x',
    'a | b',
    '[TODO] fix',
    'AT&amp;T'.replace('amp;', ''),
  ])('%s', (typed) => expect(run('¦', typed).seen).toBe(typed));
});

describe('undo takes back one thing at a time', () => {
  it('an address made a link goes back to the address', () => {
    const r = run('¦', 'https://x.com ');
    expect(r.md).toBe('[https://x.com](https://x.com) ');
    expect(run('¦', 'https://x.com ', '^Z').md).toBe('https://x.com ');
  });
  it('a bullet goes back to the hyphen', () => {
    expect(run('¦', '- ', '^Z').seen).toBe('- ');
  });
});

describe('lists, headings and dividers', () => {
  it.each([
    ['- [ ] one\n- [ ] ¦', ['⏎'], '- [ ] one\n¦'],
    ['1. one¦', ['⏎', '⇥', 'sub', '⏎', 'sub2'], '1. one\n   1. sub\n   2. sub2¦'],
    ['a\n\n---\n¦', ['⌫', '⌫'], 'a\n¦'],
    ['a¦\n***\nb', ['⌦'], 'a¦\nb'],
    ['- a\n‹- two\n›- c', ['New'], '- a\n- New¦\n- c'],
    ['‹# Title\n›next', ['New'], '# New¦\nnext'],
  ])('%j %j', (doc, steps, want) => expect(after(doc, ...steps)).toBe(want));
  it('Shift+Enter breaks the line inside an item, with nothing to see', () => {
    const r = run('- one¦', '⇧⏎', 'two');
    expect(r.seen).not.toContain('\\');
    expect(r.md.split('\n')).toHaveLength(2);
    expect(r.md.split('\n')[1]).toMatch(/^\s+two$/);
  });
  it('a numbered list after a paragraph starts over', () => {
    expect(seen('1. one\n2. two\npara\n1. again')).toMatch(/1\.[^\n]*again/);
  });
});

describe('imported markdown shows no codes', () => {
  it.each([
    ['a &amp; b &copy;', 'a & b ©'],
    ['H<sub>2</sub>O', 'H2O'],
    ['a [r][1] b\n\n[1]: http://r.s', 'a r b'],
    ['a\\\nb', 'a\nb'],
  ])('%j', (doc, want) => expect(seen(doc).startsWith(want)).toBe(true));
  it('a heading underlined with dashes is a heading, its row unseen', () => {
    expect(seen('Head\n====\ntext')).toBe('Head\n\ntext');
  });
});

describe('pictures', () => {
  it('a web picture is fetched only when asked for', async () => {
    const { ipc } = await import('@/lib/ipc');
    const v = open('¦a ![cat](https://x.com/a.png), b');
    const button = v.contentDOM.querySelector<HTMLElement>('.cm-image-show')!;
    expect(button.textContent).toContain('cat');
    expect(ipc.loadImage).not.toHaveBeenCalled();
    v.destroy();
  });
  it('one of Bacon’s own shows by itself', async () => {
    const v = open('¦a ![cat](bacon-image:image_1.png)');
    await vi.waitFor(() =>
      expect(v.contentDOM.querySelector('img:not(.cm-widgetBuffer)')?.getAttribute('src')).toBe(
        'data:image/png;base64,AA=='
      )
    );
    v.destroy();
  });
});
