import { undo, redo } from '@codemirror/commands';
import { syntaxTree } from '@codemirror/language';
import { EditorState, RangeSetBuilder, StateField, type Range, type Text } from '@codemirror/state';
import { Decoration, EditorView, WidgetType, type DecorationSet } from '@codemirror/view';
import {
  deleteColumn,
  deleteRow,
  insertColumn,
  insertRow,
  newTable,
  parseTable,
  serializeTable,
  setCell,
  type TableModel,
} from '@/lib/table';

/**
 * Markdown tables shown as tables. Each GFM table in the note is replaced by
 * a grid whose cells are edited in place; every edit is written straight back
 * to the note's markdown (one undoable change), so the stored text is always a
 * plain pipe table. Tab / Shift+Tab move between cells and Tab past the last
 * cell adds a row; Enter moves down; the bar above the table adds and removes
 * rows and columns. Read-only views get the same table without editing.
 */

/** Where to put the caret once the table at `from` is redrawn. */
interface PendingFocus {
  from: number;
  row: number;
  col: number;
  selectAll?: boolean;
}

let pendingFocus: PendingFocus | null = null;

/** The doc range of the table whose widget is `dom`. */
function rangeOf(view: EditorView, dom: HTMLElement): { from: number; to: number } | null {
  let pos: number;
  try {
    pos = view.posAtDOM(dom);
  } catch {
    return null;
  }
  let found: { from: number; to: number } | null = null;
  view.state.field(tableField).between(pos, pos, (from, to) => {
    if (from === pos) found = { from, to };
  });
  return found;
}

function currentModel(view: EditorView, dom: HTMLElement) {
  const range = rangeOf(view, dom);
  if (!range) return null;
  const model = parseTable(view.state.sliceDoc(range.from, range.to));
  return model ? { range, model } : null;
}

function cellAt(dom: HTMLElement, row: number, col: number): HTMLElement | null {
  return dom.querySelector<HTMLElement>(`[data-row="${row}"][data-col="${col}"]`);
}

function focusCell(cell: HTMLElement, selectAll = false) {
  cell.focus();
  const sel = window.getSelection();
  if (!sel) return;
  const range = document.createRange();
  range.selectNodeContents(cell);
  if (!selectAll) range.collapse(false);
  sel.removeAllRanges();
  sel.addRange(range);
}

/** Put the caret where an edit asked for it, once the widget is in the DOM. */
function applyPendingFocus(view: EditorView, dom: HTMLElement) {
  // After the update that drew the widget has finished (it is synchronous).
  queueMicrotask(() => {
    if (!pendingFocus || !dom.isConnected) return;
    const range = rangeOf(view, dom);
    if (!range || range.from !== pendingFocus.from) return;
    const { row, col, selectAll } = pendingFocus;
    pendingFocus = null;
    const cell = cellAt(dom, row, col);
    if (cell) focusCell(cell, selectAll);
  });
}

/** Write a changed table back to the note. */
function commit(
  view: EditorView,
  dom: HTMLElement,
  model: TableModel,
  focus?: { row: number; col: number; selectAll?: boolean }
) {
  const range = rangeOf(view, dom);
  if (!range) return;
  if (focus) pendingFocus = { from: range.from, ...focus };
  view.dispatch({
    changes: { from: range.from, to: range.to, insert: serializeTable(model) },
    userEvent: 'input.table',
  });
}

/**
 * Where the caret goes when it leaves the table at `from`–`to`, and any text
 * needed to get there. A table runs on until a blank line, so the caret must
 * never land on a line touching the table: below, it goes past one blank line
 * (made if missing); above, onto the line before the blank line.
 */
export function exitEdit(
  doc: Text,
  from: number,
  to: number,
  where: 'above' | 'below'
): { insert?: { at: number; text: string }; anchor: number } {
  if (where === 'above') {
    const first = doc.lineAt(from);
    if (first.number === 1) return { insert: { at: 0, text: '\n\n' }, anchor: 0 };
    const prev = doc.line(first.number - 1);
    if (prev.text.trim() !== '') {
      return { insert: { at: first.from, text: '\n' }, anchor: prev.to };
    }
    if (prev.number === 1) return { insert: { at: 0, text: '\n' }, anchor: 0 };
    return { anchor: doc.line(prev.number - 1).to };
  }
  const last = doc.lineAt(to);
  if (last.number === doc.lines)
    return { insert: { at: doc.length, text: '\n\n' }, anchor: doc.length + 2 };
  const next = doc.line(last.number + 1);
  if (next.text.trim() !== '')
    return { insert: { at: last.to, text: '\n\n' }, anchor: last.to + 2 };
  if (next.number === doc.lines)
    return { insert: { at: doc.length, text: '\n' }, anchor: doc.length + 1 };
  const after = doc.line(next.number + 1);
  if (after.text.trim() === '') return { anchor: after.from };
  return { insert: { at: next.to, text: '\n' }, anchor: next.to + 1 };
}

/** Leave the table: the caret goes to the text above or below it. */
function exitTable(view: EditorView, dom: HTMLElement, where: 'above' | 'below') {
  const range = rangeOf(view, dom);
  if (!range) return;
  const plan = exitEdit(view.state.doc, range.from, range.to, where);
  view.dispatch({
    changes: plan.insert ? { from: plan.insert.at, insert: plan.insert.text } : undefined,
    selection: { anchor: plan.anchor },
    scrollIntoView: true,
  });
  view.focus();
}

const TOOLS: {
  label: string;
  title: string;
  run: (t: TableModel, r: number, c: number) => [TableModel, number, number];
}[] = [
  {
    label: '+ Row above',
    title: 'Insert a row above',
    run: (t, r, c) => [insertRow(t, Math.max(1, r)), Math.max(1, r), c],
  },
  {
    label: '+ Row below',
    title: 'Insert a row below',
    run: (t, r, c) => [insertRow(t, r + 1), r + 1, c],
  },
  {
    label: '− Row',
    title: 'Delete this row',
    run: (t, r, c) => [deleteRow(t, r), Math.min(r, t.rows.length - 2), c],
  },
  {
    label: '+ Column left',
    title: 'Insert a column to the left',
    run: (t, r, c) => [insertColumn(t, c), r, c],
  },
  {
    label: '+ Column right',
    title: 'Insert a column to the right',
    run: (t, r, c) => [insertColumn(t, c + 1), r, c + 1],
  },
  {
    label: '− Column',
    title: 'Delete this column',
    run: (t, r, c) => [deleteColumn(t, c), r, Math.min(c, t.aligns.length - 2)],
  },
];

class TableWidget extends WidgetType {
  constructor(
    readonly source: string,
    readonly canEdit: boolean
  ) {
    super();
  }

  eq(other: TableWidget): boolean {
    return other.source === this.source && other.canEdit === this.canEdit;
  }

  toDOM(view: EditorView): HTMLElement {
    const dom = document.createElement('div');
    dom.className = 'cm-table-widget';
    if (this.canEdit) dom.appendChild(this.toolbar(view, dom));
    const table = document.createElement('table');
    dom.appendChild(table);
    this.fill(view, dom, false);
    if (this.canEdit) this.listen(view, dom);
    applyPendingFocus(view, dom);
    return dom;
  }

  /** Same kind of widget, new markdown: patch the cells in place so the cell
      being typed in keeps its caret. */
  updateDOM(dom: HTMLElement, view: EditorView): boolean {
    if ((dom.dataset.editable === 'true') !== this.canEdit) return false;
    this.fill(view, dom, true);
    applyPendingFocus(view, dom);
    return true;
  }

  ignoreEvent(): boolean {
    return true;
  }

  private fill(_view: EditorView, dom: HTMLElement, keepTyping: boolean) {
    dom.dataset.editable = String(this.canEdit);
    const model = parseTable(this.source);
    const table = dom.querySelector('table')!;
    if (!model) return;
    const typing = keepTyping && dom.dataset.typing === 'true';
    dom.dataset.typing = '';
    const active = document.activeElement;
    const shapeSame =
      table.rows.length === model.rows.length &&
      table.rows[0]?.cells.length === model.aligns.length;
    if (!shapeSame) table.replaceChildren();
    model.rows.forEach((cells, r) => {
      const tr = shapeSame ? table.rows[r] : table.insertRow();
      cells.forEach((text, c) => {
        let cell = shapeSame ? (tr.cells[c] as HTMLElement) : null;
        if (!cell) {
          cell = document.createElement(r === 0 ? 'th' : 'td');
          cell.dataset.row = String(r);
          cell.dataset.col = String(c);
          if (this.canEdit) {
            cell.contentEditable = 'true';
            cell.spellcheck = true;
            cell.setAttribute('role', 'textbox');
            cell.setAttribute(
              'aria-label',
              r === 0 ? `Header, column ${c + 1}` : `Row ${r}, column ${c + 1}`
            );
          }
          tr.appendChild(cell);
        }
        const align = model.aligns[c];
        cell.style.textAlign = align ?? '';
        // The cell being typed in already shows what was typed.
        if (typing && cell === active) return;
        if (cell.textContent !== text) {
          const hadFocus = cell === active;
          cell.textContent = text;
          if (hadFocus) focusCell(cell);
        }
      });
    });
  }

  private toolbar(view: EditorView, dom: HTMLElement): HTMLElement {
    const bar = document.createElement('div');
    bar.className = 'cm-table-tools';
    bar.setAttribute('role', 'toolbar');
    bar.setAttribute('aria-label', 'Table');
    const add = (label: string, title: string, act: () => void) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = label;
      b.title = title;
      // Keep the cell focused: the buttons act on the cell the caret is in.
      b.addEventListener('mousedown', (e) => e.preventDefault());
      b.addEventListener('click', act);
      bar.appendChild(b);
    };
    for (const tool of TOOLS) {
      add(tool.label, tool.title, () => {
        const found = currentModel(view, dom);
        if (!found) return;
        const r = Number(dom.dataset.row ?? 1);
        const c = Number(dom.dataset.col ?? 0);
        const [next, row, col] = tool.run(found.model, r, c);
        commit(view, dom, next, { row: Math.max(0, row), col: Math.max(0, col) });
      });
    }
    add('Delete table', 'Delete the whole table', () => {
      const range = rangeOf(view, dom);
      if (!range) return;
      const end = Math.min(range.to + 1, view.state.doc.length);
      view.dispatch({
        changes: { from: range.from, to: end },
        selection: { anchor: range.from },
        userEvent: 'delete.table',
      });
      view.focus();
    });
    return bar;
  }

  private listen(view: EditorView, dom: HTMLElement) {
    const cellOf = (e: Event) => (e.target as HTMLElement).closest<HTMLElement>('[data-row]');
    const place = (cell: HTMLElement) => ({
      row: Number(cell.dataset.row),
      col: Number(cell.dataset.col),
    });

    dom.addEventListener('focusin', (e) => {
      const cell = cellOf(e);
      if (!cell) return;
      dom.dataset.row = cell.dataset.row;
      dom.dataset.col = cell.dataset.col;
    });

    dom.addEventListener('input', (e) => {
      const cell = cellOf(e);
      const found = currentModel(view, dom);
      if (!cell || !found) return;
      const { row, col } = place(cell);
      dom.dataset.typing = 'true';
      commit(view, dom, setCell(found.model, row, col, cell.textContent ?? ''));
    });

    // Cells hold plain text: a paste brings in text only, on one line.
    dom.addEventListener('paste', (e) => {
      if (!cellOf(e)) return;
      e.preventDefault();
      const text = (e.clipboardData?.getData('text/plain') ?? '').replace(/\s*\r?\n\s*/g, ' ');
      document.execCommand('insertText', false, text);
    });

    dom.addEventListener('keydown', (e) => {
      const cell = cellOf(e);
      const found = currentModel(view, dom);
      if (!cell || !found) return;
      const { row, col } = place(cell);
      const { model } = found;
      const rows = model.rows.length;
      const cols = model.aligns.length;
      const go = (r: number, c: number) => {
        const target = cellAt(dom, r, c);
        if (target) focusCell(target, true);
      };
      const mod = e.ctrlKey || e.metaKey;
      if (e.key === 'Tab') {
        e.preventDefault();
        if (e.shiftKey) {
          if (col > 0) go(row, col - 1);
          else if (row > 0) go(row - 1, cols - 1);
        } else if (col < cols - 1) {
          go(row, col + 1);
        } else if (row < rows - 1) {
          go(row + 1, 0);
        } else {
          // Past the last cell: a new row.
          commit(view, dom, insertRow(model, rows), { row: rows, col: 0 });
        }
      } else if (e.key === 'Enter') {
        e.preventDefault();
        if (row < rows - 1) go(row + 1, col);
        else exitTable(view, dom, 'below');
      } else if (e.key === 'Escape') {
        e.preventDefault();
        exitTable(view, dom, 'below');
      } else if (e.key === 'ArrowUp' && !e.shiftKey) {
        e.preventDefault();
        if (row > 0) go(row - 1, col);
        else exitTable(view, dom, 'above');
      } else if (e.key === 'ArrowDown' && !e.shiftKey) {
        e.preventDefault();
        if (row < rows - 1) go(row + 1, col);
        else exitTable(view, dom, 'below');
      } else if (mod && !e.altKey && (e.key === 'z' || e.key === 'Z' || e.key === 'y')) {
        // The note's own history, not the cell's.
        e.preventDefault();
        const range = rangeOf(view, dom);
        if (range) pendingFocus = { from: range.from, row, col };
        if (e.key === 'y' || e.shiftKey) redo(view);
        else undo(view);
      }
    });
  }
}

/** Every table node's range, extended to whole lines (block widgets must be). */
function buildTables(state: EditorState): DecorationSet {
  const editable = state.facet(EditorView.editable) && !state.readOnly;
  const found: Range<Decoration>[] = [];
  syntaxTree(state).iterate({
    enter: (node) => {
      if (node.name !== 'Table') return;
      const from = state.doc.lineAt(node.from).from;
      const to = state.doc.lineAt(node.to).to;
      const source = state.sliceDoc(from, to);
      if (!parseTable(source)) return false;
      found.push(
        Decoration.replace({ widget: new TableWidget(source, editable), block: true }).range(
          from,
          to
        )
      );
      return false;
    },
  });
  const builder = new RangeSetBuilder<Decoration>();
  for (const r of found) builder.add(r.from, r.to, r.value);
  return builder.finish();
}

export const tableField = StateField.define<DecorationSet>({
  create: buildTables,
  update(value, tr) {
    if (
      tr.docChanged ||
      syntaxTree(tr.state) !== syntaxTree(tr.startState) ||
      tr.startState.facet(EditorView.editable) !== tr.state.facet(EditorView.editable)
    ) {
      return buildTables(tr.state);
    }
    return value;
  },
  provide: (f) => [
    EditorView.decorations.from(f),
    // The caret steps over a table rather than into its hidden markdown.
    EditorView.atomicRanges.of((view) => view.state.field(f)),
  ],
});

/** Insert a new `rows` × `cols` table (rows counts the header) at the caret's
    line, with blank lines around it, and put the caret in its first cell. */
export function insertTableAt(view: EditorView, rows: number, cols: number) {
  const { state } = view;
  const line = state.doc.lineAt(state.selection.main.head);
  const markdown = serializeTable(newTable(rows, cols));
  const empty = line.text.trim() === '';
  const from = empty ? line.from : line.to;
  const before = empty
    ? line.number > 1 && state.doc.line(line.number - 1).text.trim() !== ''
      ? '\n'
      : ''
    : '\n\n';
  const nextLine = line.number < state.doc.lines ? state.doc.line(line.number + 1) : null;
  const after = nextLine && nextLine.text.trim() !== '' ? '\n\n' : '\n';
  const to = empty ? line.to : line.to;
  const tableFrom = from + before.length;
  pendingFocus = { from: tableFrom, row: 0, col: 0, selectAll: true };
  view.dispatch({
    changes: { from, to, insert: before + markdown + after },
    selection: { anchor: tableFrom + markdown.length + 1 },
    userEvent: 'input.table',
    scrollIntoView: true,
  });
}

/**
 * Text typed right up against a table would join it: a GFM table runs on to
 * the next blank line (a line typed just below becomes a row) and a line just
 * above swallows the header. The padding that keeps typed `text` at `pos` a
 * paragraph of its own: blank lines added before and/or after it.
 */
export function tableSeparation(
  doc: Text,
  tables: { from: number; to: number }[],
  pos: number,
  text: string
): { before: string; after: string } {
  let before = '';
  let after = '';
  if (text.trim() === '') return { before, after };
  const line = doc.lineAt(pos);
  const blankLine = line.text.trim() === '';
  for (const t of tables) {
    if (pos === t.to) {
      // At the end of the last row.
      const lead = text.match(/^\n*/)![0].length;
      before = '\n'.repeat(Math.max(0, 2 - lead));
    } else if (pos === t.from) {
      // At the start of the header.
      const trail = text.match(/\n*$/)![0].length;
      after = '\n'.repeat(Math.max(0, 2 - trail));
    } else if (blankLine && line.from === t.to + 1 && !text.startsWith('\n')) {
      // On the empty line directly below.
      before = '\n';
    } else if (blankLine && line.to === t.from - 1 && !text.endsWith('\n')) {
      // On the empty line directly above.
      after = '\n';
    }
  }
  return { before, after };
}

/** Applies `tableSeparation` to what the user types or pastes. */
const keepTextOutOfTables = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || !tr.isUserEvent('input') || tr.isUserEvent('input.table')) return tr;
  const tables: { from: number; to: number }[] = [];
  tr.startState.field(tableField).between(0, tr.startState.doc.length, (from, to) => {
    tables.push({ from, to });
  });
  if (tables.length === 0) return tr;
  const extra: { from: number; insert: string }[] = [];
  let caret: number | null = null;
  tr.changes.iterChanges((fromA, _toA, fromB, toB, inserted) => {
    const { before, after } = tableSeparation(
      tr.startState.doc,
      tables,
      fromA,
      inserted.toString()
    );
    if (!before && !after) return;
    if (before) extra.push({ from: fromB, insert: before });
    if (after) extra.push({ from: toB, insert: after });
    // Positions below are in the document after `tr`; the caret ends up after
    // the typed text, past any padding put in front of it.
    caret = toB + before.length;
  });
  if (extra.length === 0) return tr;
  return [
    tr,
    {
      changes: extra,
      sequential: true,
      ...(caret !== null && tr.changes.length > 0 ? { selection: { anchor: caret } } : {}),
    },
  ];
});

/** A click in the empty space below a note that ends with a table starts a
    new paragraph under the table. (CodeMirror would otherwise put the caret
    at the table's start, and the typing would land above it.) */
const clickBelowLastTable = EditorView.domEventHandlers({
  mousedown(event, view) {
    if (event.button !== 0 || !view.state.facet(EditorView.editable)) return false;
    const { doc } = view.state;
    const last = view.lineBlockAt(doc.length);
    if (event.clientY <= view.documentTop + last.bottom) return false;
    let table: { from: number; to: number } | null = null;
    view.state.field(tableField).between(last.from, last.to, (from, to) => {
      if (to === doc.length) table = { from, to };
    });
    if (!table) return false;
    const { from, to } = table;
    event.preventDefault();
    const plan = exitEdit(doc, from, to, 'below');
    view.dispatch({
      changes: plan.insert ? { from: plan.insert.at, insert: plan.insert.text } : undefined,
      selection: { anchor: plan.anchor },
      scrollIntoView: true,
    });
    view.focus();
    return true;
  },
});

export const tableEditing = [tableField, keepTextOutOfTables, clickBelowLastTable];
