// @vitest-environment happy-dom
// Copy, cut and paste: what lands in the note is what a reader would expect,
// wherever it lands.
import { describe, expect, it, vi } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { ensureSyntaxTree } from '@codemirror/language';
import { BACON_MIME, quoteText } from '@/lib/clipboardText';
import { richClipboard, type PasteOptions } from './clipboard';
import { noteMarkdown } from './language';
import { keepRunsWhole } from './wholeRuns';

type Data = Record<string, string>;

function open(marked: string, o: PasteOptions = {}) {
  const from = marked.search(/[¦‹]/);
  const to = marked.includes('›') ? marked.indexOf('›') - 1 : from;
  const doc = marked.replace(/[¦‹›]/g, '');
  const view = new EditorView({
    state: EditorState.create({
      doc,
      selection: { anchor: from, head: to },
      extensions: [noteMarkdown(), keepRunsWhole, richClipboard(o)],
    }),
    parent: document.body,
  });
  ensureSyntaxTree(view.state, doc.length, 1000);
  return view;
}

function fire(
  view: EditorView,
  type: 'paste' | 'copy' | 'cut',
  data: Data = {},
  files: File[] = []
) {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, 'clipboardData', {
    value: {
      getData: (t: string) => data[t] ?? '',
      setData: (t: string, v: string) => void (data[t] = v),
      files,
    },
  });
  view.contentDOM.dispatchEvent(event);
  return data;
}

function paste(marked: string, data: Data | string): string {
  const view = open(marked);
  fire(view, 'paste', typeof data === 'string' ? { 'text/plain': data } : data);
  const { head } = view.state.selection.main;
  const out = view.state.doc.toString();
  view.destroy();
  return `${out.slice(0, head)}¦${out.slice(head)}`;
}
const own = (md: string): Data => ({ [BACON_MIME]: md });
const html = (h: string): Data => ({ 'text/html': h, 'text/plain': 'x' });

describe('a paste fits in where it lands', () => {
  it.each([
    ['- one ¦\n- z', 'a\nb', '- one a\n- b¦\n- z'],
    ['1. one¦', ' a\nb', '1. one a\n2. b¦'],
    ['- [x] one¦', ' a\nb', '- [x] one a\n- [ ] b¦'],
    ['> one¦', ' a\n\nb', '> one a\n> \n> b¦'],
    ['x **one ¦ two** y', 'a\nb', 'x **one a**\n**b¦ two** y'],
    ['- a\n‹- two\n›- c', 'New', '- a\n- New¦\n- c'],
  ])('%j + %j', (doc, text, want) => expect(paste(doc, text)).toBe(want));

  it('a heading or bullet pasted into a sentence is its words', () => {
    expect(paste('one ¦ two', own('# Head'))).toBe('one Head¦ two');
    expect(paste('a\n¦\nb', own('# Head'))).toBe('a\n# Head¦\nb');
  });
  it('whole blocks start on a line of their own, and what follows does too', () => {
    expect(paste('one¦ two', own('- a\n- b'))).toBe('one\n- a\n- b¦\ntwo');
    expect(paste('one¦two', own('| a |\n| --- |\n| 1 |'))).toBe(
      'one\n| a |\n| --- |\n| 1 |¦\n\ntwo'
    );
  });
  it('code takes the characters as they are', () => {
    expect(paste('```\n¦\n```', { ...html('<b>x</b>'), 'text/plain': '# y\n- z' })).toBe(
      '```\n# y\n- z¦\n```'
    );
    expect(paste('a `b¦` c', '*x*')).toBe('a `b*x*¦` c');
  });
});

describe('pasting from other apps', () => {
  it.each([
    ['half a word bold', 'un<b>believ</b>able', 'un**believ**able¦'],
    ['a space inside the bold', '<b>x </b>y', '**x** y¦'],
    [
      'Google Docs’ wrapper is not bold',
      '<b style="font-weight:normal"><p>a <b>c</b></p><p>d</p></b>',
      'a **c**\nd¦',
    ],
    [
      'nested lists sit under their parent’s text',
      '<ol><li>a<ul><li>b</li></ul></li><li>c</li></ol>',
      '1. a\n   - b\n2. c¦',
    ],
    ['subscript', 'H<sub>2</sub>O', 'H<sub>2</sub>O¦'],
    [
      'a picture on the web',
      'a <img src="https://x.com/a.png" alt="cat">',
      'a ![cat](https://x.com/a.png)¦',
    ],
  ])('%s', (_, h, want) => expect(paste('¦', html(h))).toBe(want));
});

describe('paste as plain text', () => {
  it('shows exactly what was copied, once', () => {
    const view = open('¦');
    view.contentDOM.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'V', ctrlKey: true, shiftKey: true, bubbles: true })
    );
    fire(view, 'paste', { ...html('<b>no</b>'), 'text/plain': '# a *b*\n- c' });
    expect(view.state.doc.toString()).toBe('\\# a \\*b\\*\n\\- c');
    fire(view, 'paste', { 'text/plain': ' *d*' });
    expect(view.state.doc.toString()).toBe('\\# a \\*b\\*\n\\- c *d*');
    view.destroy();
  });
});

describe('pictures', () => {
  const picture = () => new File(['x'], 'a.png', { type: 'image/png' });
  it('a pasted picture is kept and shown', async () => {
    const view = open('a ¦', { keepImage: () => Promise.resolve('bacon-image:image_1.png') });
    fire(view, 'paste', {}, [picture()]);
    await vi.waitFor(() =>
      expect(view.state.doc.toString()).toBe('a ![](bacon-image:image_1.png)')
    );
    view.destroy();
  });
  it('one that cannot be kept says why, and the note is left alone', async () => {
    const onProblem = vi.fn();
    const view = open('a ¦', { keepImage: () => Promise.reject(new Error('Not here')), onProblem });
    fire(view, 'paste', {}, [picture()]);
    await vi.waitFor(() => expect(onProblem).toHaveBeenCalledWith('Not here'));
    expect(view.state.doc.toString()).toBe('a ');
    view.destroy();
  });
});

describe('copying', () => {
  const copied = (marked: string) => {
    const view = open(marked);
    const data = fire(view, 'copy');
    view.destroy();
    return data;
  };
  it.each([
    ['a **b‹ol›d** c', '**ol**', 'ol'],
    ['a [‹link›](http://x.y) c', '[link](http://x.y)', 'link (http://x.y)'],
    ['# He‹ad›', 'ad', 'ad'],
    ['- ‹one\n- tw›o', '- one\n- tw', '• one\n• tw'],
    ['‹a [r][1] &amp; b›\n\n[1]: http://r.s', 'a [r](http://r.s) &amp; b', 'a r (http://r.s) & b'],
  ])('%j', (marked, md, plain) => {
    const data = copied(marked);
    expect(data[BACON_MIME]).toBe(md);
    expect(data['text/plain']).toBe(plain);
  });
  it('cutting a bold word leaves no markers', () => {
    const view = open('a **‹bold›** c');
    fire(view, 'cut');
    expect(view.state.doc.toString()).toBe('a  c');
    view.destroy();
  });
});

describe('a passage quoted on a comment card', () => {
  it.each([
    ['a **bold** _word_', 'a bold word'],
    ['ld** and [a link](https://x.com/y) here', 'ld and a link here'],
    ['label](https://x.com/y) after', 'label after'],
    ['# Head\n- one', 'Head one'],
    ['2\\*3 &amp; x', '2*3 & x'],
  ])('%j', (raw, want) => expect(quoteText(raw)).toBe(want));
});
