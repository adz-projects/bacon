import { describe, expect, it } from 'vitest';
import { markerIds } from './AnswerText';

describe('markerIds', () => {
  it('reads one id', () => {
    expect(markerIds('note:abc:0')).toEqual(['note:abc:0']);
  });

  it('reads several ids in one bracket, with or without the repeated prefix', () => {
    expect(markerIds(' note:a:1, chunk:source:b:2 ; source:c:3')).toEqual([
      'note:a:1',
      'source:b:2',
      'source:c:3',
    ]);
  });

  it('ignores empties', () => {
    expect(markerIds(' , ')).toEqual([]);
  });
});
