import { describe, expect, it } from 'vitest';
import { stripActionsBlock } from './organize';

describe('stripActionsBlock', () => {
  it('removes the changes block and keeps the prose around it', () => {
    const text = 'Done.\n```bacon-actions\n[{"op":"rename_note"}]\n```\nAll set.';
    expect(stripActionsBlock(text)).toBe('Done.\n\nAll set.');
  });

  it('hides a block that is still streaming in', () => {
    expect(stripActionsBlock('Moving them now.\n```bacon-actions\n[{"op":')).toBe(
      'Moving them now.'
    );
  });

  it('leaves other answers alone', () => {
    expect(stripActionsBlock('Plain answer')).toBe('Plain answer');
  });

  it('hides a request to read more, finished or still streaming', () => {
    expect(stripActionsBlock('```bacon-read\n["n1"]\n```')).toBe('');
    expect(stripActionsBlock('```bacon-read\n["n')).toBe('');
    expect(stripActionsBlock('```bacon-read\n["n1"]\n```\nThe answer.')).toBe('The answer.');
  });
});
