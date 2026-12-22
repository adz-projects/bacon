import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DeltaChannel, coalesce } from './deltas';

describe('coalesce', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('joins the pieces of each conversation, in order', () => {
    const got: [string, string][] = [];
    const c = coalesce((id, text) => got.push([id, text]));
    c.push('a', 'Hel');
    c.push('b', 'x');
    c.push('a', 'lo');
    expect(got).toEqual([]);
    vi.advanceTimersByTime(50);
    expect(got).toEqual([
      ['a', 'Hello'],
      ['b', 'x'],
    ]);
    c.push('a', '!');
    vi.advanceTimersByTime(50);
    expect(got[2]).toEqual(['a', '!']);
  });

  it('hands on everything before the end, and nothing after it', () => {
    const got: string[] = [];
    const channel = new DeltaChannel();
    const c = channel.add((_, text) => got.push(text));
    c.push('a', 'last words');
    channel.flush();
    vi.advanceTimersByTime(100);
    expect(got).toEqual(['last words']);
  });
});
