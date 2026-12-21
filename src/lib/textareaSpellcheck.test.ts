import { describe, expect, it } from 'vitest';
import { matchWordCase, replaceRange, wordRangeAt } from './textareaSpellcheck';

describe('textareaSpellcheck', () => {
  it('finds the checkable word under the caret', () => {
    const text = 'Please teh draft now';
    expect(wordRangeAt(text, 8, 8)).toEqual({ from: 7, to: 10, word: 'teh' });
    expect(wordRangeAt(text, 7, 7)).toEqual({ from: 7, to: 10, word: 'teh' });
    expect(wordRangeAt(text, 10, 10)).toEqual({ from: 7, to: 10, word: 'teh' });
    expect(wordRangeAt(text, 14, 14)).toEqual({ from: 11, to: 16, word: 'draft' });
  });

  it('finds a single-word selection and ignores multi-word selections', () => {
    const text = 'Check recive here';
    expect(wordRangeAt(text, 6, 12)).toEqual({ from: 6, to: 12, word: 'recive' });
    expect(wordRangeAt(text, 0, 12)).toBeNull();
  });

  it('skips acronyms, numbers, single letters, and camelCase', () => {
    expect(wordRangeAt('See NASA today', 5, 5)).toBeNull();
    expect(wordRangeAt('Check v2 here', 7, 7)).toBeNull();
    expect(wordRangeAt('Use iPhone here', 6, 6)).toBeNull();
    expect(wordRangeAt('I am here', 0, 0)).toBeNull();
  });

  it('matches capitalization and replaces cleanly', () => {
    expect(matchWordCase('Recive', 'receive')).toBe('Receive');
    expect(matchWordCase('RECIVE', 'receive')).toBe('RECEIVE');
    expect(matchWordCase('don’t', "don't")).toBe('don’t');
    expect(replaceRange('Please recive it', 7, 13, 'receive')).toEqual({
      value: 'Please receive it',
      caret: 14,
    });
  });
});
