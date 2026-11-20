// @vitest-environment happy-dom
// The table as the reader sees it: cells formatted until focused, raw while
// edited, and the toolbar and arrows acting on the caret's cell.
import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { ensureSyntaxTree } from '@codemirror/language';
import { markdown, markdownLanguage } from '@codemirror/lang-markdown';
import { tableEditing } from './tableWidget';

const DOC = '| **a** | b |\n| --- | --- |\n| c | [d](https://x.com) |';

function make(doc = DOC, editable = true) {
  const view = new EditorView({
    state: EditorState.create({
      doc,
      extensions: [
        markdown({ base: markdownLanguage }),
        editable ? [] : EditorView.editable.of(false),
        tableEditing,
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

describe('cells read as formatted text until edited', () => {
  it('an unfocused cell renders its inline markdown', () => {
    const v = make();
    expect(cell(v, 0, 0).querySelector('strong')?.textContent).toBe('a');
    expect(cell(v, 1, 1).querySelector('a')?.getAttribute('href')).toBe('https://x.com');
    v.destroy();
  });

  it('a focused cell shows its raw markdown; leaving renders it again', () => {
    const v = make();
    const c = cell(v, 0, 0);
    c.focus();
    expect(c.textContent).toBe('**a**');
    expect(c.querySelector('strong')).toBeNull();
    cell(v, 1, 0).focus(); // leaving the first cell
    expect(c.querySelector('strong')?.textContent).toBe('a');
    v.destroy();
  });

  it('typing in a cell commits its raw markdown to the note', () => {
    const v = make();
    const c = cell(v, 0, 0);
    c.focus();
    c.textContent = '**z**';
    c.dispatchEvent(new Event('input', { bubbles: true }));
    expect(v.state.doc.toString()).toContain('| **z** |');
    expect(c.textContent).toBe('**z**');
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
    c.focus(); // caret at the end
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
