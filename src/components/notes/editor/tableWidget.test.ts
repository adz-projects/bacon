import { describe, expect, it } from 'vitest';
import { Text } from '@codemirror/state';
import { exitEdit, tableJoin, tableSeparation } from './tableWidget';

const TABLE = ['| A |', '| --- |', '| 1 |'];

/** Apply the plan, type `x` at the caret, and return the resulting lines. */
function leave(lines: string[], where: 'above' | 'below'): string[] {
  const doc = Text.of(lines);
  const start = lines.indexOf(TABLE[0]);
  const from = doc.line(start + 1).from;
  const to = doc.line(start + TABLE.length).to;
  const plan = exitEdit(doc, from, to, where);
  let text = doc.toString();
  const anchor = plan.anchor;
  if (plan.insert) {
    text = text.slice(0, plan.insert.at) + plan.insert.text + text.slice(plan.insert.at);
  }
  text = text.slice(0, anchor) + 'x' + text.slice(anchor);
  return text.split('\n');
}

describe('leaving a table', () => {
  it('never puts the caret on a line touching the table', () => {
    expect(leave([...TABLE], 'below')).toEqual([...TABLE, '', 'x']);
    expect(leave([...TABLE, ''], 'below')).toEqual([...TABLE, '', 'x']);
    expect(leave([...TABLE, '', 'after'], 'below')).toEqual([...TABLE, '', 'x', 'after']);
    expect(leave([...TABLE], 'above')).toEqual(['x', '', ...TABLE]);
    expect(leave(['before', ...TABLE], 'above')).toEqual(['beforex', '', ...TABLE]);
    expect(leave(['before', '', ...TABLE], 'above')).toEqual(['beforex', '', ...TABLE]);
  });
});

describe('typing next to a table', () => {
  const lines = ['before', '', ...TABLE, '', 'after'];
  const doc = Text.of(lines);
  const table = { from: doc.line(3).from, to: doc.line(5).to };

  it('pads text typed at the end of the last row onto its own paragraph', () => {
    expect(tableSeparation(doc, [table], table.to, 'x')).toEqual({ before: '\n\n', after: '' });
    expect(tableSeparation(doc, [table], table.to, '\nx')).toEqual({ before: '\n', after: '' });
  });

  it('pads text typed on the empty line just below or above', () => {
    expect(tableSeparation(doc, [table], doc.line(6).from, 'x')).toEqual({
      before: '\n',
      after: '',
    });
    expect(tableSeparation(doc, [table], doc.line(2).from, 'x')).toEqual({
      before: '',
      after: '\n',
    });
  });

  it('pads text typed at the start of the header', () => {
    expect(tableSeparation(doc, [table], table.from, 'x')).toEqual({ before: '', after: '\n\n' });
  });

  it('leaves text elsewhere, and bare newlines, alone', () => {
    expect(tableSeparation(doc, [table], doc.line(7).from, 'x')).toEqual({ before: '', after: '' });
    expect(tableSeparation(doc, [table], table.to, '\n')).toEqual({ before: '', after: '' });
  });
});

describe('deleting a line into a table', () => {
  const doc = Text.of(['before', ...TABLE, 'after']);
  const table = { from: doc.line(2).from, to: doc.line(4).to };

  it('sees a join into the header or the last row', () => {
    // Delete at the end of the line directly above.
    expect(tableJoin(doc, [table], doc.line(1).to, doc.line(2).from)).toBe(true);
    // Backspace at the start of the line directly below.
    expect(tableJoin(doc, [table], doc.line(4).to, doc.line(5).from)).toBe(true);
  });

  it('allows deleting the table itself, its text, or the whole line beside it', () => {
    // The table goes whole.
    expect(tableJoin(doc, [table], table.from, table.to)).toBe(false);
    // Only the line above’s text: no newline is touched.
    expect(tableJoin(doc, [table], doc.line(1).from, doc.line(1).to)).toBe(false);
    // The whole line above (text and its newline) goes.
    expect(tableJoin(doc, [table], doc.line(1).from, table.from)).toBe(false);
    // The whole line below (newline and its text) goes.
    expect(tableJoin(doc, [table], table.to, doc.line(5).to)).toBe(false);
  });
});
