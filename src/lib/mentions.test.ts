import { describe, expect, it } from 'vitest';
import { insertMention, mentionAt } from './mentions';

describe('mentionAt', () => {
  it('reads the title being typed after an @', () => {
    expect(mentionAt('@', 1)).toEqual({ start: 0, query: '' });
    expect(mentionAt('use @Pla', 8)).toEqual({ start: 4, query: 'Pla' });
    // Titles have spaces: the query runs to the caret.
    expect(mentionAt('see @Plan for sp', 16)).toEqual({ start: 4, query: 'Plan for sp' });
    expect(mentionAt('("@Pl', 5)).toEqual({ start: 2, query: 'Pl' });
  });

  it('is not a mention in an address, after a line break, or after a space', () => {
    expect(mentionAt('mail me@home', 12)).toBeNull();
    expect(mentionAt('@Plan\nnext', 10)).toBeNull();
    expect(mentionAt('@ plan', 6)).toBeNull();
    expect(mentionAt('no at sign', 10)).toBeNull();
    expect(mentionAt(`@${'x'.repeat(61)}`, 62)).toBeNull();
  });

  it('only looks before the caret', () => {
    expect(mentionAt('@Plan and more', 5)).toEqual({ start: 0, query: 'Plan' });
  });
});

describe('insertMention', () => {
  it('replaces what was typed with the full title and a space', () => {
    expect(insertMention('use @pla now', 4, 8, 'Plan B')).toEqual({
      value: 'use @Plan B now',
      caret: 12,
    });
    expect(insertMention('@pl', 0, 3, 'Plan')).toEqual({ value: '@Plan ', caret: 6 });
  });
});
