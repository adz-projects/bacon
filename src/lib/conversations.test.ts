import { describe, expect, it } from 'vitest';
import { conversationLabel, isCompileRequest } from './conversations';

describe('conversationLabel', () => {
  const conv = (title: string, session_id: string | null) => ({
    id: 'c',
    scope_folder_id: null,
    session_id,
    title,
    created_at: '2026-01-01T00:00:00Z',
  });
  it('uses the first question, and says so when there is none', () => {
    expect(conversationLabel(conv('What is X?', 's'), 'Research')).toBe('What is X?');
    expect(conversationLabel(conv('Research', null), 'Research')).toBe('New chat');
    expect(conversationLabel(conv('Research', 's'), 'Research')).toBe('Earlier chat');
    expect(conversationLabel(conv(' ', null), 'Ask everything')).toBe('New chat');
  });
});

describe('isCompileRequest', () => {
  it('knows its own requests from a question that starts the same', () => {
    expect(isCompileRequest('Compile “A” and “B” into one new note.')).toBe(true);
    expect(
      isCompileRequest('Compile the 3 selected note(s) and source(s) into one new note.')
    ).toBe(true);
    expect(isCompileRequest('Compile a list of the dates')).toBe(false);
  });
});
