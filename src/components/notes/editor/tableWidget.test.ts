import { describe, expect, it } from 'vitest';
import { Text } from '@codemirror/state';
import { exitEdit, tableSeparation } from './tableWidget';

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
