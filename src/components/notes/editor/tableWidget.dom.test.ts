// @vitest-environment happy-dom
// The table as the reader sees it: cells formatted, while they are edited
// too, and the toolbar and arrows acting on the caret's cell.
import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { ensureSyntaxTree } from '@codemirror/language';
import { history, undo } from '@codemirror/commands';
import { wordProcessorTyping } from './formatting';
import { livePreview } from './livePreview';
import { seamlessEditing } from './seamless';
import { noteMarkdown } from './language';
import { readRuns, visibleOf } from '@/lib/runs';
import { cellSelection, charsMarkdown, readCell, selectInCell, settleTyping } from './tableCell';
import { cellLink, setCellLink, tableEditing, toggleCellMark } from './tableWidget';

const DOC = '| **a** | b |\n| --- | --- |\n| c | [d](https://x.com) |';

function make(doc = DOC, editable = true) {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      extensions: [
        noteMarkdown(),
        editable ? [] : EditorView.editable.of(false),
        history(),
        livePreview,
        tableEditing,
        wordProcessorTyping,
        seamlessEditing,
      ],
    }),
    parent: document.body,
  });
  ensureSyntaxTree(view.state, doc.length, 1000);
  view.dispatch({});
  return view;
}

const widget = (view: EditorView) => view.dom.querySelector<HTMLElement>('.cm-table-widget')!;
const cell = (view: EditorView, r: number, c: number) =>
  widget(view).querySelector<HTMLElement>(`[data-row="${r}"][data-col="${c}"]`)!;

describe('cells read as formatted text', () => {
  it('a cell renders its inline markdown', () => {
    const v = make();
    expect(cell(v, 0, 0).querySelector('strong')?.textContent).toBe('a');
    expect(cell(v, 1, 1).querySelector('a')?.getAttribute('href')).toBe('https://x.com');
    v.destroy();
  });

  it('a focused cell stays formatted', () => {
    const v = make();
    const c = cell(v, 0, 0);
    c.focus();
    expect(c.textContent).toBe('a');
    cell(v, 1, 0).focus(); // leaving the first cell
    expect(c.textContent).toBe('a');
    expect(c.querySelector('strong')?.textContent).toBe('a');
    v.destroy();
  });

  it('typing in a cell writes its formats to the note', () => {
    const v = make();
    const c = cell(v, 0, 0);
    c.focus();
    c.innerHTML = '<strong>z</strong> y';
    c.dispatchEvent(new Event('input', { bubbles: true }));
    expect(v.state.doc.toString()).toContain('| **z** y |');
    expect(c.textContent).toBe('z y');
    v.destroy();
  });

  it('a read-only table renders formatted cells with no editing', () => {
    const v = make(DOC, false);
    expect(cell(v, 0, 0).querySelector('strong')?.textContent).toBe('a');
    expect(cell(v, 0, 0).getAttribute('contenteditable')).toBeNull();
    v.destroy();
  });

  it('cell text is escaped, never run as HTML', () => {
    const v = make('| <img src=x> | b |\n| --- | --- |\n| c | d |');
    expect(cell(v, 0, 0).querySelector('img')).toBeNull();
    expect(cell(v, 0, 0).textContent).toBe('<img src=x>');
    v.destroy();
  });
});

describe('the table toolbar', () => {
  it('aligns the caret’s column', () => {
    const v = make();
    cell(v, 0, 1).focus();
    const btn = Array.from(widget(v).querySelectorAll('button')).find(
      (b) => b.textContent === 'Align center'
    )!;
    btn.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    // The delimiter is padded to the column's width, colons both sides.
    expect(v.state.doc.toString()).toMatch(/\| :-+: \|/);
    expect(cell(v, 0, 1).style.textAlign).toBe('center');
    v.destroy();
  });
});

describe('arrows leave a cell at its edges', () => {
  it('ArrowRight at the end goes to the next cell', () => {
    const v = make();
    const c = cell(v, 0, 0);
    c.focus();
    window.getSelection()!.selectAllChildren(c);
    window.getSelection()!.collapseToEnd();
    c.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    expect(document.activeElement).toBe(cell(v, 0, 1));
    v.destroy();
  });

  it('ArrowLeft at the start goes to the previous cell', () => {
    const v = make();
    const c = cell(v, 0, 1);
    c.focus();
    const sel = window.getSelection()!;
    const range = document.createRange();
    range.selectNodeContents(c);
    range.collapse(true);
    sel.removeAllRanges();
    sel.addRange(range);
    c.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true }));
    expect(document.activeElement).toBe(cell(v, 0, 0));
    v.destroy();
  });

  it('ArrowRight inside the text stays in the cell', () => {
    const v = make();
    const c = cell(v, 0, 0);
    c.focus();
    const sel = window.getSelection()!;
    const range = document.createRange();
    range.selectNodeContents(c);
    range.collapse(true);
    sel.removeAllRanges();
    sel.addRange(range);
    c.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    expect(document.activeElement).toBe(c);
    v.destroy();
  });
});

describe('editing in a cell never shows markup', () => {
  /** Type into the cell as the browser would: the character goes into the
      element the caret is in, then an input event says what it was. */
  function type(c: HTMLElement, text: string) {
    for (const ch of text) {
      const range = window.getSelection()!.getRangeAt(0);
      const { startContainer: node, startOffset: at } = range;
      if (node.nodeType === Node.TEXT_NODE) {
        node.textContent = node.textContent!.slice(0, at) + ch + node.textContent!.slice(at);
        range.setStart(node, at + 1);
      } else {
        const t = document.createTextNode(ch);
        node.insertBefore(t, node.childNodes[at] ?? null);
        range.setStart(t, 1);
      }
      range.collapse(true);
      const e = new Event('input', { bubbles: true });
      Object.assign(e, { inputType: 'insertText', data: ch });
      c.dispatchEvent(e);
    }
  }
  const enter = (v: EditorView, r: number, k: number, from: number, to = from) => {
    const c = cell(v, r, k);
    c.focus();
    selectInCell(c, from, to);
    return c;
  };
  const row = (v: EditorView, r: number) =>
    v.state.doc.line(r === 0 ? 1 : r + 2).text.replace(/ +/g, ' ');

  it('`**z**` becomes bold as it is closed, and what follows is plain', () => {
    const v = make();
    const c = enter(v, 1, 0, 1);
    type(c, ' **z** y');
    expect(c.textContent).toBe('c z y');
    expect(row(v, 1)).toBe('| c **z** y | [d](https://x.com) |');
    type(c, ' _it_, 2*3');
    expect(row(v, 1)).toBe('| c **z** y _it_, 2*3 | [d](https://x.com) |');
    v.destroy();
  });
  it('markers typed inside bold add to it, and end at their end', () => {
    const v = make();
    type(enter(v, 0, 0, 1), ' _it_ on');
    expect(row(v, 0)).toBe('| **a _it_ on** | b |');
    v.destroy();
  });
  it('typing over a whole bold cell stays bold', () => {
    const v = make();
    const c = enter(v, 0, 0, 0, 1);
    const e = new Event('beforeinput', { bubbles: true });
    Object.assign(e, { inputType: 'insertText', data: 'n' });
    c.dispatchEvent(e);
    c.textContent = ''; // (the browser drops the emptied element)
    selectInCell(c, 0);
    type(c, 'new');
    expect(row(v, 0)).toBe('| **new** | b |');
    v.destroy();
  });
  it('typing in the last cell adds nothing below the table', () => {
    const v = make(`Top\n\n${DOC}\n\nThe end.`);
    type(enter(v, 1, 1, 1), ', ok');
    expect(v.state.doc.toString()).toMatch(/^Top\n\n\|[^]*, ok \|\n\nThe end\.$/);
    undo(v); // the whole stretch, not a letter
    expect(cell(v, 1, 1).textContent).toBe('d');
    v.destroy();
  });
  it('typing at a link’s end is after the link', () => {
    const v = make();
    type(enter(v, 1, 1, 1), ' x');
    expect(row(v, 1)).toBe('| c | [d](https://x.com) x |');
    v.destroy();
  });
  it('bold for the selection, and for what is typed next', () => {
    const v = make();
    enter(v, 1, 0, 0, 1);
    expect(toggleCellMark(v, 'bold')).toBe(true);
    expect(row(v, 1)).toContain('| **c** |');
    toggleCellMark(v, 'bold');
    expect(row(v, 1)).toContain('| c |');
    const c = enter(v, 1, 0, 1);
    type(c, ' ');
    toggleCellMark(v, 'italic');
    type(c, 'z');
    toggleCellMark(v, 'italic');
    type(c, ' q');
    expect(row(v, 1)).toContain('| c _z_ q |');
    v.destroy();
  });
  it('is not the cells’ business when the caret is in the note', () => {
    const v = make();
    (document.activeElement as HTMLElement | null)?.blur();
    expect(toggleCellMark(v, 'bold')).toBe(false);
    expect(cellLink(v)).toBeNull();
    v.destroy();
  });
  it('links are made and taken off with the dialog', () => {
    const v = make();
    enter(v, 1, 0, 0, 1);
    setCellLink(v, cellLink(v)!, 'z.com', 'c');
    expect(row(v, 1)).toContain('| [c](https://z.com) |');
    enter(v, 1, 1, 0);
    const link = cellLink(v)!;
    expect(link).toMatchObject({ existing: true, url: 'https://x.com', text: 'd' });
    setCellLink(v, link, null, 'd');
    expect(row(v, 1)).toMatch(/\| d \|$/);
    v.destroy();
  });
  it('a paste arrives formatted, on one line', () => {
    const v = make();
    const c = enter(v, 1, 0, 1);
    const e = new Event('paste', { bubbles: true, cancelable: true });
    const data: Record<string, string> = { 'text/html': '<p><b>big</b> <i>x</i></p><p>2</p>' };
    Object.defineProperty(e, 'clipboardData', { value: { getData: (t: string) => data[t] ?? '' } });
    c.dispatchEvent(e);
    expect(row(v, 1)).toContain('| c**big** _x_ 2 |');
    v.destroy();
  });
});

describe('a cell is its characters', () => {
  it('reads back exactly what it was drawn from', () => {
    const texts = [
      'a **b _c_** d',
      '[x **y**](https://z.com)!',
      '`a|b` H<sub>2</sub>O',
      'n[^1] ok',
      '2\\*3\\* **b**',
    ];
    for (const text of texts) {
      const v = make(`| ${text.replace(/\|/g, '\\|')} | b |\n| --- | --- |\n| c | d |`);
      const c = cell(v, 0, 0);
      expect(charsMarkdown(readCell(c))).toBe(text);
      const n = readCell(c).length;
      c.focus();
      for (let i = 0; i <= n; i++) {
        selectInCell(c, i);
        expect(cellSelection(c)).toEqual({ from: i, to: i });
      }
      v.destroy();
    }
  });
  it('waits for the second star of `**z**`', () => {
    const chars = (s: string) => [...s].flatMap((ch) => readRuns(ch).chars);
    expect(settleTyping(chars('**z*'), 4, '*')).toBeNull();
    const done = settleTyping(chars('**z**'), 5, '*')!;
    expect(visibleOf(done.chars)).toBe('z');
  });
});
