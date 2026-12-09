import { describe, expect, it } from 'vitest';
import { EditorState } from '@codemirror/state';
import type { Decoration } from '@codemirror/view';
import { diffField, diffView, RevertWidget, setDiffBase } from './diffView';

function isRevert(deco: Decoration): boolean {
  return deco.spec.widget instanceof RevertWidget;
}

function decoCount(state: EditorState): number {
  let count = 0;
  state.field(diffField).decorations.between(0, state.doc.length, (_f, _t, deco) => {
    if (!isRevert(deco)) count += 1;
  });
  return count;
}

function revertCount(state: EditorState): number {
  let count = 0;
  state.field(diffField).decorations.between(0, state.doc.length, (_f, _t, deco) => {
    if (isRevert(deco)) count += 1;
  });
  return count;
}

describe('diffView StateField', () => {
  it('stays empty until a diff base is set, then marks additions and deletions', () => {
    let state = EditorState.create({
      doc: 'The quick red fox.',
      extensions: [diffView()],
    });
    expect(decoCount(state)).toBe(0);

    state = state.update({
      effects: setDiffBase.of('The quick brown fox.'),
    }).state;
    expect(decoCount(state)).toBe(2); // 1 del widget ("brown"), 1 add mark ("red")

    // Live edit updates the diff decorations immediately.
    state = state.update({
      changes: { from: 10, to: 13, insert: 'brown' },
    }).state;
    expect(decoCount(state)).toBe(0);

    // Clearing the base drops all diff decorations.
    state = state.update({
      effects: setDiffBase.of(null),
    }).state;
    expect(decoCount(state)).toBe(0);
  });

  it('handles full-line deletions at start and end of document without throwing', () => {
    const startDeleted = EditorState.create({
      doc: 'Remaining line',
      extensions: [diffView('Removed first line\nRemaining line')],
    });
    expect(decoCount(startDeleted)).toBe(1);

    const endDeleted = EditorState.create({
      doc: 'First line',
      extensions: [diffView('First line\nRemoved last line')],
    });
    expect(decoCount(endDeleted)).toBe(1);
  });

  it('puts one undo button beside each separate change', () => {
    const state = EditorState.create({
      doc: 'Alpha BETA gamma DELTA.',
      extensions: [diffView('Alpha beta gamma delta.')],
    });
    expect(revertCount(state)).toBe(2);

    // A whole-line deletion carries its button inside the deleted block.
    const block = EditorState.create({
      doc: 'Remaining line',
      extensions: [diffView('Removed first line\nRemaining line')],
    });
    expect(revertCount(block)).toBe(0);
  });
});
