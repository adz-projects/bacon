import { describe, expect, it } from 'vitest';
import { isResearchRequestText, RESEARCH_PREFIX } from './research';

describe('isResearchRequestText', () => {
  it('knows a research question from a message about research', () => {
    expect(isResearchRequestText(`${RESEARCH_PREFIX}how do tides work?`)).toBe(true);
    expect(isResearchRequestText('Research shows that tides vary.')).toBe(false);
    expect(isResearchRequestText('What does the research say?')).toBe(false);
  });
});
