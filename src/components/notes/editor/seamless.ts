// The editor behaving like a word processor over its hidden markdown: the
// cursor moves and deletes in visible characters, never stopping inside
// markup the reader cannot see, and the document's structure (headings,
// quotes, lists, bold runs, links, code) stays whole through every edit.
//
// What is hidden comes from the live preview (`hiddenRanges`); the structure
// from the markdown syntax tree. Pure rules live in `@/lib/markdown`.

import {
  CharCategory,
  EditorSelection,
  EditorState,
  Prec,
  Transaction,
  findClusterBreak,
  type Extension,
  type Text,
  type TransactionSpec,
} from '@codemirror/state';
import { EditorView, keymap } from '@codemirror/view';
import { ensureSyntaxTree, syntaxTree } from '@codemirror/language';
import { blockPrefixEnd } from '@/lib/markdown';
import { drawnTag } from '@/lib/runs';
import { decodeEntity } from '@/lib/entities';
import { hiddenRanges } from './livePreview';
import { CELL_TYPING, contentStart } from './wholeRuns';
import { enterTable, tableRangeAt } from './tableWidget';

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
  const thing = thingAt(view.state, pos, forward);
  if (thing) return forward ? thing.to : thing.from;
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
    const { state } = view;
    // Every caret moves: a selection with several ranges keeps them all.
    const ranges = state.selection.ranges.map((sel) => {
      let head: number;
      if (!extend && !sel.empty) head = forward ? sel.to : sel.from;
      else head = stepVisible(view, sel.head, forward);
      return extend ? EditorSelection.range(sel.anchor, head) : EditorSelection.cursor(head);
    });
    view.dispatch({
      selection: EditorSelection.create(ranges, state.selection.mainIndex),
      scrollIntoView: true,
      userEvent: 'select',
    });
    return true;
  };
}

/** Where a word move or word delete from `pos` ends, counting only what is
    visible: past the spaces, then to the far edge of a word (or of a stretch
    of punctuation). Null at the line's edge, which is left to the editor. */
function wordEdge(view: EditorView, pos: number, forward: boolean): number | null {
  const { state } = view;
  const line = state.doc.lineAt(pos);
  if (tableRangeAt(state, pos)) return null;
  const hidden = hiddenRanges(view, line.from, line.to);
  const seen: { from: number; to: number; text: string }[] = [];
  let h = 0;
  for (let i = 0; i < line.length;) {
    const at = line.from + i;
    while (h < hidden.length && hidden[h].to <= at) h += 1;
    if (h < hidden.length && hidden[h].from <= at) {
      const thing = hidden[h].from === at ? thingAt(state, at, true) : null;
      if (thing) seen.push({ ...thing, text: '\ufffc' });
      i = Math.min(line.length, hidden[h].to - line.from);
      continue;
    }
    const next = findClusterBreak(line.text, i, true);
    seen.push({ from: at, to: line.from + next, text: line.text.slice(i, next) });
    i = next;
  }
  const row = forward
    ? seen.filter((c) => c.from >= pos)
    : seen.filter((c) => c.to <= pos).reverse();
  if (row.length === 0) return null;
  const kind = state.charCategorizer(pos);
  let i = 0;
  while (i < row.length && kind(row[i].text) === CharCategory.Space) i += 1;
  if (i < row.length) {
    const first = kind(row[i].text);
    while (i < row.length && kind(row[i].text) === first) i += 1;
  }
  const last = row[i - 1];
  return forward ? last.to : last.from;
}

function wordMove(forward: boolean, extend: boolean) {
  return (view: EditorView): boolean => {
    const { state } = view;
    if (state.selection.ranges.length !== 1) return false;
    const sel = state.selection.main;
    const head = wordEdge(view, sel.head, forward);
    if (head === null) return false;
    view.dispatch({
      selection: extend ? EditorSelection.range(sel.anchor, head) : EditorSelection.cursor(head),
      scrollIntoView: true,
      userEvent: 'select',
    });
    return true;
  };
}

function wordDelete(forward: boolean) {
  return (view: EditorView): boolean => {
    const { state } = view;
    const sel = state.selection.main;
    if (state.selection.ranges.length !== 1 || !sel.empty) return false;
    if (ruleAt(state, state.doc.lineAt(sel.head).number)) return false;
    const end = wordEdge(view, sel.head, forward);
    if (end === null) return false;
    view.dispatch({
      changes: forward ? { from: sel.head, to: end } : { from: end, to: sel.head },
      selection: EditorSelection.cursor(Math.min(end, sel.head)),
      scrollIntoView: true,
      userEvent: forward ? 'delete.forward' : 'delete.backward',
    });
    return true;
  };
}

// ------------------------------------------------------- vertical movement

/** A line with text but nothing visible on it (a fence marker, a rule): the
    caret steps over it rather than resting where nothing is drawn. */
function hiddenOnlyLine(view: EditorView, lineNo: number): boolean {
  const line = view.state.doc.line(lineNo);
  if (line.length === 0) return false;
  // A blank line (spaces only) is somewhere to stand; an empty list item or
  // quote line shows its bullet, number or bar — the caret rests there to
  // type into it.
  if (line.text.trim() === '' || itemShape(line.text) || /^\s{0,3}>/.test(line.text)) {
    return false;
  }
  let visible = line.length;
  for (const r of hiddenRanges(view, line.from, line.to)) {
    visible -= Math.max(0, Math.min(r.to, line.to) - Math.max(r.from, line.from));
  }
  return visible === 0;
}

/** Up or down one row, keeping the column the caret had. CodeMirror's own
    movement already works in visible coordinates (hidden text has no width,
    wrapped rows are a row each, tables are stepped over); what it does not
    know is that a fence line or a rule shows nothing — those are stepped
    over here, the same way, so the caret continues in the column it had. */
function vertical(forward: boolean, extend: boolean) {
  return (view: EditorView): boolean => {
    const { state } = view;
    let changed = false;
    const ranges = state.selection.ranges.map((range) => {
      const start =
        !extend && !range.empty ? EditorSelection.cursor(forward ? range.to : range.from) : range;
      let moved = view.moveVertically(start, forward);
      if (moved.head === start.head) moved = view.moveToLineBoundary(start, forward);
      for (let guard = 0; guard < 8; guard++) {
        if (!hiddenOnlyLine(view, state.doc.lineAt(moved.head).number)) break;
        const next = view.moveVertically(moved, forward);
        if (next.head === moved.head) break;
        moved = next;
      }
      if (moved.head !== range.head || moved.anchor !== range.anchor) changed = true;
      // The moved range carries CodeMirror's goal column: pressing again keeps
      // the column through short lines, as a word processor does.
      return extend ? EditorSelection.range(range.anchor, moved.head, moved.goalColumn) : moved;
    });
    if (!changed) return false;
    view.dispatch({
      selection: EditorSelection.create(ranges, state.selection.mainIndex),
      scrollIntoView: true,
      userEvent: 'select',
    });
    return true;
  };
}

// --------------------------------------------------- structure-aware keys

/** The thing touching `pos` in a direction, if any: a footnote reference, a
    picture, a line break or a coded character (`&nbsp;`) is something in the
    text (not markup around text), so an arrow crosses it and a delete beside
    it takes it, rather than stepping over it to the character beyond. */
function thingAt(state: EditorState, pos: number, forward: boolean): Range | null {
  ensureSyntaxTree(state, Math.min(state.doc.length, pos + 1), 50);
  for (
    let n: SyntaxNode | null = syntaxTree(state).resolveInner(pos, forward ? 1 : -1);
    n;
    n = n.parent
  ) {
    if ((forward ? n.from : n.to) !== pos) continue;
    const marks = n.name === 'Link' ? n.getChildren('LinkMark') : [];
    const thing =
      n.name === 'FootnoteReference' ||
      (n.name === 'Image' && n.getChild('URL') !== null) ||
      (n.name === 'Link' &&
        n.getChild('URL') !== null &&
        marks.length >= 2 &&
        marks[0].to === marks[1].from) ||
      (n.name === 'Entity' && decodeEntity(state.sliceDoc(n.from, n.to)) !== null) ||
      (n.name === 'HTMLTag' && drawnTag(state.sliceDoc(n.from, n.to))?.kind === 'void');
    if (thing) return { from: n.from, to: n.to };
  }
  return null;
}

/** Backspace/Delete (and their word forms) next to hidden inline markup:
    first move past it, then let the normal command delete the visible
    character beyond. */
function skipThenDelete(forward: boolean) {
  return (view: EditorView): boolean => {
    const { state } = view;
    if (state.selection.ranges.some((r) => !r.empty)) return false;
    const main = state.selection.main;
    if (state.selection.ranges.length === 1) {
      const chip = thingAt(state, main.head, forward);
      if (chip) {
        view.dispatch({
          changes: chip,
          selection: EditorSelection.cursor(chip.from),
          userEvent: forward ? 'delete.forward' : 'delete.backward',
        });
        return true;
      }
    }
    const p = skipHidden(view, main.head, forward, false);
    const line = state.doc.lineAt(main.head);
    if (
      !forward &&
      state.selection.ranges.length === 1 &&
      p === line.from &&
      p !== main.head &&
      line.number > 1
    ) {
      // The start of an indented continuation line (its indent is hidden):
      // join it to the line above without bringing the indent along.
      const above = state.doc.line(line.number - 1);
      view.dispatch({
        changes: { from: above.to, to: main.head },
        selection: EditorSelection.cursor(above.to),
        userEvent: 'delete.backward',
      });
      return true;
    }
    // A caret just before hidden markup: step over it for every range, then
    // let the default command delete the visible character beyond.
    let moved = false;
    const ranges = state.selection.ranges.map((r) => {
      const at = skipHidden(view, r.head, forward, false);
      if (at !== r.head) moved = true;
      return EditorSelection.cursor(at);
    });
    if (moved) {
      view.dispatch({
        selection: EditorSelection.create(ranges, state.selection.mainIndex),
        userEvent: 'select',
      });
    }
    return false;
  };
}

function prefixEndOf(state: EditorState, lineNo: number): number {
  const line = state.doc.line(lineNo);
  return line.from + blockPrefixEnd(line.text);
}

const HEADING = /^#{1,6}[ \t]+/;
const QUOTE = /^>[ \t]?/;
const LIST_LINE = /^(\s*)([-*+]|\d{1,9}[.)])([ \t]+|$)/;

/** A list item with nothing in it: a bullet, a number or a checkbox alone. */
const EMPTY_ITEM = /^\s*(?:[-*+]|\d{1,9}[.)])(?:[ \t]+\[[ xX]\])?[ \t]*$/;

/** Where typing at a line's hidden leading markup really goes: after the
    block prefix (`# `, `- `), or after a list continuation line's hidden
    indent. `line.from` when the line starts with visible text. */
function textStartOf(view: EditorView, lineNo: number): number {
  const state = view.state;
  const line = state.doc.line(lineNo);
  const marker = line.from + blockPrefixEnd(line.text);
  if (marker > line.from) return marker;
  // A footnote definition's marker chip.
  const def = footnoteMarkAt(state, lineNo);
  if (def && def.from === line.from) return def.to;
  // A continuation line inside a list item: its indentation is hidden, but it
  // is not block markup (`blockPrefixEnd` only counts markers).
  const lead = hiddenRanges(view, line.from, line.from + 1).find((r) => r.from === line.from);
  if (lead && state.sliceDoc(line.from, lead.to).trim() === '') return lead.to;
  return line.from;
}

/** The `[^label]:` marker of the footnote definition starting on `lineNo`,
    if any. */
function footnoteMarkAt(state: EditorState, lineNo: number): Range | null {
  const line = state.doc.line(lineNo);
  ensureSyntaxTree(state, line.to, 100);
  for (let n: SyntaxNode | null = syntaxTree(state).resolveInner(line.to, -1); n; n = n.parent) {
    if (n.name === 'FootnoteDefinition') {
      if (state.doc.lineAt(n.from).number !== lineNo) return null;
      const mark = n.firstChild;
      return mark?.name === 'FootnoteMark' ? { from: mark.from, to: mark.to } : null;
    }
    if (n.name === 'Document') break;
  }
  return null;
}

/** The code fence whose marker line is `lineNo` (the opening or the closing
    ``` line, which is never shown), if any. */
function fenceAt(state: EditorState, lineNo: number): { node: SyntaxNode; open: boolean } | null {
  const line = state.doc.line(lineNo);
  ensureSyntaxTree(state, line.to, 100);
  const tree = syntaxTree(state);
  const inspect = (start: SyntaxNode | null) => {
    for (let n = start; n; n = n.parent) {
      if (n.name !== 'FencedCode') continue;
      const first = state.doc.lineAt(n.from).number;
      const close =
        n.lastChild?.name === 'CodeMark' ? state.doc.lineAt(n.lastChild.from).number : -1;
      if (lineNo === first) return { node: n, open: true };
      if (lineNo === close) return { node: n, open: false };
      return null;
    }
    return null;
  };
  return inspect(tree.resolveInner(line.from, 1)) ?? inspect(tree.resolveInner(line.to, -1));
}

/** The row of `-` or `=` under a heading written that way, on `lineNo`. */
function headingRow(state: EditorState, lineNo: number): SyntaxNode | null {
  const line = state.doc.line(lineNo);
  if (!/^\s{0,3}(-{2,}|={2,})\s*$/.test(line.text)) return null;
  ensureSyntaxTree(state, line.to, 50);
  const mark = syntaxTree(state).resolveInner(line.to, -1);
  return mark.name === 'HeaderMark' && mark.parent?.name.startsWith('Setext') ? mark : null;
}

/** Whether the line is a horizontal rule (`---`), which is drawn as a border
    with no text of its own — or a heading's row of dashes, not drawn at all. */
function ruleAt(state: EditorState, lineNo: number): boolean {
  const line = state.doc.line(lineNo);
  ensureSyntaxTree(state, line.to, 50);
  for (const start of [
    syntaxTree(state).resolveInner(line.from, 1),
    syntaxTree(state).resolveInner(line.to, -1),
  ]) {
    for (let n: SyntaxNode | null = start; n; n = n.parent) {
      if (n.name === 'HorizontalRule') return true;
      if (n.name === 'Document') break;
    }
  }
  return headingRow(state, lineNo) !== null;
}

/** With the caret on a divider, deleting takes the divider and leaves the
    line empty. */
function removeRule(view: EditorView, lineNo: number): boolean {
  if (!ruleAt(view.state, lineNo)) return false;
  const line = view.state.doc.line(lineNo);
  view.dispatch({
    changes: { from: line.from, to: line.to },
    selection: EditorSelection.cursor(line.from),
    userEvent: 'delete.backward',
  });
  return true;
}

/** Where text typed on a fence line belongs: the start of the first code line
    (opening fence) or the end of the last (closing fence). An empty block
    gains a line, so the typing never lands on a fence. */
function fenceTarget(
  view: EditorView,
  fence: { node: SyntaxNode; open: boolean },
  text: string,
  from: number
): { at: number; insert: string } {
  const { doc } = view.state;
  const openLine = doc.lineAt(fence.node.from);
  const closeLine = doc.lineAt(Math.max(fence.node.from, fence.node.to - 1));
  // "Empty" only when a closing fence directly follows the opening one — an
  // unclosed block's last line is code, not a fence.
  const closed = fence.node.lastChild?.name === 'CodeMark';
  const empty = closed && closeLine.number === openLine.number + 1;
  if (empty) return { at: closeLine.from, insert: text + '\n' };
  // A fence just typed on the note's last line has no code below it yet: what
  // follows names the language (it shows in the block's label).
  if (openLine.number === doc.lines) return { at: Math.max(from, openLine.from + 3), insert: text };
  if (fence.open) return { at: doc.line(openLine.number + 1).from, insert: text };
  return { at: doc.line(closeLine.number - 1).to, insert: text };
}

/** Backspace at a line's start (or at its hidden markup's start — the reader
    sees both as the same place): the block is left and the text stays. A
    heading becomes body text, a nested item outdents, a top-level item loses
    its marker, a quote loses one level — each in one press. A plain line
    joins the one above, unless a table or a code fence sits there. */
function backspaceBlock(view: EditorView): boolean {
  const { state } = view;
  if (state.selection.ranges.length !== 1) return false;
  const sel = state.selection.main;
  if (!sel.empty) return false;
  const line = state.doc.lineAt(sel.head);

  // A fence's marker line is never shown: there is nothing to delete on it.
  if (fenceAt(state, line.number)) return true;
  if (removeRule(view, line.number)) return true;
  // Inside code everything is literal, `- ` and `# ` included.
  if (inCodeBlock(state, sel.head)) return false;

  const start = textStartOf(view, line.number);
  if (sel.head !== line.from && sel.head !== start) return false;

  const heading = HEADING.exec(line.text);
  if (heading) {
    view.dispatch({
      changes: { from: line.from, to: line.from + heading[0].length },
      selection: EditorSelection.cursor(line.from),
      userEvent: 'delete.backward',
    });
    return true;
  }

  if (itemShape(line.text)) return shiftListItems(view, false);

  const quote = QUOTE.exec(line.text);
  if (quote) {
    view.dispatch({
      changes: { from: line.from, to: line.from + quote[0].length },
      selection: EditorSelection.cursor(line.from),
      userEvent: 'delete.backward',
    });
    return true;
  }

  // A footnote definition: the marker goes, the note stays as a paragraph.
  const def = footnoteMarkAt(state, line.number);
  if (def && def.from === line.from) {
    view.dispatch({
      changes: def,
      selection: EditorSelection.cursor(line.from),
      userEvent: 'delete.backward',
    });
    return true;
  }

  if (sel.head !== line.from || line.number === 1) return false;

  // Below a divider: the divider goes, whole.
  if (ruleAt(state, line.number - 1)) {
    view.dispatch({
      changes: { from: state.doc.line(line.number - 1).from, to: line.from },
      userEvent: 'delete.backward',
    });
    return true;
  }

  // A plain line: join it to the line above, unless that line is a table (the
  // caret goes into its last cell) or a fence (text is never glued onto one).
  const above = state.doc.line(line.number - 1);
  const table = tableRangeAt(state, above.to);
  if (table) return enterTable(view, table.from, 'last');
  // (An empty line is no text: its newline goes, as anywhere else.)
  if (fenceAt(state, above.number)) return line.text !== '';
  return false;
}

/** Delete at the end of a line joins the next one — taking its heading, quote
    or bullet markup off rather than gluing `# ` into this line's text. */
function deleteJoin(view: EditorView): boolean {
  const { state } = view;
  if (state.selection.ranges.length !== 1) return false;
  const sel = state.selection.main;
  if (!sel.empty) return false;
  const p = skipHidden(view, sel.head, true, false);
  const line = state.doc.lineAt(p);
  if (p !== line.to || line.number >= state.doc.lines) return false;
  // A fence's marker line: nothing is joined across it.
  if (fenceAt(state, line.number)) return true;
  if (removeRule(view, line.number)) return true;
  // Inside code everything is literal: a code line is never stripped of its
  // `# ` or `- ` by joining it to the next one.
  if (inCodeBlock(state, line.to)) return false;
  const next = state.doc.line(line.number + 1);
  // A table: its first line must not swallow this line, so the caret goes
  // into its first cell instead.
  const table = tableRangeAt(state, next.from);
  if (table) return enterTable(view, table.from, 'first');
  // Above a divider: the divider goes, whole.
  if (ruleAt(state, next.number)) {
    view.dispatch({ changes: { from: line.to, to: next.to }, userEvent: 'delete.forward' });
    return true;
  }
  // (An empty line has nothing to glue, so its newline goes.)
  if (fenceAt(state, next.number)) return line.length > 0;
  // A definition joined into a paragraph loses its marker, not its words.
  const def = footnoteMarkAt(state, next.number);
  const end = def && def.from === next.from ? def.to : prefixEndOf(state, next.number);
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
  const state = view.state;
  if (state.selection.ranges.length !== 1) return false;
  const sel = state.selection.main;
  if (!sel.empty) return false;
  const line = state.doc.lineAt(sel.head);
  if (inCodeBlock(state, sel.head)) return false;
  // A heading made by a row of dashes under it: written with `#` first, so
  // the row does not end up under the wrong line.
  const row = line.number < state.doc.lines ? headingRow(state, line.number + 1) : null;
  if (row) {
    const hashes = row.parent?.name === 'SetextHeading1' ? '# ' : '## ';
    const under = state.doc.line(line.number + 1);
    view.dispatch({
      changes: [
        { from: line.from, insert: hashes },
        { from: line.to, to: under.to },
      ],
      selection: EditorSelection.cursor(sel.head + hashes.length),
      userEvent: 'input.format',
    });
    if (enterHeading(view)) return true;
    view.dispatch(view.state.replaceSelection('\n'), { scrollIntoView: true, userEvent: 'input' });
    return true;
  }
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

/** Enter on an empty nested list item outdents it; on an empty quote line,
    or on an empty top-level list item, it leaves the quote or list. The line becomes blank and the typing goes on below it:
    in markdown a line right after a quote or list would be read as part of
    it ("lazy continuation") and take its indent and styling. */
function enterLeaveBlock(view: EditorView): boolean {
  const state = view.state;
  if (state.selection.ranges.length !== 1) return false;
  const sel = state.selection.main;
  if (!sel.empty) return false;
  const line = state.doc.lineAt(sel.head);
  if (inCodeBlock(state, sel.head)) return false;
  // An empty nested item: Enter outdents it one level, as a word processor
  // does (markdown's own Enter left a stray indented blank line behind).
  if (/^[ \t]+/.test(line.text) && EMPTY_ITEM.test(line.text) && sel.head === line.to) {
    return shiftListItems(view, false);
  }
  const quote = /^>[ \t]?$/.test(line.text);
  const item = EMPTY_ITEM.test(line.text);
  if ((!quote && !item) || sel.head !== line.to) return false;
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
  const state = view.state;
  if (state.selection.ranges.length !== 1) return false;
  const sel = state.selection.main;
  if (!sel.empty) return false;
  const line = state.doc.lineAt(sel.head);
  if (!isLazyLine(state, line.number)) return false;
  view.dispatch(state.replaceSelection('\n'), { scrollIntoView: true, userEvent: 'input' });
  return true;
}

/** The list item that `lineNo` continues (a further line of its text, set
    under the first), with the line its marker is on. */
function continuedItem(state: EditorState, lineNo: number): { line: number } | null {
  const line = state.doc.line(lineNo);
  if (!/^[ \t]/.test(line.text) || LIST_LINE.test(line.text)) return null;
  if (line.text.trim() !== '' && isLazyLine(state, lineNo)) return null;
  const indent = line.text.length - line.text.trimStart().length;
  for (let n = lineNo - 1; n >= 1; n--) {
    const text = state.doc.line(n).text;
    const shape = itemShape(text);
    if (shape) return indent >= shape.content ? { line: n } : null;
    if (text.trim() === '' || !/^[ \t]/.test(text)) return null;
  }
  return null;
}

/** Enter on a further line of a list item starts the next item, as it does
    on the item's first line. */
function enterNextItem(view: EditorView): boolean {
  const { state } = view;
  const sel = state.selection.main;
  if (state.selection.ranges.length !== 1 || !sel.empty) return false;
  const line = state.doc.lineAt(sel.head);
  if (inCodeBlock(state, sel.head)) return false;
  const item = continuedItem(state, line.number);
  if (!item) return false;
  const m = LIST_LINE.exec(state.doc.line(item.line).text)!;
  const task = /^\s*[-*+][ \t]+\[[ xX]\]/.test(state.doc.line(item.line).text) ? '[ ] ' : '';
  const marker = /^\d/.test(m[2]) ? `${parseInt(m[2], 10) + 1}${m[2].slice(-1)}` : m[2];
  const rest = state.sliceDoc(sel.head, line.to);
  const insert = `${m[1]}${marker} ${task}`;
  // A line with nothing on it yet becomes the item itself.
  const from = state.sliceDoc(line.from, sel.head).trim() === '' ? line.from : sel.head;
  const lead = from === line.from ? '' : '\n';
  view.dispatch({
    changes: {
      from,
      to: sel.head + (rest.length - rest.trimStart().length),
      insert: lead + insert,
    },
    selection: EditorSelection.cursor(from + lead.length + insert.length),
    scrollIntoView: true,
    userEvent: 'input',
  });
  return true;
}

/** Shift+Enter: a new line in the same block. In a list item or quote it
    stays in it, with no new bullet; elsewhere it is a new line. */
function softBreak(view: EditorView): boolean {
  const { state } = view;
  if (state.selection.ranges.length !== 1) return false;
  const sel = state.selection.main;
  if (inCodeBlock(state, sel.from)) return false;
  const line = state.doc.lineAt(sel.from);
  const quote = /^(?:>[ \t]?)+/.exec(line.text)?.[0] ?? '';
  const inner = line.text.slice(quote.length);
  const shape = itemShape(inner);
  const indent = shape
    ? ' '.repeat(shape.content)
    : continuedItem(state, line.number)
      ? (/^[ \t]*/.exec(line.text)?.[0] ?? '')
      : '';
  const insert = `\n${quote}${indent}`;
  view.dispatch({
    changes: { from: sel.from, to: sel.to, insert },
    selection: EditorSelection.cursor(sel.from + insert.length),
    scrollIntoView: true,
    userEvent: 'input',
  });
  return true;
}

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
  // A line that looks like a list item inside code is code, not a list.
  if (inCodeBlock(state, sel.from) || inCodeBlock(state, sel.to)) return false;
  const first = state.doc.lineAt(sel.from).number;
  const last = state.doc.lineAt(sel.to).number;
  const changes: { from: number; to: number; insert: string }[] = [];
  // Where the lines already dealt with ended up.
  const moved = new Map<number, { indent: number; number: number | null }>();
  /** The number an item at `indent` on line `n` gets: one more than the item
      before it at that level, or 1 when it starts a list. */
  const numberFor = (n: number, indent: number) => {
    for (let k = n - 1; k >= 1; k--) {
      const text = state.doc.line(k).text;
      const above = moved.get(k)?.indent ?? itemShape(text)?.indent;
      if (above === undefined) {
        if (text.trim() === '') break;
        continue;
      }
      if (above < indent) break;
      if (above > indent) continue;
      const number = moved.get(k)?.number ?? parseInt(text.trimStart(), 10);
      return Number.isFinite(number) ? number + 1 : 1;
    }
    return 1;
  };
  const move = (n: number, shape: { indent: number }, indent: number) => {
    const line = state.doc.line(n);
    const digits = /^\d+/.exec(line.text.slice(shape.indent))?.[0] ?? '';
    const number = digits ? numberFor(n, indent) : null;
    moved.set(n, { indent, number });
    changes.push({
      from: line.from,
      to: line.from + shape.indent + digits.length,
      insert: ' '.repeat(indent) + (number ?? ''),
    });
  };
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
      move(n, shape, sibling.content);
    } else if (shape.indent > 0) {
      move(n, shape, parent ? parent.indent : 0);
    } else {
      // Top level: out of the list, checkbox and all.
      changes.push({
        from: line.from,
        to: line.from + Math.max(shape.content, blockPrefixEnd(line.text)),
        insert: '',
      });
    }
  }
  if (changes.length === 0)
    return first === last ? itemShape(state.doc.line(first).text) !== null : false;
  view.dispatch({ changes, scrollIntoView: true, userEvent: 'input.indent' });
  return true;
}

/** Whether a position is inside a code block (a fenced or indented one). */
function inCodeBlock(state: EditorState, pos: number): boolean {
  ensureSyntaxTree(state, Math.min(state.doc.length, pos + 1), 50);
  for (const side of [-1, 1] as const) {
    for (let n: SyntaxNode | null = syntaxTree(state).resolveInner(pos, side); n; n = n.parent) {
      if (n.name === 'FencedCode' || n.name === 'CodeBlock') return true;
    }
  }
  return false;
}

/** Tab outside a list puts in a wide space, as a word processor's tab
    would: markdown indentation (spaces at a line's start) would make an
    indented code block of the paragraph. In a list, Tab still nests the
    item; in a code block the default Tab indents code. */
function tabOutsideLists(view: EditorView): boolean {
  const { state } = view;
  for (const sel of state.selection.ranges) {
    const first = state.doc.lineAt(sel.from);
    if (state.doc.lineAt(sel.to).number !== first.number) return false;
    if (LIST_LINE.test(first.text)) return false;
    if (inCodeBlock(state, sel.from)) return false;
  }
  // An em space (U+2003): a word processor's tab, never markdown indentation.
  view.dispatch(state.replaceSelection('\u2003'));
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

/** The deletion that keeps whole a run that goes over several lines (imported
    text has them; within a line `wholeRuns.ts` looks after the markup):
    deleting all of its text takes its markers too, deleting part of it never
    takes a marker. */
function wholeMarkupDeletion(state: EditorState, deleted: Range[]): Range[] {
  ensureSyntaxTree(state, state.doc.length, 200);
  let ranges = deleted.map((r) => ({ ...r }));
  const runs: SyntaxNode[] = [];
  const lo = Math.min(...deleted.map((r) => r.from));
  const hi = Math.max(...deleted.map((r) => r.to));
  syntaxTree(state).iterate({
    from: Math.max(0, lo - 1),
    to: Math.min(state.doc.length, hi + 1),
    enter: (n) => {
      if (!INLINE_NODES.has(n.name)) return;
      if (state.doc.lineAt(n.from).number !== state.doc.lineAt(n.to).number) runs.push(n.node);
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

/** Typing (or pasting) over a selection deletes it the way Delete would: a
    selection running from a bold phrase's end over the rest of the line
    takes the text, never the hidden closing `**` — the typed text goes where
    the selection began. Only a plain replacement of the one selection. */
function typedOverSelection(tr: Transaction): TransactionSpec | null {
  if (tr.isUserEvent(CELL_TYPING)) return null;
  if (!(tr.isUserEvent('input.type') || tr.isUserEvent('input.paste'))) return null;
  const start = tr.startState;
  if (start.selection.ranges.length !== 1) return null;
  const sel = start.selection.main;
  let change: { from: number; to: number; text: string } | null = null;
  let count = 0;
  tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
    count += 1;
    change = { from: fromA, to: toA, text: inserted.toString() };
  });
  const c = change as { from: number; to: number; text: string } | null;
  if (count !== 1 || !c || c.to <= c.from || c.from !== sel.from || c.to !== sel.to) return null;
  const fixed = wholeMarkupDeletion(start, [{ from: c.from, to: c.to }]);
  if (fixed.length === 1 && fixed[0].from === c.from && fixed[0].to === c.to) return null;
  const host = fixed.find((r) => r.from <= c.from && r.to >= c.from);
  const at = host ? host.from : c.from;
  const specs = fixed.map((r) =>
    r === host ? { from: r.from, to: r.to, insert: c.text } : { from: r.from, to: r.to }
  );
  if (!host) specs.push({ from: at, to: at, insert: c.text });
  const changes = start.changes(specs);
  return {
    changes,
    // Before the typed text by the changes' own reckoning, so past it here.
    selection: EditorSelection.cursor(changes.mapPos(at, -1) + c.text.length),
    scrollIntoView: true,
    userEvent: tr.annotation(Transaction.userEvent),
  };
}

const keepMarkupWhole = EditorState.transactionFilter.of(
  (tr): TransactionSpec | readonly TransactionSpec[] => {
    if (tr.docChanged) {
      const typed = typedOverSelection(tr);
      if (typed) return typed;
    }
    if (!tr.docChanged || !(tr.isUserEvent('delete') || tr.isUserEvent('input.move'))) return tr;
    const deleted: Range[] = [];
    let pureDelete = !tr.isUserEvent('input.move');
    tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
      if (inserted.length > 0) pureDelete = false;
      if (toA > fromA) deleted.push({ from: fromA, to: toA });
    });
    if (deleted.length === 0) return tr;
    const start = tr.startState;
    const fixed = wholeMarkupDeletion(start, deleted);
    const same =
      fixed.length === deleted.length &&
      fixed.every((r, i) => r.from === deleted[i].from && r.to === deleted[i].to);
    if (same) return tr;
    if (pureDelete) {
      if (fixed.length === 0) {
        // Only markup was in reach: delete nothing.
        return { selection: start.selection };
      }
      const changes = start.changes(fixed);
      const head = start.selection.main.head;
      return {
        changes,
        selection: EditorSelection.cursor(changes.mapPos(head, -1)),
        scrollIntoView: true,
        userEvent: tr.annotation(Transaction.userEvent),
      };
    }
    // A drag: the moved text keeps its own markers, and the markers the
    // selection leaves behind go with it (no `****` left at the source).
    let extras = fixed.map((r) => ({ ...r }));
    for (const d of deleted) extras = subtract(extras, d);
    const clean = extras
      .map((r) => ({
        from: tr.changes.mapPos(r.from, -1),
        to: tr.changes.mapPos(r.to, 1),
      }))
      .filter((r) => r.to > r.from);
    if (clean.length === 0) return tr;
    return [tr, { changes: clean, sequential: true }];
  }
);

/** Replacing a whole line leaves the line there: selecting it with Shift+Home
    or a triple-click takes in the hidden `- ` at its start and the line break
    at its end, but what is typed is a new text for the same bullet, not a new
    line glued to the next one. Deleting a line's text keeps its bullet too. */
const keepLineMarkup = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged) return tr;
  const typed =
    (tr.isUserEvent('input.type') && !tr.isUserEvent(CELL_TYPING)) || tr.isUserEvent('input.paste');
  if (!typed && !tr.isUserEvent('delete')) return tr;
  const state = tr.startState;
  const sel = state.selection.main;
  if (state.selection.ranges.length !== 1 || sel.empty) return tr;
  let count = 0;
  let insert: Text | null = null;
  tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
    count += 1;
    if (fromA === sel.from && toA === sel.to) insert = inserted;
  });
  const text = insert as Text | null;
  if (count !== 1 || !text || text.lines > 1) return tr;
  const first = state.doc.lineAt(sel.from);
  const last = state.doc.lineAt(sel.to);
  if (inCodeBlock(state, sel.from)) return tr;
  const start = first.from + contentStart(first.text);
  let from = sel.from;
  let to = sel.to;
  if (typed) {
    if (to === last.from && last.number > first.number) to = state.doc.line(last.number - 1).to;
  } else if (last.number !== first.number || to <= start) return tr;
  if (from < start && to >= start) from = start;
  if (from === sel.from && to === sel.to) return tr;
  return {
    changes: { from, to, insert: text },
    selection: EditorSelection.cursor(from + text.length),
    scrollIntoView: true,
    userEvent: tr.annotation(Transaction.userEvent),
  };
});

/** Whether a deletion takes part of a fence's marker line, or a newline
    beside one without the whole line on that side: either would turn code
    into an info string or glue text onto the fence. */
function fenceCut(doc: Text, fence: Range, fromA: number, toA: number): boolean {
  const covers = fromA <= fence.from && toA >= fence.to;
  if (fromA < fence.to && toA > fence.from && !covers) return true;
  if (covers) return false;
  const above = doc.lineAt(Math.max(0, fence.from - 1));
  if (fromA < fence.from && toA >= fence.from && fromA > above.from) return true;
  const below = doc.lineAt(Math.min(doc.length, fence.to + 1));
  if (fromA <= fence.to && toA > fence.to && toA < below.to) return true;
  return false;
}

/** A code fence is structure: a deletion may take a fence line whole (and so
    un-fence the block on purpose), but never half of one — that is how a
    block turns into a paragraph without the writer meaning it. */
const keepFenceLines = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || !(tr.isUserEvent('delete') || tr.isUserEvent('input.move'))) return tr;
  const state = tr.startState;
  ensureSyntaxTree(state, state.doc.length, 100);
  const doc = state.doc;
  const fences: Range[] = [];
  syntaxTree(state).iterate({
    enter: (n) => {
      if (n.name === 'HorizontalRule') {
        // A divider is a line of its own too.
        const line = doc.lineAt(n.from);
        fences.push({ from: line.from, to: line.to });
        return;
      }
      if (n.name !== 'FencedCode') return;
      const first = doc.lineAt(n.from);
      fences.push({ from: first.from, to: first.to });
      const last = n.node.lastChild;
      if (last?.name === 'CodeMark') {
        const line = doc.lineAt(last.from);
        if (line.number !== first.number) fences.push({ from: line.from, to: line.to });
      }
    },
  });
  if (fences.length === 0) return tr;
  let bad = false;
  tr.changes.iterChanges((fromA, toA) => {
    if (bad || toA <= fromA) return;
    for (const fence of fences) {
      if (fenceCut(doc, fence, fromA, toA)) {
        bad = true;
        return;
      }
    }
  });
  return bad ? { selection: state.selection } : tr;
});

// ------------------------------------------- typing at hidden block markup

/** Typing with the cursor before a line's hidden block markup — its `# `,
    `> `, bullet, a continuation line's indent, or a code fence's marker line
    — goes after the markup, into the text it belongs to. */
const typeAfterPrefix = EditorView.inputHandler.of((view, from, to, text) => {
  if (from !== to || text.includes('\n')) return false;
  // With several carets the plain insert (all of them at once) is what the
  // text means; the structural redirects below are for one caret.
  if (view.state.selection.ranges.length > 1) return false;
  const line = view.state.doc.lineAt(from);
  const fence = fenceAt(view.state, line.number);
  if (fence) {
    const target = fenceTarget(view, fence, text, from);
    view.dispatch({
      changes: { from: target.at, insert: target.insert },
      selection: EditorSelection.cursor(target.at + target.insert.length),
      userEvent: 'input.type',
    });
    return true;
  }
  if (ruleAt(view.state, line.number)) {
    // A rule (`---`) shows nothing but its border: the typing starts the
    // paragraph below it rather than breaking the rule into text.
    view.dispatch({
      changes: { from: line.to, insert: '\n' + text },
      selection: EditorSelection.cursor(line.to + 1 + text.length),
      userEvent: 'input.type',
    });
    return true;
  }
  // Inside code everything is literal: a leading `- ` is not a bullet there.
  if (inCodeBlock(view.state, from)) return false;
  const start = textStartOf(view, line.number);
  if (from >= start) return false;
  view.dispatch({
    changes: { from: start, insert: text },
    selection: EditorSelection.cursor(start + text.length),
    userEvent: 'input.type',
  });
  return true;
});

/** `*`, `_` or `~` typed between letters or digits never formats (2*3*4 stays
    2*3*4): when the character would close a run that opened inside a word,
    it is written literal. */
const literalIntraword = EditorView.inputHandler.of((view, from, to, text) => {
  if (from !== to || !/^[*_~]$/.test(text)) return false;
  if (view.state.selection.ranges.length > 1) return false;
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

/** A click, Up/Down, a drag or a word move can leave an end of the selection
    inside hidden markup (between the two `*` of a `**`, in a link's address):
    it is moved to the edge it came toward. */
const snapOutOfHidden = EditorView.updateListener.of((update) => {
  if (!update.selectionSet || update.docChanged) return;
  const view = update.view;
  const sel = view.state.selection.main;
  if (view.state.selection.ranges.length !== 1) return;
  const inside = (pos: number) =>
    hiddenRanges(view, pos, pos).find((x) => x.from < pos && pos < x.to) ?? null;
  const atHead = inside(sel.head);
  const atAnchor = sel.empty ? null : inside(sel.anchor);
  if (!atHead && !atAnchor) return;
  const prev = update.startState.selection.main.head;
  const head = atHead ? (prev <= atHead.from ? atHead.to : atHead.from) : sel.head;
  const anchor = sel.empty
    ? head
    : atAnchor
      ? sel.anchor < sel.head
        ? atAnchor.from
        : atAnchor.to
      : sel.anchor;
  queueMicrotask(() => {
    if (view.state.selection.main.eq(sel)) {
      view.dispatch({ selection: EditorSelection.range(anchor, head), userEvent: 'select' });
    }
  });
});

export const seamlessEditing: Extension = [
  keepMarkupWhole,
  keepFenceLines,
  // Last, so it runs first: the rest see the replacement it settles on.
  keepLineMarkup,
  typeAfterPrefix,
  literalIntraword,
  snapOutOfHidden,
  Prec.highest(
    keymap.of([
      { key: 'ArrowRight', run: arrow(true, false), shift: arrow(true, true) },
      { key: 'ArrowLeft', run: arrow(false, false), shift: arrow(false, true) },
      { key: 'ArrowDown', run: vertical(true, false), shift: vertical(true, true) },
      { key: 'ArrowUp', run: vertical(false, false), shift: vertical(false, true) },
      { key: 'Mod-ArrowRight', run: wordMove(true, false), shift: wordMove(true, true) },
      { key: 'Mod-ArrowLeft', run: wordMove(false, false), shift: wordMove(false, true) },
      {
        key: 'Enter',
        run: (v) => enterLeaveBlock(v) || enterOnLazyLine(v) || enterHeading(v) || enterNextItem(v),
        shift: softBreak,
      },
      // Lists nest and un-nest with Tab / Shift+Tab, Ctrl+] / Ctrl+[ and
      // Ctrl+} / Ctrl+{ (the last as in other editors).
      { key: 'Tab', run: (v) => shiftListItems(v, true) || tabOutsideLists(v) },
      { key: 'Shift-Tab', run: (v) => shiftListItems(v, false) },
      { key: 'Mod-]', run: (v) => shiftListItems(v, true) },
      { key: 'Mod-[', run: (v) => shiftListItems(v, false) },
      { key: 'Mod-}', run: (v) => shiftListItems(v, true) },
      { key: 'Mod-{', run: (v) => shiftListItems(v, false) },
      { key: 'Backspace', run: (v) => backspaceBlock(v) || skipThenDelete(false)(v) },
      { key: 'Mod-Backspace', run: (v) => wordDelete(false)(v) || skipThenDelete(false)(v) },
      { key: 'Delete', run: (v) => deleteJoin(v) || skipThenDelete(true)(v) },
      { key: 'Mod-Delete', run: (v) => wordDelete(true)(v) || skipThenDelete(true)(v) },
    ])
  ),
];
