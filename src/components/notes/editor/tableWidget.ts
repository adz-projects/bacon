import { undo, redo } from '@codemirror/commands';
import { registerContextMenu, type MenuEntry, type Provider } from '@/lib/contextMenu';
import { syntaxTree } from '@codemirror/language';
import {
  EditorState,
  Facet,
  RangeSetBuilder,
  StateField,
  type Range,
  type Text,
} from '@codemirror/state';
import { Decoration, EditorView, WidgetType, type DecorationSet } from '@codemirror/view';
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
  type TableModel,
} from '@/lib/table';
import { normalizeHref } from '@/lib/linkify';
import { BACON_MIME, htmlHasFormatting, htmlToInlineMarkdown } from '@/lib/clipboardText';
import { resolveBindings, type HotkeyId } from '@/lib/hotkeys';
import { blockPrefixEnd, type InlineMark } from '@/lib/markdown';
import { expectPlainPaste, isPlainPasteKey, takePlainPaste } from '@/lib/pastePlain';
import {
  BOLD,
  CODE,
  ITALIC,
  STRIKE,
  charOf,
  readRuns,
  runsToMarkdown,
  visibleOf,
  withFormat,
  type RunChar,
} from '@/lib/runs';
import { matchesShortcut, parseShortcut } from '@/lib/shortcut';
import { CELL_TYPING } from './wholeRuns';
import {
  cellHtml,
  cellSelection,
  charsHtml,
  charsMarkdown,
  readCell,
  selectInCell,
  settleTyping,
} from './tableCell';
import { ipc } from '@/lib/ipc';
import { isAndroid } from '@/lib/platform';
import { useConfigStore } from '@/stores/configStore';

/**
 * Markdown tables shown as tables. Each GFM table in the note is replaced by
 * a grid whose cells are edited in place; every edit is written straight back
 * to the note's markdown (one undoable change), so the stored text is always a
 * plain pipe table. A cell shows its text formatted, while it is edited too
 * (`tableCell.ts`). Tab /
 * Shift+Tab move between cells and Tab past the last cell adds a row; Enter
 * moves down; arrows leave a cell at its edges; the bar above the table adds
 * and removes rows and columns and sets a column's alignment. Read-only views
 * get the same table without editing.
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

/** Whether the caret sits at the start (or end) of a cell's text with no
    selection: the point where a left/right arrow leaves the cell. */
function atCellEdge(cell: HTMLElement, start: boolean): boolean {
  const sel = cellSelection(cell);
  if (!sel || sel.from !== sel.to) return false;
  return sel.from === (start ? 0 : readCell(cell).length);
}

/** Links in cells open as in the note: Ctrl/Cmd+click while editing, a plain
    click in a read-only table. */
function cellLinkClick(e: MouseEvent, canEdit: boolean): void {
  const a = (e.target as HTMLElement).closest?.('a');
  const href = a?.getAttribute('href');
  if (!href || !/^(https?:|mailto:)/i.test(href)) return;
  if (canEdit && !(e.ctrlKey || e.metaKey)) return;
  e.preventDefault();
  void ipc.openLink(href).catch(() => {});
}

function focusCell(cell: HTMLElement, where: 'start' | 'end' | 'all' = 'end') {
  cell.focus();
  const sel = window.getSelection();
  if (!sel) return;
  const range = document.createRange();
  range.selectNodeContents(cell);
  if (where !== 'all') range.collapse(where === 'start');
  sel.removeAllRanges();
  sel.addRange(range);
}

/** The table whose line span holds `pos` (either edge counts), if any. */
export function tableRangeAt(state: EditorState, pos: number): { from: number; to: number } | null {
  const field = state.field(tableField, false);
  if (!field) return null;
  let found: { from: number; to: number } | null = null;
  field.between(pos, pos, (from, to) => {
    if (from <= pos && pos <= to) found = { from, to };
  });
  return found;
}

/** The widget DOM of the table that starts at `from`. */
function tableWidgetAt(view: EditorView, from: number): HTMLElement | null {
  const doms = view.contentDOM.querySelectorAll<HTMLElement>('.cm-table-widget');
  for (const dom of doms) {
    try {
      if (view.posAtDOM(dom) === from) return dom;
    } catch {
      // A widget the view cannot map to a position: not this one.
    }
  }
  return null;
}

/** Put the caret into the table starting at `from` — its first cell (Delete
    at the line above) or its last (Backspace at the line below) — rather than
    joining a line into its first or last row. */
export function enterTable(view: EditorView, from: number, edge: 'first' | 'last'): boolean {
  const range = tableRangeAt(view.state, from);
  if (!range) return false;
  const model = parseTable(view.state.sliceDoc(range.from, range.to));
  const dom = tableWidgetAt(view, range.from);
  if (!model || !dom) return false;
  const row = edge === 'first' ? 0 : model.rows.length - 1;
  const col = edge === 'first' ? 0 : model.aligns.length - 1;
  const cell = cellAt(dom, row, col);
  if (!cell) return false;
  focusCell(cell, edge === 'first' ? 'start' : 'end');
  return true;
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
    if (cell) focusCell(cell, selectAll ? 'all' : 'end');
  });
}

/** Write a changed table back to the note. */
function commit(
  view: EditorView,
  dom: HTMLElement,
  model: TableModel,
  focus?: { row: number; col: number; selectAll?: boolean },
  /** (Typing is undone a stretch at a time, as in the note.) */
  userEvent = 'input.table'
) {
  const range = rangeOf(view, dom);
  if (!range) return;
  if (focus) pendingFocus = { from: range.from, ...focus };
  view.dispatch({
    changes: { from: range.from, to: range.to, insert: serializeTable(model) },
    userEvent,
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
  /** The right-click menu's wording, and where a rule goes before it. */
  menu: string;
  group: number;
  run: (t: TableModel, r: number, c: number) => [TableModel, number, number];
}[] = [
  {
    label: '+ Row above',
    menu: 'Insert row above',
    group: 0,
    title: 'Insert a row above',
    run: (t, r, c) => [insertRow(t, Math.max(1, r)), Math.max(1, r), c],
  },
  {
    label: '+ Row below',
    menu: 'Insert row below',
    group: 0,
    title: 'Insert a row below',
    run: (t, r, c) => [insertRow(t, r + 1), r + 1, c],
  },
  {
    label: '− Row',
    menu: 'Delete row',
    group: 0,
    title: 'Delete this row',
    run: (t, r, c) => [deleteRow(t, r), Math.min(r, t.rows.length - 2), c],
  },
  {
    label: '+ Column left',
    menu: 'Insert column left',
    group: 1,
    title: 'Insert a column to the left',
    run: (t, r, c) => [insertColumn(t, c), r, c],
  },
  {
    label: '+ Column right',
    menu: 'Insert column right',
    group: 1,
    title: 'Insert a column to the right',
    run: (t, r, c) => [insertColumn(t, c + 1), r, c + 1],
  },
  {
    label: '− Column',
    menu: 'Delete column',
    group: 1,
    title: 'Delete this column',
    run: (t, r, c) => [deleteColumn(t, c), r, Math.min(c, t.aligns.length - 2)],
  },
  {
    label: 'Align left',
    menu: 'Align column left',
    group: 2,
    title: 'Align this column left',
    run: (t, r, c) => [alignColumn(t, c, 'left'), r, c],
  },
  {
    label: 'Align center',
    menu: 'Align column center',
    group: 2,
    title: 'Align this column center',
    run: (t, r, c) => [alignColumn(t, c, 'center'), r, c],
  },
  {
    label: 'Align right',
    menu: 'Align column right',
    group: 2,
    title: 'Align this column right',
    run: (t, r, c) => [alignColumn(t, c, 'right'), r, c],
  },
];

/** Run a table tool on the cell the caret is in (or was right-clicked). */
function runTool(view: EditorView, dom: HTMLElement, tool: (typeof TOOLS)[number]) {
  const found = currentModel(view, dom);
  if (!found) return;
  const r = Number(dom.dataset.row ?? 1);
  const c = Number(dom.dataset.col ?? 0);
  const [next, row, col] = tool.run(found.model, r, c);
  commit(view, dom, next, { row: Math.max(0, row), col: Math.max(0, col) });
}

function deleteTable(view: EditorView, dom: HTMLElement) {
  const range = rangeOf(view, dom);
  if (!range) return;
  const end = Math.min(range.to + 1, view.state.doc.length);
  view.dispatch({
    changes: { from: range.from, to: end },
    selection: { anchor: range.from },
    userEvent: 'delete.table',
  });
  view.focus();
}

/** Right-click in a cell: the table's tools, plus the native editing items. */
function tableMenu(view: EditorView, dom: HTMLElement): Provider {
  return (ctx) => {
    const cell = ctx.target.closest<HTMLElement>('[data-row]');
    if (cell) {
      dom.dataset.row = cell.dataset.row;
      dom.dataset.col = cell.dataset.col;
    }
    const groups: MenuEntry[][] = [[], [], [], []];
    for (const tool of TOOLS) {
      groups[tool.group].push({
        kind: 'item',
        label: tool.menu,
        run: () => runTool(view, dom, tool),
      });
    }
    groups[3].push({
      kind: 'item',
      label: 'Delete table',
      danger: true,
      run: () => deleteTable(view, dom),
    });
    return { groups, clipboard: true, selectAll: false };
  };
}

// ----------------------------------------------------- formatting in cells

const CELL_MARKS: (InlineMark & HotkeyId)[] = ['bold', 'italic', 'strike', 'code'];
const MARK_BIT: Record<InlineMark, number> = {
  bold: BOLD,
  italic: ITALIC,
  strike: STRIKE,
  code: CODE,
};
/** The format of what is typed next in a cell, if it is typed at `at`. */
const typeNext = new WeakMap<HTMLElement, { at: number; fmt: number }>();

/** Opens the link dialog (the shortcut, pressed in a cell). */
export const cellLinkRequest = Facet.define<() => void, (() => void) | undefined>({
  combine: (all) => all[0],
});

function showCell(cell: HTMLElement, chars: RunChar[], from: number, to = from) {
  cell.innerHTML = charsHtml(chars);
  selectInCell(cell, from, to);
}

/** Write what a cell shows to the note. */
function commitCell(view: EditorView, dom: HTMLElement, cell: HTMLElement, chars: RunChar[]) {
  const found = currentModel(view, dom);
  if (!found) return;
  const text = charsMarkdown(chars);
  dom.dataset.typing = 'true';
  cell.dataset.raw = text;
  commit(
    view,
    dom,
    setCell(found.model, Number(cell.dataset.row), Number(cell.dataset.col), text),
    undefined,
    CELL_TYPING
  );
  dom.dataset.typing = '';
}

function replaceInCell(view: EditorView, dom: HTMLElement, cell: HTMLElement, put: RunChar[]) {
  const chars = readCell(cell);
  const sel = cellSelection(cell) ?? { from: chars.length, to: chars.length };
  const next = [...chars.slice(0, sel.from), ...put, ...chars.slice(sel.to)];
  showCell(cell, next, sel.from + put.length);
  commitCell(view, dom, cell, next);
}

function copyFromCell(e: ClipboardEvent, cell: HTMLElement): boolean {
  const sel = cellSelection(cell);
  if (!sel || sel.from === sel.to || !e.clipboardData) return false;
  const chars = readCell(cell).slice(sel.from, sel.to);
  e.clipboardData.setData(BACON_MIME, runsToMarkdown(chars));
  e.clipboardData.setData('text/plain', visibleOf(chars).replace(/\ufffc/g, ''));
  e.clipboardData.setData('text/html', charsHtml(chars));
  e.preventDefault();
  return true;
}

/** The cell with the caret in it, if the caret is in one of this note's. */
function focusedCell(view: EditorView): { dom: HTMLElement; cell: HTMLElement } | null {
  const active = document.activeElement as HTMLElement | null;
  const cell = active?.closest<HTMLElement>('[data-row][contenteditable="true"]') ?? null;
  const dom = cell?.closest<HTMLElement>('.cm-table-widget') ?? null;
  return cell && dom && view.dom.contains(dom) ? { dom, cell } : null;
}

const LETTER = /^[\p{L}\p{N}]$/u;

/** Bold, italic, strikethrough or code in the cell with the caret in it, as
    in the note: the selection, else the word around the caret, else what is
    typed next. False when the caret is not in a cell. */
export function toggleCellMark(view: EditorView, mark: InlineMark): boolean {
  const at = focusedCell(view);
  if (!at) return false;
  const { dom, cell } = at;
  const chars = readCell(cell);
  const sel = cellSelection(cell);
  if (!sel) return true;
  let { from, to } = sel;
  const letter = (i: number) => LETTER.test(chars[i]?.vis ?? '');
  if (from === to && letter(from) && letter(from - 1)) {
    while (letter(from - 1)) from -= 1;
    while (letter(to)) to += 1;
  }
  if (from === to) {
    const next = typeNext.get(cell);
    const now = next?.at === from ? next.fmt : (chars[from - 1]?.fmt ?? 0);
    typeNext.set(cell, { at: from, fmt: now ^ MARK_BIT[mark] });
    return true;
  }
  const bit = MARK_BIT[mark];
  const words = chars.slice(from, to).filter((c) => c.vis.trim() !== '');
  const on = words.some((c) => !(c.fmt & bit));
  const next = chars.map((c, i) => (i >= from && i < to ? withFormat(c, bit, on) : c));
  showCell(cell, next, sel.from, sel.to);
  commitCell(view, dom, cell, next);
  return true;
}

/** What the link dialog starts from when the caret is in a cell. */
export interface CellLink {
  text: string;
  url: string;
  existing: boolean;
  /** The table's place in the note, the cell's in the table, and the
      characters the link is on. */
  table: number;
  row: number;
  col: number;
  from: number;
  to: number;
}

export function cellLink(view: EditorView): CellLink | null {
  const at = focusedCell(view);
  const range = at && rangeOf(view, at.dom);
  const sel = at && cellSelection(at.cell);
  if (!at || !range || !sel) return null;
  const chars = readCell(at.cell);
  let { from, to } = sel;
  const link = chars[from]?.link ?? chars[from - 1]?.link ?? null;
  let url = '';
  if (link) {
    const same = (i: number) => chars[i]?.link?.close === link.close;
    if (!same(from)) from -= 1;
    to = Math.max(to, from);
    while (same(from - 1)) from -= 1;
    while (same(to)) to += 1;
    url = /^\]\(\s*<?([^\s>)]*)/.exec(link.close)?.[1] ?? '';
  }
  return {
    text: visibleOf(chars.slice(from, to)).replace(/\ufffc/g, ''),
    url,
    existing: link !== null,
    table: range.from,
    row: Number(at.cell.dataset.row),
    col: Number(at.cell.dataset.col),
    from,
    to,
  };
}

/** Set (or with no address, take off) the link the dialog was opened for. */
export function setCellLink(view: EditorView, at: CellLink, url: string | null, text: string) {
  const range = tableRangeAt(view.state, at.table);
  const model = range && parseTable(view.state.sliceDoc(range.from, range.to));
  const dom = range && tableWidgetAt(view, range.from);
  const cellText = model?.rows[at.row]?.[at.col];
  if (!model || !dom || cellText === undefined) return;
  const { chars } = readRuns(cellText);
  const href = url === null ? null : normalizeHref(url);
  const target = href?.replace(/ /g, '%20').replace(/\(/g, '%28').replace(/\)/g, '%29');
  const link = target ? { open: '[', close: `](${target})` } : null;
  const old = chars.slice(at.from, at.to);
  const label =
    text === at.text && old.length > 0
      ? old.map((c) => ({ ...c, link }))
      : [...(text.trim() || href || '')].map((ch) => charOf(ch, old[0]?.fmt ?? 0, link, true));
  const next = [...chars.slice(0, at.from), ...label, ...chars.slice(at.to)];
  commit(view, dom, setCell(model, at.row, at.col, charsMarkdown(next)), {
    row: at.row,
    col: at.col,
  });
}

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
    if (this.canEdit) {
      this.listen(view, dom);
      // The editor never sees events inside the widget (`ignoreEvent`), so
      // the table answers right-clicks itself.
      registerContextMenu(dom, tableMenu(view, dom));
    }
    dom.addEventListener('mousedown', (e) => cellLinkClick(e, this.canEdit));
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
        const allowSpell =
          isAndroid() || useConfigStore.getState().config?.spellcheck_enabled !== false;
        if (!cell) {
          cell = document.createElement(r === 0 ? 'th' : 'td');
          cell.dataset.row = String(r);
          cell.dataset.col = String(c);
          if (this.canEdit) {
            cell.setAttribute('contenteditable', 'true');
            cell.spellcheck = allowSpell;
            cell.setAttribute('role', 'textbox');
            cell.setAttribute(
              'aria-label',
              r === 0 ? `Header, column ${c + 1}` : `Row ${r}, column ${c + 1}`
            );
          }
          tr.appendChild(cell);
        } else if (this.canEdit && cell.spellcheck !== allowSpell) {
          cell.spellcheck = allowSpell;
        }
        cell.style.textAlign = model.aligns[c] ?? '';
        // The cell being typed in already shows what was typed.
        const shown = cell.dataset.raw === text;
        cell.dataset.raw = text;
        if (shown || (typing && cell === active)) return;
        const at = cell === active ? cellSelection(cell) : null;
        cell.innerHTML = cellHtml(text);
        // (An undo, say: the caret stays about where it was.)
        if (at) selectInCell(cell, Math.min(at.from, readCell(cell).length));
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
    for (const tool of TOOLS) add(tool.label, tool.title, () => runTool(view, dom, tool));
    add('Delete table', 'Delete the whole table', () => deleteTable(view, dom));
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

    dom.addEventListener('focusout', (e) => {
      const cell = cellOf(e);
      if (!cell || !cell.isConnected) return;
      // Leaving a cell: drawn afresh from the note, without whatever elements
      // the browser made while it was typed in.
      const found = currentModel(view, dom);
      const { row, col } = place(cell);
      const text = found?.model.rows[row]?.[col] ?? cell.dataset.raw ?? '';
      cell.innerHTML = cellHtml(text);
      cell.dataset.raw = text;
    });

    dom.addEventListener('input', (e) => {
      const cell = cellOf(e);
      if (!cell) return;
      const { inputType, data } = e as InputEvent;
      const chars = readCell(cell);
      const at = cellSelection(cell);
      const typing = inputType === 'insertText' && data && at ? data : null;
      let now = chars;
      let caret = at?.to ?? 0;
      if (typing) {
        // The first of what is typed takes the format chosen for it.
        const next = typeNext.get(cell);
        const start = caret - [...typing].length;
        if (next && next.at === start) {
          now = chars.map((c, i) =>
            i >= start && i < caret ? { ...c, fmt: next.fmt, link: null } : c
          );
        }
        typeNext.delete(cell);
        const settled = settleTyping(now, caret, typing);
        if (settled) ({ chars: now, caret } = settled);
        if (now !== chars) showCell(cell, now, caret);
        if (settled && settled.after !== null)
          typeNext.set(cell, { at: caret, fmt: settled.after });
      }
      commitCell(view, dom, cell, now);
    });

    // A paste keeps its formatting: Bacon's own first, then HTML that carries
    // formatting, then plain text (markdown source copied from elsewhere keeps
    // its markers' meaning) — all on one line.
    dom.addEventListener('paste', (e) => {
      const cell = cellOf(e);
      if (!cell) return;
      e.preventDefault();
      const data = e.clipboardData;
      const plain = data?.getData('text/plain') ?? '';
      const oneLine = (s: string) => s.replace(/\s*\r?\n\s*/g, ' ').trim();
      let chars: RunChar[];
      if (takePlainPaste()) {
        chars = [...oneLine(plain)].map((ch) => charOf(ch, 0, null, true));
      } else {
        const own = data?.getData(BACON_MIME) ?? '';
        const html = own ? '' : (data?.getData('text/html') ?? '');
        const text =
          html && htmlHasFormatting(html)
            ? htmlToInlineMarkdown(html)
            : (own || plain)
                .split(/\r?\n/)
                .map((l) => l.slice(blockPrefixEnd(l)))
                .join('\n');
        // (Spaces at the ends count: a word pasted with the space after it.)
        chars = readRuns(text.replace(/\s*\n\s*/g, ' ')).chars;
      }
      if (chars.length > 0) replaceInCell(view, dom, cell, chars);
    });

    // Typing over a selection takes the format of what it replaces.
    dom.addEventListener('beforeinput', (e) => {
      const cell = cellOf(e);
      if (!cell || e.inputType !== 'insertText') return;
      const sel = cellSelection(cell);
      if (!sel || sel.from === sel.to) return;
      typeNext.set(cell, { at: sel.from, fmt: readCell(cell)[sel.from]?.fmt ?? 0 });
    });
    dom.addEventListener('copy', (e) => {
      const cell = cellOf(e);
      if (cell) copyFromCell(e, cell);
    });
    dom.addEventListener('cut', (e) => {
      const cell = cellOf(e);
      if (cell && copyFromCell(e, cell)) replaceInCell(view, dom, cell, []);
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
        if (target) focusCell(target, 'all');
      };
      const mod = e.ctrlKey || e.metaKey;
      if (isPlainPasteKey(e)) {
        expectPlainPaste();
        return;
      }
      const bindings = resolveBindings(useConfigStore.getState().config);
      const pressed = (keys: string) => {
        const shortcut = parseShortcut(keys);
        return shortcut !== null && matchesShortcut(e, shortcut);
      };
      const mark = CELL_MARKS.find((m) => pressed(bindings[m]));
      if (mark) {
        e.preventDefault();
        e.stopPropagation();
        toggleCellMark(view, mark);
        return;
      }
      if (pressed(bindings.link)) {
        e.preventDefault();
        e.stopPropagation();
        view.state.facet(cellLinkRequest)?.();
        return;
      }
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
      } else if (
        (e.key === 'ArrowLeft' || e.key === 'ArrowRight') &&
        !e.shiftKey &&
        !mod &&
        !e.altKey
      ) {
        // At the cell's edge the arrow leaves it, as in a word processor's
        // table; inside the text it moves the caret as usual.
        const left = e.key === 'ArrowLeft';
        if (atCellEdge(cell, left)) {
          e.preventDefault();
          if (left) {
            if (col > 0) go(row, col - 1);
            else if (row > 0) go(row - 1, cols - 1);
            else exitTable(view, dom, 'above');
          } else {
            if (col < cols - 1) go(row, col + 1);
            else if (row < rows - 1) go(row + 1, 0);
            else exitTable(view, dom, 'below');
          }
        }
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

/** Whether deleting `fromA`..`toA` would leave part of a line touching a
    table to run into its first or last row. */
export function tableJoin(
  doc: Text,
  tables: { from: number; to: number }[],
  fromA: number,
  toA: number
): boolean {
  for (const t of tables) {
    // The table itself going is a deliberate deletion: nothing is glued.
    if (fromA <= t.from && toA >= t.to) continue;
    // The newline above the header (or the end of the line above it).
    const above = doc.lineAt(Math.max(0, Math.min(t.from - 1, doc.length)));
    if (fromA < t.from && toA >= t.from && fromA > above.from) return true;
    // The newline below the last row (or the start of the line below it).
    const below = doc.lineAt(Math.min(doc.length, t.to + 1));
    if (fromA <= t.to && toA > t.to && toA < below.to) return true;
  }
  return false;
}

/** Applies `tableSeparation` to what the user types or pastes, and keeps a
    deletion from running a line into a table's first or last row. */
const keepTextOutOfTables = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || tr.isUserEvent('input.table') || tr.isUserEvent(CELL_TYPING)) return tr;
  const tables: { from: number; to: number }[] = [];
  tr.startState.field(tableField, false)?.between(0, tr.startState.doc.length, (from, to) => {
    tables.push({ from, to });
  });
  if (tables.length === 0) return tr;

  if (tr.isUserEvent('delete')) {
    let bad = false;
    tr.changes.iterChanges((fromA, toA) => {
      if (!bad && tableJoin(tr.startState.doc, tables, fromA, toA)) bad = true;
    });
    // A deletion that would corrupt the table is refused: the text stays whole.
    return bad ? { selection: tr.startState.selection } : tr;
  }

  if (!tr.isUserEvent('input')) return tr;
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
