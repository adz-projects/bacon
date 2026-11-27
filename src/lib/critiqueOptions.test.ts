import { describe, expect, it } from 'vitest';
import { critiqueMessage, DEFAULT_CRITIQUE_OPTIONS } from './critiqueOptions';

describe('critiqueMessage', () => {
  it('sends nothing extra for the defaults', () => {
    expect(critiqueMessage(DEFAULT_CRITIQUE_OPTIONS, '')).toBe('');
    expect(critiqueMessage(DEFAULT_CRITIQUE_OPTIONS, ' focus on the intro ')).toBe(
      'focus on the intro'
    );
  });

  it('puts the chosen options first, in the words the editor reads', () => {
    expect(
      critiqueMessage(
        { genre: 'memo', stage: 'polish', factCheck: true, sketches: false },
        'for my manager'
      )
    ).toBe('genre=memo stage=polish factcheck sketches=off for my manager');
  });
});
