import { describe, expect, it } from 'vitest';
import {
  critiqueMessage,
  DEFAULT_CRITIQUE_OPTIONS,
  isCritiqueRequestText,
} from './critiqueOptions';

describe('critiqueMessage', () => {
  it('sends nothing extra for the defaults', () => {
    expect(critiqueMessage(DEFAULT_CRITIQUE_OPTIONS, '')).toBe('');
    expect(critiqueMessage(DEFAULT_CRITIQUE_OPTIONS, ' focus on the intro ')).toBe(
      'focus on the intro'
    );
  });

  it('adds a natural fact-check request when the checkbox is enabled', () => {
    expect(
      critiqueMessage({ ...DEFAULT_CRITIQUE_OPTIONS, factCheck: true }, 'for my manager')
    ).toBe('for my manager (Please also verify sources and fact-check.)');
    expect(critiqueMessage({ ...DEFAULT_CRITIQUE_OPTIONS, factCheck: true }, '')).toBe(
      'Fact-check and verify sources.'
    );
  });

  it('recognizes critique user messages in chat history', () => {
    expect(isCritiqueRequestText('Critique this note.')).toBe(true);
    expect(isCritiqueRequestText('Critique: verify the sources')).toBe(true);
    expect(isCritiqueRequestText('Let us rewrite paragraph 2')).toBe(false);
  });
});
