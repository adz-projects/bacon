import { describe, expect, it } from 'vitest';
import { ChangeSet } from '@codemirror/state';
import { toggleInline, toggleQuotePrefix, type InlineMark } from './markdown';

/** Apply an edit the way the editor does: the changes, then the selection mapped through them. */
function apply(doc: string, from: number, to: number, mark: InlineMark) {
  const edit = toggleInline(doc, from, to, mark);
  const set = ChangeSet.of(edit.changes, doc.length);
  let result = doc;
  for (const c of [...edit.changes].sort((a, b) => b.from - a.from)) {
    result = result.slice(0, c.from) + c.insert + result.slice(c.to);
  }
  const sel = edit.select
    ? { from: set.mapPos(edit.select.from, 1), to: set.mapPos(edit.select.to, -1) }
    : null;
  return { result, sel, cursor: edit.cursor };
}

describe('toggleInline', () => {
  it('wraps a selection and keeps the text selected', () => {
    const { result, sel } = apply('make it bold now', 8, 12, 'bold');
    expect(result).toBe('make it **bold** now');
    expect(result.slice(sel!.from, sel!.to)).toBe('bold');
  });

  it('removes markers that surround the selection', () => {
    const { result, sel } = apply('make it **bold** now', 10, 14, 'bold');
    expect(result).toBe('make it bold now');
    expect(result.slice(sel!.from, sel!.to)).toBe('bold');
  });

  it('removes markers that are inside the selection', () => {
    const { result, sel } = apply('make it **bold** now', 8, 16, 'bold');
    expect(result).toBe('make it bold now');
    expect(result.slice(sel!.from, sel!.to)).toBe('bold');
  });

  it('uses the right marker for each format', () => {
    expect(apply('a b c', 2, 3, 'italic').result).toBe('a _b_ c');
    expect(apply('a b c', 2, 3, 'strike').result).toBe('a ~~b~~ c');
    expect(apply('a b c', 2, 3, 'code').result).toBe('a `b` c');
  });

  it('keeps spaces at the edges of a selection outside the markers', () => {
    expect(apply('a  b c', 1, 5, 'bold').result).toBe('a  **b** c');
    expect(apply('a b  c', 1, 5, 'bold').result).toBe('a **b**  c');
  });

  it('uses the word under the cursor when nothing is selected', () => {
    expect(apply('say hello there', 7, 7, 'italic').result).toBe('say _hello_ there');
  });

  it('inserts an empty pair, cursor inside, when there is no word', () => {
    const { result, cursor } = apply('a  b', 2, 2, 'bold');
    expect(result).toBe('a **** b');
    expect(cursor).toBe(4);
  });

  it('wraps each line of a multi-line selection separately', () => {
    expect(apply('one\ntwo', 0, 7, 'bold').result).toBe('**one**\n**two**');
    // Unwrapped only when every line is wrapped; otherwise the rest are wrapped too.
    expect(apply('**one**\n**two**', 0, 15, 'bold').result).toBe('one\ntwo');
    expect(apply('**one**\ntwo', 0, 11, 'bold').result).toBe('****one****\n**two**');
  });

  it('toggles different formats independently', () => {
    expect(apply('**bold**', 2, 6, 'italic').result).toBe('**_bold_**');
  });
});

describe('toggleQuotePrefix', () => {
  it('quotes lines, and removes the quote when all are quoted', () => {
    expect(toggleQuotePrefix(['a', 'b'])).toEqual(['> a', '> b']);
    expect(toggleQuotePrefix(['> a', '> b'])).toEqual(['a', 'b']);
    expect(toggleQuotePrefix(['> a', 'b'])).toEqual(['> a', '> b']);
    expect(toggleQuotePrefix(['# Title'])).toEqual(['> Title']);
  });
});
