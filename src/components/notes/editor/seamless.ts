// The editor behaving like a word processor over its hidden markdown: the
// cursor moves and deletes in visible characters, never stopping inside
// markup the reader cannot see, and the document's structure (headings,
// quotes, lists, bold runs, links) stays whole through every edit.
//
// What is hidden comes from the live preview (`hiddenRanges`); the structure
// from the markdown syntax tree. Pure rules live in `@/lib/markdown`.

import {
  EditorSelection,
  EditorState,
  Prec,
  Transaction,
  findClusterBreak,
  type Extension,
  type TransactionSpec,
} from '@codemirror/state';
import { EditorView, keymap } from '@codemirror/view';
import { ensureSyntaxTree, syntaxTree } from '@codemirror/language';
import { blockPrefixEnd } from '@/lib/markdown';
import { hiddenRanges } from './livePreview';

type Range = { from: number; to: number };
type SyntaxNode = ReturnType<ReturnType<typeof syntaxTree>['resolveInner']>;

// ------------------------------------------------------------ hidden text

/** Whether a hidden range is a line's block markup (heading `# `, quote `> `,
    list marker) rather than inline markup (`**`, a link's `](url)`). */
function isBlockPrefix(state: EditorState, r: Range): boolean {
  const line = state.doc.lineAt(r.from);
  const end = line.from + blockPrefixEnd(line.text);
  return end > line.from && r.to <= end;
}

/** The hidden range the cursor at `pos` would cross moving forward (one that
    starts at or contains `pos`) or backward (ends at or contains it). */
function hiddenAcross(view: EditorView, pos: number, forward: boolean): Range | null {
  const ranges = hiddenRanges(view, Math.max(0, pos - 1), pos + 1);
  return (
    ranges.find((r) => (forward ? r.from <= pos && pos < r.to : r.from < pos && pos <= r.to)) ??
    null
  );
}

/** Past any hidden text next to `pos` in a direction (inline only, or block
    prefixes too). */
function skipHidden(view: EditorView, pos: number, forward: boolean, blocks: boolean): number {
  let p = pos;
  for (let guard = 0; guard < 20; guard++) {
    const r = hiddenAcross(view, p, forward);
    if (!r || (!blocks && isBlockPrefix(view.state, r))) break;
    p = forward ? r.to : r.from;
  }
  return p;
}

/** One visible character from `pos`: hidden text is crossed in the same step,
    and the cursor stops before any hidden text that follows (so typing at the
    end of a bold word goes on in bold). */
export function stepVisible(view: EditorView, pos: number, forward: boolean): number {
  const doc = view.state.doc;
  let p = skipHidden(view, pos, forward, true);
  if (forward ? p >= doc.length : p <= 0) return p;
  const line = doc.lineAt(p);
  if (forward) {
    p = p === line.to ? p + 1 : line.from + findClusterBreak(line.text, p - line.from, true);
  } else {
    p = p === line.from ? p - 1 : line.from + findClusterBreak(line.text, p - line.from, false);
  }
  return p;
}

function arrow(forward: boolean, extend: boolean) {
  return (view: EditorView): boolean => {
    const sel = view.state.selection.main;
    let head: number;
    if (!extend && !sel.empty) head = forward ? sel.to : sel.from;
    else head = stepVisible(view, sel.head, forward);
    view.dispatch({
      selection: extend ? EditorSelection.range(sel.anchor, head) : EditorSelection.cursor(head),
      scrollIntoView: true,
      userEvent: 'select',
    });
    return true;
  };
}

// --------------------------------------------------- structure-aware keys

/** Backspace/Delete (and their word forms) next to hidden inline markup:
    first move past it, then let the normal command delete the visible
    character beyond. */
function skipThenDelete(forward: boolean) {
  return (view: EditorView): boolean => {
    const sel = view.state.selection.main;
    if (!sel.empty) return false;
    const p = skipHidden(view, sel.head, forward, false);
    const line = view.state.doc.lineAt(sel.head);
    if (!forward && p === line.from && p !== sel.head && line.number > 1) {
      // The start of an indented continuation line (its indent is hidden):
      // join it to the line above without bringing the indent along.
      const above = view.state.doc.line(line.number - 1);
      view.dispatch({
        changes: { from: above.to, to: sel.head },
        selection: EditorSelection.cursor(above.to),
        userEvent: 'delete.backward',
      });
      return true;
    }
    if (p !== sel.head) view.dispatch({ selection: EditorSelection.cursor(p) });
    return false;
  };
}

function prefixEndOf(state: EditorState, lineNo: number): number {
  const line = state.doc.line(lineNo);
  return line.from + blockPrefixEnd(line.text);
}

const HEADING = /^#{1,6}[ \t]+/;

/** Backspace at the start of a heading's text drops the heading (the line
    stays, as body text), as it would a list's bullet. */
function backspaceHeading(view: EditorView): boolean {
  const sel = view.state.selection.main;
  if (!sel.empty) return false;
  const line = view.state.doc.lineAt(sel.head);
  const m = HEADING.exec(line.text);
  if (!m || sel.head !== line.from + m[0].length) return false;
  view.dispatch({
    changes: { from: line.from, to: line.from + m[0].length },
    selection: EditorSelection.cursor(line.from),
    userEvent: 'delete.backward',
  });
  return true;
}

/** Delete at the end of a line joins the next one — taking its heading, quote
    or bullet markup off rather than gluing `# ` into this line's text. */
function deleteJoin(view: EditorView): boolean {
  const sel = view.state.selection.main;
  if (!sel.empty) return false;
  const p = skipHidden(view, sel.head, true, false);
  const line = view.state.doc.lineAt(p);
  if (p !== line.to || line.number >= view.state.doc.lines) return false;
  const next = view.state.doc.line(line.number + 1);
  const end = prefixEndOf(view.state, next.number);
  if (end === next.from) return false;
  view.dispatch({
    changes: { from: line.to, to: end },
    selection: EditorSelection.cursor(line.to),
    userEvent: 'delete.forward',
  });
  return true;
}

/** Enter in a heading: at the start of its text the empty line goes above
    (the heading moves down whole); in the middle both halves stay headings. */
function enterHeading(view: EditorView): boolean {
  const sel = view.state.selection.main;
  if (!sel.empty) return false;
  const line = view.state.doc.lineAt(sel.head);
  const m = HEADING.exec(line.text);
  if (!m) return false;
  const start = line.from + m[0].length;
  if (sel.head === start && line.to > start) {
    view.dispatch({
      changes: { from: line.from, insert: '\n' },
      selection: EditorSelection.cursor(start + 1),
      scrollIntoView: true,
      userEvent: 'input',
    });
    return true;
  }
  if (sel.head > start && sel.head < line.to) {
    const insert = '\n' + m[0];
    // The second half starts at its first word (no space after the `# `).
    const rest = line.text.slice(sel.head - line.from);
    const spaces = rest.length - rest.trimStart().length;
    view.dispatch({
      changes: { from: sel.head, to: sel.head + spaces, insert },
      selection: EditorSelection.cursor(sel.head + insert.length),
      scrollIntoView: true,
      userEvent: 'input',
    });
    return true;
  }
  return false;
}

/** Enter on an empty quote line, or on an empty top-level list item, leaves
    the quote or list. The line becomes blank and the typing goes on below it:
    in markdown a line right after a quote or list would be read as part of
    it ("lazy continuation") and take its indent and styling. */
function enterLeaveBlock(view: EditorView): boolean {
  const sel = view.state.selection.main;
  if (!sel.empty) return false;
  const line = view.state.doc.lineAt(sel.head);
  const quote = /^>[ \t]?$/.test(line.text);
  const item = /^([-*+]|\d{1,9}[.)])[ \t]*$/.test(line.text);
  if ((!quote && !item) || sel.head !== line.to) return false;
  // Only at the end of the block: an empty item between items is left to
  // the markdown commands.
  if (line.number < view.state.doc.lines) {
    const next = view.state.doc.line(line.number + 1).text;
    if (next.trim() !== '') return false;
  }
  // The marker goes and the typing continues on this line, no blank line in
  // between: markdown will count what is typed here as "lazily" part of the
  // list or quote, but it is shown — and Enter treats it — as the ordinary
  // paragraph it is (`livePreview`, `enterOnLazyLine`), and the Word export
  // reads it line by line as one.
  view.dispatch({
    changes: { from: line.from, to: line.to, insert: '' },
    selection: EditorSelection.cursor(line.from),
    scrollIntoView: true,
    userEvent: 'input',
  });
  return true;
}

/** Whether a line is a "lazy" one: inside a list item or quote by markdown's
    reading, but written flush-left with no marker — the paragraph after the
    list or quote, to the reader. */
export function isLazyLine(state: EditorState, lineNo: number): boolean {
  const line = state.doc.line(lineNo);
  if (line.text.trim() === '' || /^\s{0,3}>/.test(line.text) || LIST_LINE.test(line.text)) {
    return false;
  }
  ensureSyntaxTree(state, line.to, 100);
  const indent = line.text.length - line.text.trimStart().length;
  for (let n: SyntaxNode | null = syntaxTree(state).resolveInner(line.to, -1); n; n = n.parent) {
    if (n.name === 'Blockquote') return true;
    if (n.name === 'ListItem') {
      const mark = n.firstChild;
      if (!mark || mark.name !== 'ListMark') return false;
      const markLine = state.doc.lineAt(mark.from);
      if (markLine.number === lineNo) return false;
      const textColumn = mark.to - markLine.from + 1;
      return indent < textColumn;
    }
  }
  return false;
}

/** Enter on a lazy line (the paragraph after a list or quote) is a plain new
    line — never a new bullet or `>`, which markdown's own Enter would add. */
function enterOnLazyLine(view: EditorView): boolean {
  const sel = view.state.selection.main;
  if (!sel.empty) return false;
  const line = view.state.doc.lineAt(sel.head);
  if (!isLazyLine(view.state, line.number)) return false;
  view.dispatch(view.state.replaceSelection('\n'), { scrollIntoView: true, userEvent: 'input' });
  return true;
}

const LIST_LINE = /^(\s*)([-*+]|\d{1,9}[.)])([ \t]+|$)/;

/** A list item's indentation and where its text starts (its content column). */
function itemShape(text: string): { indent: number; content: number } | null {
  const m = LIST_LINE.exec(text);
  return m ? { indent: m[1].length, content: m[0].length } : null;
}

/** Indent (nest) or outdent the list items in the selection. Nesting lines
    an item up under the text of the item above (3 spaces under `1. `, 2
    under `- `), as markdown needs; outdenting goes back to the parent's
    level, and from the top level out of the list altogether (the bullet
    goes, the text stays). False when no selected line is a list item. */
export function shiftListItems(view: EditorView, more: boolean): boolean {
  const { state } = view;
  const sel = state.selection.main;
  const first = state.doc.lineAt(sel.from).number;
  const last = state.doc.lineAt(sel.to).number;
  const changes: { from: number; to: number; insert: string }[] = [];
  for (let n = first; n <= last; n++) {
    const line = state.doc.line(n);
    const shape = itemShape(line.text);
    if (!shape) continue;
    // The nearest item above at a smaller indent (the parent), or the
    // nearest at the same indent (the previous sibling).
    let parent: { indent: number; content: number } | null = null;
    let sibling: { indent: number; content: number } | null = null;
    for (let k = n - 1; k >= 1; k--) {
      const above = itemShape(state.doc.line(k).text);
      if (!above) {
        if (state.doc.line(k).text.trim() === '') break;
        continue;
      }
      if (above.indent === shape.indent && !sibling) sibling = above;
      if (above.indent < shape.indent) {
        parent = above;
        break;
      }
    }
    if (more) {
      if (!sibling) continue; // nothing above to nest under
      changes.push({
        from: line.from,
        to: line.from + shape.indent,
        insert: ' '.repeat(sibling.content),
      });
    } else if (shape.indent > 0) {
      changes.push({
        from: line.from,
        to: line.from + shape.indent,
        insert: ' '.repeat(parent ? parent.indent : 0),
      });
    } else {
      // Top level: out of the list.
      changes.push({ from: line.from, to: line.from + shape.content, insert: '' });
    }
  }
  if (changes.length === 0)
    return first === last ? itemShape(state.doc.line(first).text) !== null : false;
  view.dispatch({ changes, scrollIntoView: true, userEvent: 'input.indent' });
  return true;
}

/** Tab outside a list puts in a wide space, as a word processor's tab
    would: markdown indentation (spaces at a line's start) would make an
    indented code block of the paragraph. In a list, Tab still nests the
    item. */
function tabOutsideLists(view: EditorView): boolean {
  const sel = view.state.selection.main;
  const line = view.state.doc.lineAt(sel.from);
  if (view.state.doc.lineAt(sel.to).number !== line.number) return false;
  if (/^\s*([-*+]|\d{1,9}[.)])([ \t]|$)/.test(line.text)) return false;
  view.dispatch(view.state.replaceSelection(' '));
  return true;
}

// ------------------------------------------------ keeping markup whole

const INLINE_NODES = new Set(['StrongEmphasis', 'Emphasis', 'Strikethrough', 'InlineCode', 'Link']);

/** An inline run's opening and closing markup, from its children. */
function runMarks(node: SyntaxNode): { open: Range; close: Range } | null {
  const marks: SyntaxNode[] = [];
  for (let c = node.firstChild; c; c = c.nextSibling) {
    if (/Mark$/.test(c.name)) marks.push(c);
  }
  if (marks.length < 2) return null;
  const open = { from: node.from, to: marks[0].to };
  // A link's close is everything from `]` on: `](target "title")`.
  const close =
    node.name === 'Link'
      ? { from: marks[1].from, to: node.to }
      : { from: marks[marks.length - 1].from, to: node.to };
  return open.to <= close.from ? { open, close } : null;
}

function subtract(ranges: Range[], cut: Range): Range[] {
  const out: Range[] = [];
  for (const r of ranges) {
    if (cut.to <= r.from || cut.from >= r.to) {
      out.push(r);
      continue;
    }
    if (r.from < cut.from) out.push({ from: r.from, to: cut.from });
    if (r.to > cut.to) out.push({ from: cut.to, to: r.to });
  }
  return out;
}

/** The deletion that keeps inline markup whole: deleting all of a run's text
    takes its markers too (no `****` left behind); deleting part of it never
    takes a marker (no stray `*`). Pure over a state, for tests. */
export function wholeMarkupDeletion(state: EditorState, deleted: Range[]): Range[] {
  ensureSyntaxTree(state, state.doc.length, 200);
  let ranges = deleted.map((r) => ({ ...r }));
  const runs: SyntaxNode[] = [];
  const lo = Math.min(...deleted.map((r) => r.from));
  const hi = Math.max(...deleted.map((r) => r.to));
  syntaxTree(state).iterate({
    from: Math.max(0, lo - 1),
    to: Math.min(state.doc.length, hi + 1),
    enter: (n) => {
      if (INLINE_NODES.has(n.name)) runs.push(n.node);
    },
  });
  for (const run of runs) {
    const marks = runMarks(run);
    if (!marks) continue;
    const text = { from: marks.open.to, to: marks.close.from };
    const coversText = ranges.some((r) => r.from <= text.from && r.to >= text.to);
    const touchesMarks = ranges.some(
      (r) =>
        (r.from < marks.open.to && r.to > marks.open.from) ||
        (r.from < marks.close.to && r.to > marks.close.from)
    );
    if (coversText && text.to > text.from) {
      ranges.push({ from: run.from, to: run.to });
    } else if (touchesMarks) {
      ranges = subtract(subtract(ranges, marks.open), marks.close);
    }
  }
  // Merge overlaps, drop empties.
  ranges.sort((a, b) => a.from - b.from);
  const merged: Range[] = [];
  for (const r of ranges) {
    if (r.to <= r.from) continue;
    const last = merged[merged.length - 1];
    if (last && r.from <= last.to) last.to = Math.max(last.to, r.to);
    else merged.push({ ...r });
  }
  return merged;
}

const keepMarkupWhole = EditorState.transactionFilter.of(
  (tr): TransactionSpec | readonly TransactionSpec[] => {
    if (!tr.docChanged || !tr.isUserEvent('delete')) return tr;
    const deleted: Range[] = [];
    let pureDelete = true;
    tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
      if (inserted.length > 0) pureDelete = false;
      if (toA > fromA) deleted.push({ from: fromA, to: toA });
    });
    if (!pureDelete || deleted.length === 0) return tr;
    const fixed = wholeMarkupDeletion(tr.startState, deleted);
    const same =
      fixed.length === deleted.length &&
      fixed.every((r, i) => r.from === deleted[i].from && r.to === deleted[i].to);
    if (same) return tr;
    if (fixed.length === 0) {
      // Only markup was in reach: delete nothing.
      return { selection: tr.startState.selection };
    }
    const changes = tr.startState.changes(fixed);
    const head = tr.startState.selection.main.head;
    return {
      changes,
      selection: EditorSelection.cursor(changes.mapPos(head, -1)),
      scrollIntoView: true,
      userEvent: tr.annotation(Transaction.userEvent),
    };
  }
);

// ------------------------------------------- typing at hidden block markup

/** Typing with the cursor before a line's hidden `# ` / `> ` / bullet (where a
    click or Up/Down can leave it) goes after the markup, into the text. */
const typeAfterPrefix = EditorView.inputHandler.of((view, from, to, text) => {
  if (from !== to || text.includes('\n')) return false;
  const line = view.state.doc.lineAt(from);
  if (from !== line.from) return false;
  const end = line.from + blockPrefixEnd(line.text);
  if (end === line.from || !hiddenAcross(view, from, true)) return false;
  view.dispatch({
    changes: { from: end, insert: text },
    selection: EditorSelection.cursor(end + text.length),
    userEvent: 'input.type',
  });
  return true;
});

/** `*`, `_` or `~` typed between letters or digits never formats (2*3*4 stays
    2*3*4): when the character would close a run that opened inside a word,
    it is written literal. */
const literalIntraword = EditorView.inputHandler.of((view, from, to, text) => {
  if (from !== to || !/^[*_~]$/.test(text)) return false;
  const next = view.state.update({ changes: { from, insert: text } }).state;
  ensureSyntaxTree(next, Math.min(next.doc.length, from + 2), 50);
  let closes = false;
  for (let n: SyntaxNode | null = syntaxTree(next).resolveInner(from + 1, -1); n; n = n.parent) {
    if (INLINE_NODES.has(n.name) && n.name !== 'Link' && n.name !== 'InlineCode') {
      const before = n.from > 0 ? next.doc.sliceString(n.from - 1, n.from) : '';
      if (n.to >= from + 1 && /[\p{L}\p{N}]/u.test(before)) closes = true;
      break;
    }
  }
  if (!closes) return false;
  view.dispatch({
    changes: { from, insert: '\\' + text },
    selection: EditorSelection.cursor(from + 2),
    userEvent: 'input.type',
  });
  return true;
});

// ----------------------------------------------- the cursor never hides

/** A click, Up/Down or a word move can leave the cursor inside hidden markup
    (between the two `*` of a `**`): it is moved to the edge it came toward. */
const snapOutOfHidden = EditorView.updateListener.of((update) => {
  if (!update.selectionSet || update.docChanged) return;
  const view = update.view;
  const sel = view.state.selection.main;
  if (!sel.empty) return;
  const r = hiddenRanges(view, sel.head, sel.head).find(
    (x) => x.from < sel.head && sel.head < x.to
  );
  if (!r) return;
  const prev = update.startState.selection.main.head;
  const target = prev <= r.from ? r.to : r.from;
  queueMicrotask(() => {
    if (view.state.selection.main.head === sel.head) {
      view.dispatch({ selection: EditorSelection.cursor(target), userEvent: 'select' });
    }
  });
});

export const seamlessEditing: Extension = [
  keepMarkupWhole,
  typeAfterPrefix,
  literalIntraword,
  snapOutOfHidden,
  Prec.highest(
    keymap.of([
      { key: 'ArrowRight', run: arrow(true, false), shift: arrow(true, true) },
      { key: 'ArrowLeft', run: arrow(false, false), shift: arrow(false, true) },
      { key: 'Enter', run: (v) => enterLeaveBlock(v) || enterOnLazyLine(v) || enterHeading(v) },
      // Lists nest and un-nest with Tab / Shift+Tab, Ctrl+] / Ctrl+[ and
      // Ctrl+} / Ctrl+{ (the last as in other editors).
      { key: 'Tab', run: (v) => shiftListItems(v, true) || tabOutsideLists(v) },
      { key: 'Shift-Tab', run: (v) => shiftListItems(v, false) },
      { key: 'Mod-]', run: (v) => shiftListItems(v, true) },
      { key: 'Mod-[', run: (v) => shiftListItems(v, false) },
      { key: 'Mod-}', run: (v) => shiftListItems(v, true) },
      { key: 'Mod-{', run: (v) => shiftListItems(v, false) },
      { key: 'Backspace', run: (v) => backspaceHeading(v) || skipThenDelete(false)(v) },
      { key: 'Mod-Backspace', run: skipThenDelete(false) },
      { key: 'Delete', run: (v) => deleteJoin(v) || skipThenDelete(true)(v) },
      { key: 'Mod-Delete', run: skipThenDelete(true) },
    ])
  ),
];
