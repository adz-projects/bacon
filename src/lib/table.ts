/** GFM pipe tables as data: parse a table's markdown into cells, change it, and
    write it back. Pure — the editor's table widget is built on these. */

export type Align = 'left' | 'center' | 'right' | null;

export interface TableModel {
  /** Row 0 is the header row. Every row has `aligns.length` cells. */
  rows: string[][];
  aligns: Align[];
}

/** Split one table line into cell texts, honouring `\|` escapes. */
export function splitRow(line: string): string[] {
  let text = line.trim();
  if (text.startsWith('|')) text = text.slice(1);
  if (text.endsWith('|') && !text.endsWith('\\|')) text = text.slice(0, -1);
  const cells: string[] = [];
  let current = '';
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (ch === '\\' && text[i + 1] === '|') {
      current += '|';
      i += 1;
    } else if (ch === '|') {
      cells.push(current.trim());
      current = '';
    } else {
      current += ch;
    }
  }
  cells.push(current.trim());
  return cells;
}

function parseAlign(cell: string): Align {
  const c = cell.trim();
  const left = c.startsWith(':');
  const right = c.endsWith(':');
  if (left && right) return 'center';
  if (right) return 'right';
  if (left) return 'left';
  return null;
}

const DELIMITER_RE = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

/** A table's markdown (header, delimiter row, body rows) as a model; `null`
    when the text is not a table. */
export function parseTable(markdown: string): TableModel | null {
  const lines = markdown.split('\n').filter((l) => l.trim() !== '');
  if (lines.length < 2 || !DELIMITER_RE.test(lines[1])) return null;
  const header = splitRow(lines[0]);
  const aligns = splitRow(lines[1]).map(parseAlign);
  const width = Math.max(header.length, aligns.length, 1);
  const fit = (cells: string[]) => Array.from({ length: width }, (_, i) => cells[i] ?? '');
  const alignRow: Align[] = Array.from({ length: width }, (_, i) => aligns[i] ?? null);
  return {
    rows: [fit(header), ...lines.slice(2).map((l) => fit(splitRow(l)))],
    aligns: alignRow,
  };
}

function escapeCell(text: string): string {
  // A cell is one line; pipes are escaped so they stay inside the cell.
  return text.replace(/\r?\n/g, ' ').replace(/\|/g, '\\|');
}

function delimiter(align: Align, width: number): string {
  const dashes = '-'.repeat(Math.max(3, width - (align === 'center' ? 2 : align ? 1 : 0)));
  if (align === 'center') return `:${dashes}:`;
  if (align === 'left') return `:${dashes}`;
  if (align === 'right') return `${dashes}:`;
  return dashes;
}

/** The model as markdown, columns padded so the raw text lines up. No
    trailing newline. */
export function serializeTable(table: TableModel): string {
  const cols = table.aligns.length;
  const escaped = table.rows.map((row) => row.map(escapeCell));
  const widths = Array.from({ length: cols }, (_, c) =>
    Math.max(3, ...escaped.map((row) => [...(row[c] ?? '')].length))
  );
  const line = (cells: string[]) =>
    `| ${cells.map((cell, c) => cell + ' '.repeat(widths[c] - [...cell].length)).join(' | ')} |`;
  const out = [line(escaped[0])];
  out.push(`| ${table.aligns.map((a, c) => delimiter(a, widths[c])).join(' | ')} |`);
  for (const row of escaped.slice(1)) out.push(line(row));
  return out.join('\n');
}

/** A new table: `rows` counts the header row, so it is at least 2. */
export function newTable(rows: number, cols: number): TableModel {
  const r = Math.max(2, Math.floor(rows));
  const c = Math.max(1, Math.floor(cols));
  return {
    rows: [
      Array.from({ length: c }, (_, i) => `Column ${i + 1}`),
      ...Array.from({ length: r - 1 }, () => Array.from({ length: c }, () => '')),
    ],
    aligns: Array.from({ length: c }, () => null),
  };
}

const clone = (t: TableModel): TableModel => ({
  rows: t.rows.map((r) => [...r]),
  aligns: [...t.aligns],
});

/** Insert an empty row at `index` (never above the header). */
export function insertRow(table: TableModel, index: number): TableModel {
  const t = clone(table);
  const at = Math.min(Math.max(1, index), t.rows.length);
  t.rows.splice(
    at,
    0,
    t.aligns.map(() => '')
  );
  return t;
}

/** Remove row `index`. The header row stays; a table keeps one body row. */
export function deleteRow(table: TableModel, index: number): TableModel {
  if (index < 1 || table.rows.length <= 2) return table;
  const t = clone(table);
  t.rows.splice(index, 1);
  return t;
}

/** Insert an empty column at `index`. */
export function insertColumn(table: TableModel, index: number): TableModel {
  const t = clone(table);
  const at = Math.min(Math.max(0, index), t.aligns.length);
  t.aligns.splice(at, 0, null);
  t.rows.forEach((row, r) => row.splice(at, 0, r === 0 ? `Column ${at + 1}` : ''));
  return t;
}

/** Remove column `index`; a table keeps at least one column. */
export function deleteColumn(table: TableModel, index: number): TableModel {
  if (table.aligns.length <= 1 || index < 0 || index >= table.aligns.length) return table;
  const t = clone(table);
  t.aligns.splice(index, 1);
  t.rows.forEach((row) => row.splice(index, 1));
  return t;
}

/** Set one column's alignment. */
export function alignColumn(table: TableModel, col: number, align: Align): TableModel {
  const t = clone(table);
  if (col >= 0 && col < t.aligns.length) t.aligns[col] = align;
  return t;
}

/** Set one cell's text. */
export function setCell(table: TableModel, row: number, col: number, text: string): TableModel {
  const t = clone(table);
  if (t.rows[row] && col >= 0 && col < t.aligns.length) t.rows[row][col] = text;
  return t;
}
