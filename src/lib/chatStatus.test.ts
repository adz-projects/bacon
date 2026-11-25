import { describe, expect, it } from 'vitest';
import {
  applyDeltaEvent,
  applyStatusEvent,
  initialStatus,
  resolveVisibleStatus,
} from './chatStatus';

describe('chatStatus', () => {
  it('progresses cleanly across prep, thinking, tools, streaming deltas, fences, and post steps', () => {
    let tracker = initialStatus('Reading note…');
    expect(resolveVisibleStatus(true, '', null, tracker, 'Fallback…')).toBe('Reading note…');

    tracker = applyStatusEvent(tracker, 'Checking Zotero…', 'tool');
    expect(resolveVisibleStatus(true, 'Partial prose', null, tracker, 'Fallback…')).toBe(
      'Checking Zotero…'
    );

    // Once text delta arrives after the tool finishes, midStreamStatus clears so prose streams cleanly.
    tracker = applyDeltaEvent(tracker);
    expect(resolveVisibleStatus(true, 'Partial prose', null, tracker, 'Fallback…')).toBeNull();

    // A hidden fence still surfaces a live status even if prose preceded it.
    expect(
      resolveVisibleStatus(true, 'Intro prose', 'Writing revisions…', tracker, 'Fallback…')
    ).toBe('Writing revisions…');

    // Post-stream step remains visible until done.
    tracker = applyStatusEvent(tracker, 'Applying edits to your note…', 'post');
    expect(resolveVisibleStatus(true, 'Intro prose', null, tracker, 'Fallback…')).toBe(
      'Applying edits to your note…'
    );
  });

  it('clears on clear phase or non-busy', () => {
    let tracker = initialStatus('Reading note…');
    tracker = applyStatusEvent(tracker, '', 'clear');
    expect(tracker).toEqual({ status: null, midStreamStatus: null });
    expect(resolveVisibleStatus(false, '', null, tracker, 'Fallback…')).toBeNull();
  });
});
