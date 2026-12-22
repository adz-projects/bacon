import { describe, expect, it } from 'vitest';
import { changedSpan, mergeText, mergeTitle } from './mergeText';

describe('changedSpan', () => {
  it('finds the one stretch that differs', () => {
    expect(changedSpan('one two three', 'one 2 three')).toEqual({ from: 4, to: 7, insert: '2' });
    expect(changedSpan('same', 'same')).toBeNull();
    expect(changedSpan('ab', 'aab')).toEqual({ from: 1, to: 1, insert: 'a' });
  });

  it('never cuts an emoji in half', () => {
    const span = changedSpan('a😀b', 'a😁b')!;
    expect(span).toEqual({ from: 1, to: 3, insert: '😁' });
  });
});

describe('mergeText', () => {
  const base = 'First line.\n\nSecond line.\n';

  it('takes the only side that changed', () => {
    expect(mergeText(base, base, 'x')).toEqual({ text: 'x', conflict: false });
    expect(mergeText(base, 'x', base)).toEqual({ text: 'x', conflict: false });
  });

  it('keeps typing and a change elsewhere in the note', () => {
    const mine = base.replace('First', 'The first');
    const theirs = `${base}\nAppended by a tool.\n`;
    expect(mergeText(base, mine, theirs)).toEqual({
      text: 'The first line.\n\nSecond line.\n\nAppended by a tool.\n',
      conflict: false,
    });
    // The same whichever side is the user's.
    expect(mergeText(base, theirs, mine).text).toBe(mergeText(base, mine, theirs).text);
  });

  it('keeps both when typing at the end meets an append', () => {
    expect(mergeText('Note', 'Note and more', 'Note\n\nTool')).toEqual({
      text: 'Note and more\n\nTool',
      conflict: false,
    });
  });

  it('says so when both rewrote the same passage, keeping the user’s', () => {
    const mine = base.replace('Second', 'My');
    const theirs = base.replace('Second', 'Their');
    expect(mergeText(base, mine, theirs)).toEqual({ text: mine, conflict: true });
  });
});

it('a title follows the user when they changed it', () => {
  expect(mergeTitle('a', 'a', 'b')).toBe('b');
  expect(mergeTitle('a', 'c', 'b')).toBe('c');
});
