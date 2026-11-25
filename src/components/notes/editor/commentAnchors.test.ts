import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import {
  DRAFT_THREAD_ID,
  externalReplace,
  locateThreadRange,
  rangeOf,
  readAnchors,
  readDraftAnchor,
  setCommentRanges,
  commentAnchors,
} from './commentAnchors';

const thread = (
  start: number,
  quote: string,
  status: 'open' | 'detached' | 'resolved' = 'open'
) => ({
  anchor_start: start,
  anchor_quote: quote,
  status,
});

describe('locateThreadRange', () => {
  it('uses the saved offset while the quote is still there', () => {
    expect(locateThreadRange('alpha beta gamma', thread(6, 'beta'))).toEqual({ from: 6, to: 10 });
  });

  it('falls back to the nearest occurrence when text shifted', () => {
    expect(locateThreadRange('xx beta yy beta zz', thread(12, 'beta'))).toEqual({
      from: 11,
      to: 15,
    });
  });

  it('is null for detached threads and vanished text', () => {
    expect(locateThreadRange('alpha beta', thread(6, 'beta', 'detached'))).toBeNull();
    // A resolved (archived) comment is not highlighted either.
    expect(locateThreadRange('alpha beta', thread(6, 'beta', 'resolved'))).toBeNull();
    expect(locateThreadRange('alpha gamma', thread(6, 'beta'))).toBeNull();
  });

  it('converts byte offsets for non-ASCII text', () => {
    // "é" is two bytes in UTF-8 but one UTF-16 unit.
    const doc = 'é beta';
    expect(locateThreadRange(doc, thread(3, 'beta'))).toEqual({ from: 2, to: 6 });
  });
});

function stateWith(doc: string, from: number, to: number) {
  const state = EditorState.create({ doc, extensions: [commentAnchors(() => {})] });
  return state.update({
    effects: setCommentRanges.of({ ranges: [{ id: 't1', from, to }], activeId: null }),
  }).state;
}

describe('comment anchors follow the text', () => {
  it('shift when text is typed before them', () => {
    const s = stateWith('alpha beta gamma', 6, 10).update({
      changes: { from: 0, insert: 'XX ' },
    }).state;
    expect(readAnchors(s)).toEqual([{ id: 't1', start: 9, end: 13, quote: 'beta' }]);
  });

  it('stay put when text is typed after them', () => {
    const s = stateWith('alpha beta gamma', 6, 10).update({
      changes: { from: 16, insert: '!' },
    }).state;
    expect(readAnchors(s)[0]).toMatchObject({ start: 6, end: 10, quote: 'beta' });
  });

  it('grow when text is typed inside them, not at their edges', () => {
    let s = stateWith('alpha beta gamma', 6, 10);
    s = s.update({ changes: { from: 8, insert: 'ZZ' } }).state;
    expect(readAnchors(s)[0].quote).toBe('beZZta');
    // Typing right at the start or end stays outside the comment.
    s = s.update({ changes: { from: 6, insert: '<' } }).state;
    s = s.update({ changes: { from: 13, insert: '>' } }).state;
    expect(readAnchors(s)[0].quote).toBe('beZZta');
  });

  it('collapse when their text is deleted, which reports an empty quote', () => {
    const s = stateWith('alpha beta gamma', 6, 10).update({
      changes: { from: 5, to: 11 },
    }).state;
    expect(readAnchors(s)[0]).toMatchObject({ quote: '', start: 5, end: 5 });
    expect(rangeOf(s, 't1')).toBeNull();
  });

  it('are cleared (not mismapped) when the whole document is replaced from outside', () => {
    const s = stateWith('alpha beta gamma', 6, 10).update({
      changes: { from: 0, to: 16, insert: 'something else' },
      annotations: externalReplace.of(true),
    }).state;
    expect(readAnchors(s)).toEqual([]);
  });

  it('excludes draft comment anchors from readAnchors while exposing them via readDraftAnchor', () => {
    const s = EditorState.create({
      doc: 'alpha beta gamma',
      extensions: [commentAnchors(() => {})],
    }).update({
      effects: setCommentRanges.of({
        ranges: [
          { id: 't1', from: 0, to: 5 },
          { id: DRAFT_THREAD_ID, from: 6, to: 10 },
        ],
        activeId: DRAFT_THREAD_ID,
      }),
    }).state;
    expect(readAnchors(s).map((a) => a.id)).toEqual(['t1']);
    expect(readDraftAnchor(s)).toEqual({ start: 6, end: 10, quote: 'beta' });
  });
});
