import { describe, expect, it } from 'vitest';
import {
  alignColumn,
  deleteColumn,
  deleteRow,
  insertColumn,
  insertRow,
  newTable,
  parseTable,
  serializeTable,
  setCell,
  splitRow,
} from './table';

describe('table model', () => {
  const md = ['| A | B |', '| :-- | --: |', '| 1 | 2 |', '| x \\| y | |'].join('\n');

  it('parses cells, alignment and escaped pipes', () => {
    const t = parseTable(md)!;
    expect(t.rows).toEqual([
      ['A', 'B'],
      ['1', '2'],
      ['x | y', ''],
    ]);
    expect(t.aligns).toEqual(['left', 'right']);
  });

  it('round-trips through serialize', () => {
    const t = parseTable(md)!;
    expect(parseTable(serializeTable(t))).toEqual(t);
    expect(splitRow('| a \\| b | c |')).toEqual(['a | b', 'c']);
  });

  it('pads short rows and rejects non-tables', () => {
    expect(parseTable('| A | B |\n| --- | --- |\n| only |')!.rows[1]).toEqual(['only', '']);
    expect(parseTable('just text\nmore text')).toBeNull();
  });

  it('builds a new table of the chosen size', () => {
    const t = newTable(3, 4);
    expect(t.rows).toHaveLength(3);
    expect(t.rows[0]).toEqual(['Column 1', 'Column 2', 'Column 3', 'Column 4']);
    expect(newTable(1, 0).rows).toHaveLength(2);
    expect(newTable(1, 0).aligns).toHaveLength(1);
  });

  it('adds and removes rows and columns', () => {
    let t = newTable(2, 2);
    t = setCell(t, 1, 0, 'a');
    t = insertRow(t, 2);
    expect(t.rows).toHaveLength(3);
    t = insertRow(t, 0); // never above the header
    expect(t.rows[0][0]).toBe('Column 1');
    t = deleteRow(t, 1);
    expect(t.rows).toHaveLength(3);
    expect(deleteRow(newTable(2, 2), 1).rows).toHaveLength(2); // keeps one body row
    expect(deleteRow(t, 0)).toBe(t); // the header stays
    t = insertColumn(t, 1);
    expect(t.aligns).toHaveLength(3);
    expect(t.rows.every((r) => r.length === 3)).toBe(true);
    t = deleteColumn(t, 0);
    expect(t.aligns).toHaveLength(2);
    const one = deleteColumn(deleteColumn(t, 0), 0);
    expect(one.aligns).toHaveLength(1);
  });
});

describe('column alignment', () => {
  it('sets one column and writes the delimiter accordingly', () => {
    const base = {
      rows: [
        ['a', 'b'],
        ['c', 'd'],
      ],
      aligns: [null, null] as const,
    };
    const t = alignColumn({ rows: base.rows, aligns: [...base.aligns] }, 1, 'center');
    expect(t.aligns).toEqual([null, 'center']);
    expect(serializeTable(t).split('\n')[1]).toBe('| --- | :---: |');
    expect(alignColumn(t, 0, 'right').aligns).toEqual(['right', 'center']);
    expect(alignColumn(t, 9, 'left').aligns).toEqual(t.aligns);
  });
});
