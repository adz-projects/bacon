// Formatting inside the editor: inline marks (bold, italic, strikethrough,
// code), links, auto-linking of addresses as you type, Slack-style keyboard
// shortcuts, and the small popup that appears over a selection.
//
// The text rules are pure functions in `@/lib/markdown` and `@/lib/linkify`;
// this file applies them to a CodeMirror view.

import {
  EditorSelection,
  Prec,
  StateEffect,
  StateField,
  EditorState,
  type Extension,
} from '@codemirror/state';
import { EditorView, hoverTooltip, keymap, showTooltip, type Tooltip } from '@codemirror/view';
import { ensureSyntaxTree, syntaxTree } from '@codemirror/language';
import { isolateHistory } from '@codemirror/commands';
import { ipc } from '@/lib/ipc';
import {
  INLINE_MARKERS,
  blockAutoformat,
  headingNeedsSpace,
  toggleInline,
  type InlineMark,
} from '@/lib/markdown';
import { hrefFor, markdownLink, normalizeHref, trailingAddress } from '@/lib/linkify';
import { guessReference, type ReferenceGuess } from '@/lib/reference';
import type { HotkeyId } from '@/lib/hotkeys';
import { toCodeMirrorKey } from '@/lib/shortcut';
import { useConfigStore } from '@/stores/configStore';

export interface MarkState {
  bold: boolean;
  italic: boolean;
  strike: boolean;
  code: boolean;
  link: boolean;
}

export const NO_MARKS: MarkState = {
  bold: false,
  italic: false,
  strike: false,
  code: false,
  link: false,
};

type SyntaxNode = ReturnType<ReturnType<typeof syntaxTree>['resolveInner']>;

const NODE_FOR_MARK: Record<keyof MarkState, string> = {
  bold: 'StrongEmphasis',
  italic: 'Emphasis',
  strike: 'Strikethrough',
  code: 'InlineCode',
  link: 'Link',
};

function ancestorNames(state: EditorState, pos: number, side: -1 | 1): Set<string> {
  const names = new Set<string>();
  let node: SyntaxNode | null = syntaxTree(state).resolveInner(pos, side);
  while (node) {
    names.add(node.name);
    node = node.parent;
  }
  return names;
}

/** Which formats the selection (or the cursor) is inside, as written in the
    text. A format counts only if both ends are inside it, so typing at its
    very edge reads as outside, matching where the text would land. */
function writtenMarks(state: EditorState): MarkState {
  const { from, to, empty, head } = state.selection.main;
  const a = ancestorNames(state, empty ? head : from, 1);
  const b = ancestorNames(state, empty ? head : to, -1);
  const out = { ...NO_MARKS };
  for (const key of Object.keys(NODE_FOR_MARK) as (keyof MarkState)[]) {
    out[key] = a.has(NODE_FOR_MARK[key]) && b.has(NODE_FOR_MARK[key]);
  }
  return out;
}

/** The formats in effect at the cursor: what the text says, overridden by a
    format switched on or off for the next thing typed (see `pendingField`). */
export function activeMarks(state: EditorState): MarkState {
  const out = writtenMarks(state);
  const pending = state.field(pendingField, false) ?? {};
  for (const mark of Object.keys(pending) as InlineMark[]) {
    out[mark] = pending[mark]!;
  }
  return out;
}

// ------------------------------------------------- word-processor typing
//
// Formatting behaves as in a word processor, never by showing markup:
// Ctrl+B with nothing selected switches bold on (or off) for what is typed
// next; Enter at the end of a bold line puts the line break after the
// closing `**`; a space typed at the end of a bold run stays bold without
// breaking it.

type PendingMarks = Partial<Record<InlineMark, boolean>>;

const setPending = StateEffect.define<PendingMarks>();

/** Formats switched on (true) or off (false) for the next text typed at the
    cursor. Forgotten as soon as the cursor moves or the text changes some
    other way. */
const pendingField = StateField.define<PendingMarks>({
  create: () => ({}),
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(setPending)) return effect.value;
    return tr.docChanged || tr.selection ? {} : value;
  },
});

const WORD = /[\p{L}\p{N}_]/u;

/** The `mark` node around `pos` (strictly containing it or touching its
    content), if any. */
function markNodeAt(state: EditorState, pos: number, mark: InlineMark): SyntaxNode | null {
  for (const side of [-1, 1] as const) {
    for (let n: SyntaxNode | null = syntaxTree(state).resolveInner(pos, side); n; n = n.parent) {
      if (n.name === NODE_FOR_MARK[mark] && n.from < pos && n.to > pos) return n;
    }
  }
  return null;
}

const EMPHASIS_MARKS: InlineMark[] = ['bold', 'italic', 'strike'];

/** Syntax that is never shown, at the end of a line: closing emphasis
    markers, a link's `](target)`. */
const HIDDEN_TAIL = new Set([
  'EmphasisMark',
  'StrikethroughMark',
  'CodeMark',
  'LinkMark',
  'URL',
  'LinkTitle',
]);

/** Where Enter should really break the line when the cursor is at `pos`:
    past any hidden markup that ends the line (so `**bold|**` breaks after
    the `**`), or null to break at `pos` itself. */
export function lineBreakPoint(state: EditorState, pos: number): number | null {
  const line = state.doc.lineAt(pos);
  if (pos >= line.to) return null;
  ensureSyntaxTree(state, line.to, 50);
  let p = pos;
  while (p < line.to) {
    const node = syntaxTree(state).resolveInner(p, 1);
    if (!HIDDEN_TAIL.has(node.name) || node.from > p || node.to <= p) return null;
    p = node.to;
  }
  return line.to;
}

function insertPending(view: EditorView, from: number, text: string, pending: PendingMarks) {
  const state = view.state;
  const ons = EMPHASIS_MARKS.concat('code').filter((m) => pending[m] === true);
  const off = (Object.keys(pending) as InlineMark[]).find((m) => pending[m] === false);

  // Spaces cannot open or close a format: type them plainly and keep waiting.
  if (/^\s+$/.test(text)) {
    view.dispatch({
      changes: { from, insert: text },
      selection: EditorSelection.cursor(from + text.length),
      effects: setPending.of(pending),
      userEvent: 'input.type',
    });
    return;
  }

  // Curly quotes apply inside a pending format too (`Ctrl+B` then `"` → `**“**`),
  // except when the pending mark itself is inline code.
  const cfg = useConfigStore.getState().config;
  let typed = text;
  if (
    cfg?.smart_quotes !== false &&
    pending.code !== true &&
    (text === '"' || text === "'") &&
    isPlainText(state, from)
  ) {
    const lineBefore = state.sliceDoc(state.doc.lineAt(from).from, from);
    typed = smartTypography(lineBefore, text, { quotes: true, ellipses: false })?.text ?? text;
  }

  let at = from;
  let before = '';
  let after = '';
  if (off) {
    const node = markNodeAt(state, from, off);
    const m = INLINE_MARKERS[off];
    if (node && from >= node.to - m.length) at = node.to;
    else if (node && from <= node.from + m.length) at = node.from;
    else if (node) {
      // In the middle of the run: close it here, reopen it after.
      before = m;
      after = m;
    }
  }

  const changes: { from: number; to?: number; insert: string }[] = [];

  // Typing on after a space at the end of a run (`**bold** |`): carry the run
  // on over the space instead of starting a new one.
  if (ons.length === 1 && !before) {
    const m = INLINE_MARKERS[ons[0]];
    const ws = /\s+$/.exec(state.sliceDoc(state.doc.lineAt(at).from, at))?.[0] ?? '';
    const close = at - ws.length - m.length;
    // Probe the closing marker's last character: for a one-character marker
    // (`_`, `` ` ``) `close + 1` would sit at the run's end, outside it.
    const node = ws && close >= 0 ? markNodeAt(state, close + m.length - 1, ons[0]) : null;
    if (node && node.to === at - ws.length) {
      changes.push({ from: close, to: close + m.length, insert: '' });
      changes.push({ from: at, insert: typed + m });
      view.dispatch({
        changes,
        selection: EditorSelection.cursor(at - m.length + typed.length),
        userEvent: 'input.type',
      });
      return;
    }
  }
  const opens = ons.map((m) => INLINE_MARKERS[m]).join('');
  const closes = [...ons]
    .reverse()
    .map((m) => INLINE_MARKERS[m])
    .join('');
  const insert = before + opens + typed + closes + after;
  const cursorShift = before.length + opens.length + typed.length;
  view.dispatch({
    changes: { from: at, insert },
    selection: EditorSelection.cursor(at + cursorShift),
    userEvent: 'input.type',
  });
}

/** Typographic dashes, as a word processor makes them while you type:
    `--` inside a paragraph becomes an em dash (the second `-` completes it),
    and a `-` between two numbers becomes an en dash (when the digit after
    it is typed). `before` is the line up to the cursor, `typed` the
    character being typed. Returns how many characters before the cursor to
    replace, and with what; null when nothing changes. Never at the start of
    a line, where dashes are list and rule markup. */
export function smartDash(
  before: string,
  typed: string
): { back: number; withTyped: boolean; dash: string } | null {
  if (typed === '-' && before.endsWith('-') && !before.endsWith('\\-')) {
    const lead = before.slice(0, -1);
    // Text before it on the line (not a line-start marker), and not already
    // a run of dashes. The `-` before the cursor and the one typed both go.
    if (lead.trim() !== '' && !lead.endsWith('-') && !/^\s*[-*+]\s*$/.test(lead)) {
      return { back: 1, withTyped: true, dash: '—' };
    }
    return null;
  }
  // Ranges: `3-5`, and times that end in a word (`noon-3`, `midnight-2`,
  // `9am-5`, `10 p.m.-1`).
  if (/^\d$/.test(typed) && /(?:\d|\bnoon|\bmidnight|\d\s?[ap]\.?m\.?)-$/i.test(before)) {
    // Only the `-`; the digit typed stays.
    return { back: 1, withTyped: false, dash: '–' };
  }
  return null;
}

/** Whether `s` ends with an unescaped backslash (an odd run of `\`s). */
function endsWithEscape(s: string): boolean {
  let count = 0;
  for (let i = s.length - 1; i >= 0 && s[i] === '\\'; i--) count += 1;
  return count % 2 === 1;
}

/** Whether the non-whitespace token ending at `before` is a web/email address
    being typed (so typography never turns its hyphens or dots into dashes or
    ellipses before it finishes). */
function inTypedAddress(before: string): boolean {
  const token = before.match(/\S+$/)?.[0];
  if (!token) return false;
  if (/^(?:https?:\/\/|mailto:|www\.)/i.test(token)) return true;
  return trailingAddress(before) !== null;
}

/** Curly quotes and ellipses, as a word processor makes them while you type:
     `...` becomes `…` (the third `.` completes it), straight quotes become
     curly, and an apostrophe in a contraction is a closing quote. `before` is
     the line up to the cursor, `typed` the character being typed. Returns how
     many characters before the cursor to replace, and with what; null when
     nothing changes. Escaped characters stay as typed. */
export function smartTypography(
  before: string,
  typed: string,
  opts: { quotes: boolean; ellipses: boolean }
): { back: number; withTyped: boolean; text: string } | null {
  if (
    opts.ellipses &&
    typed === '.' &&
    before.endsWith('..') &&
    !(before.endsWith('...') && !endsWithEscape(before.slice(0, -3))) &&
    !endsWithEscape(before.slice(0, -2))
  ) {
    // The two dots before the cursor and the one typed all go.
    return { back: 2, withTyped: true, text: '…' };
  }
  if (!opts.quotes) return null;
  // A digit typed right after an opening single quote is a decade (`'90s`):
  // the quote is an apostrophe, not an opening quotation mark.
  if (/^\d$/.test(typed) && before.endsWith('‘')) {
    return { back: 1, withTyped: false, text: '’' };
  }
  if (typed !== '"' && typed !== "'") return null;
  if (endsWithEscape(before)) return null;
  // Opening after nothing, whitespace, an opening bracket or a dash (looking
  // past a line-start `>` or an opening inline emphasis marker like `**`);
  // closing everywhere else (so `don't` and `**word**'s` get an apostrophe).
  const stripped = before.replace(/^\s*>+/, '').replace(/(^|[\s([{“‘—–-])[*_~]+$/, '$1');
  const prev = stripped.slice(-1);
  const opening =
    prev === '' ||
    /\s/.test(prev) ||
    '([{'.includes(prev) ||
    prev === '“' ||
    prev === '‘' ||
    prev === '—' ||
    prev === '–' ||
    prev === '-';
  if (typed === '"') {
    return { back: 0, withTyped: true, text: opening ? '“' : '”' };
  }
  return { back: 0, withTyped: true, text: opening ? '‘' : '’' };
}

/** A GFM table delimiter row (`| --- | :--: |`): only pipes, dashes, colons
     and spaces. Typography converts in table cells (prose), not here. The
     punctuation being typed is stripped first, so a row stays a delimiter
     even once a stray dot or quote has landed in it. */
function isDelimiterRow(lineText: string): boolean {
  const stripped = lineText.replace(/[."'“”‘’…]/g, '');
  return /^[\s|:-]+$/.test(stripped) && stripped.includes('|') && stripped.includes('-');
}

/** Characters markdown lets a backslash escape. */
const ESCAPABLE = /[!-/:-@[-`{-~]/;

/** Deleting a character that a hidden backslash escapes (a dash kept literal,
    `\-`) takes the backslash with it — otherwise the stranded `\` escapes
    nothing and shows. */
const deleteEscapes = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || !tr.isUserEvent('delete')) return tr;
  const doc = tr.startState.doc;
  const extra: { from: number; to: number }[] = [];
  tr.changes.iterChanges((fromA, toA) => {
    if (toA <= fromA || fromA < 1) return;
    // One backslash right before the deleted character (two would be an
    // escaped backslash, which is text).
    const before = doc.sliceString(Math.max(0, fromA - 2), fromA);
    const escaped = before.endsWith('\\') && before !== '\\\\';
    if (escaped && ESCAPABLE.test(doc.sliceString(fromA, fromA + 1))) {
      // Its place after this transaction (it sits before the deletion).
      const at = tr.changes.mapPos(fromA - 1, -1);
      extra.push({ from: at, to: at + 1 });
    }
  });
  if (extra.length === 0) return tr;
  return [tr, { changes: extra, sequential: true }];
});

/** A space typed at the end of a bold (italic, struck, code) run would break it:
    markdown does not close a run after a space, so `**One. **` shows its
    asterisks. The space goes after the closing marker instead, and the format
    stays on for the next word, which then joins the run (see insertPending).
    A transaction filter rather than an input handler, so it applies however
    the browser delivers the keystroke (input events, EditContext,
    composition) — as an input handler it was skipped on some of them. */
const spaceAtRunEnd = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || !tr.isUserEvent('input.type')) return tr;
  let single: { from: number; to: number; text: string } | null = null;
  let count = 0;
  tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
    count += 1;
    single = { from: fromA, to: toA, text: inserted.toString() };
  });
  const change = single as { from: number; to: number; text: string } | null;
  if (count !== 1 || !change || change.from !== change.to || !/^\s+$/.test(change.text)) {
    return tr;
  }
  const state = tr.startState;
  ensureSyntaxTree(state, Math.min(state.doc.length, change.from + 3), 50);
  for (const mark of EMPHASIS_MARKS.concat('code')) {
    const node = markNodeAt(state, change.from, mark);
    const m = INLINE_MARKERS[mark];
    if (node && change.from === node.to - m.length && state.sliceDoc(change.from, node.to) === m) {
      return {
        changes: { from: node.to, insert: change.text },
        selection: EditorSelection.cursor(node.to + change.text.length),
        effects: setPending.of({ [mark]: true }),
        userEvent: 'input.type',
      };
    }
  }
  return tr;
});

export const wordProcessorTyping: Extension = [
  pendingField,
  deleteEscapes,
  EditorView.inputHandler.of((view, from, to, text) => {
    if (from !== to) return false;
    // Several carets type plainly at once (the default insert); the pending
    // formats and autoformat below are for the usual single caret.
    if (view.state.selection.ranges.length > 1) return false;
    const state = view.state;
    const pending = state.field(pendingField, false) ?? {};
    if (Object.keys(pending).length > 0) {
      insertPending(view, from, text, pending);
      return true;
    }
    const line = state.doc.lineAt(from);
    const before = state.sliceDoc(line.from, from);
    if (text === ' ') {
      // A bare marker at the start of a line (`- `, `* `, `1. `, `# `, `> `)
      // formats the line — as an autoformat of its own in the undo history:
      // Ctrl+Z right after it leaves the characters as typed, kept literal
      // (escaped, so they never turn back into markup).
      const auto = blockAutoformat(before);
      if (auto && isPlainText(state, line.from)) {
        view.dispatch({
          changes: { from: line.from, to: from, insert: auto.literal },
          selection: EditorSelection.cursor(line.from + auto.literal.length),
          userEvent: 'input.type',
        });
        view.dispatch({
          changes: {
            from: line.from,
            to: line.from + auto.literal.length,
            insert: auto.formatted,
          },
          selection: EditorSelection.cursor(line.from + auto.formatted.length),
          userEvent: 'input.autoformat',
          annotations: isolateHistory.of('full'),
        });
        return true;
      }
    }
    if (headingNeedsSpace(before, text) && isPlainText(state, line.from)) {
      // `##` then a letter: the space goes in so the line is a heading. As
      // typed first, then the space as its own undo step (Ctrl+Z leaves `##T`).
      view.dispatch({
        changes: { from, to, insert: text },
        selection: EditorSelection.cursor(from + text.length),
        userEvent: 'input.type',
      });
      view.dispatch({
        changes: { from, insert: ' ' },
        selection: EditorSelection.cursor(from + 1 + text.length),
        userEvent: 'input.autoformat',
        annotations: isolateHistory.of('full'),
      });
      return true;
    }
    // The while-you-type typography toggles (Settings → Appearance); unset
    // config means the defaults, all on.
    const cfg = useConfigStore.getState().config;
    const inAddress = inTypedAddress(before);
    const smart = cfg?.smart_dashes === false || inAddress ? null : smartDash(before, text);
    if (smart && !/^\s*\|/.test(line.text) && isPlainText(state, from)) {
      // As typed first, then the dash as its own undo step: Ctrl+Z right
      // after it gives back exactly what was typed.
      view.dispatch({
        changes: { from, to, insert: text },
        selection: EditorSelection.cursor(from + text.length),
        userEvent: 'input.type',
      });
      const at = from - smart.back;
      const end = smart.withTyped ? from + text.length : from;
      view.dispatch({
        changes: { from: at, to: end, insert: smart.dash },
        selection: EditorSelection.cursor(
          at + smart.dash.length + (smart.withTyped ? 0 : text.length)
        ),
        userEvent: 'input.autoformat',
        annotations: isolateHistory.of('full'),
      });
      return true;
    }
    const typo = inAddress
      ? null
      : smartTypography(before, text, {
          quotes: cfg?.smart_quotes !== false,
          ellipses: cfg?.smart_ellipses !== false,
        });
    if (typo && !isDelimiterRow(line.text) && isPlainText(state, from)) {
      // Same two steps as the dashes: typed first, conversion its own undo
      // step, so Ctrl+Z gives back exactly what was typed.
      view.dispatch({
        changes: { from, to, insert: text },
        selection: EditorSelection.cursor(from + text.length),
        userEvent: 'input.type',
      });
      const at = from - typo.back;
      const end = typo.withTyped ? from + text.length : from;
      view.dispatch({
        changes: { from: at, to: end, insert: typo.text },
        selection: EditorSelection.cursor(
          at + typo.text.length + (typo.withTyped ? 0 : text.length)
        ),
        userEvent: 'input.autoformat',
        annotations: isolateHistory.of('full'),
      });
      return true;
    }
    if ((text === '-' || text === '=') && from === line.to) {
      // `--` or `==` alone on a line would underline the line above as a
      // heading (and vanish): it is kept as the characters typed.
      const run = /^(\s*)(--|==)$/.exec(before + text);
      if (run && isPlainText(state, line.from)) {
        const insert = `${run[1]}\\${run[2]}`;
        view.dispatch({
          changes: { from: line.from, to: from, insert },
          selection: EditorSelection.cursor(line.from + insert.length),
          userEvent: 'input.type',
        });
        return true;
      }
    }
    return false;
  }),
  spaceAtRunEnd,
  Prec.highest(
    keymap.of([
      {
        key: 'Enter',
        run: (view) => {
          const sel = view.state.selection.main;
          if (!sel.empty) return false;
          // A lone `-` or `=` would make the line above a heading (or the
          // dash an empty list item): keep it the character typed.
          const line = view.state.doc.lineAt(sel.head);
          const lone = /^(\s*)([-=])$/.exec(line.text);
          if (lone && sel.head === line.to && isPlainText(view.state, line.from)) {
            const at = line.from + lone[1].length;
            view.dispatch({ changes: { from: at, insert: '\\' }, userEvent: 'input.type' });
            return false;
          }
          const end = lineBreakPoint(view.state, sel.head);
          if (end !== null) {
            view.dispatch({ selection: EditorSelection.cursor(end) });
            return false;
          }
          // Inside a bold (etc.) or code run: close it before the break and
          // reopen it after, so both halves stay formatted and no markup
          // shows. Nested runs close innermost first.
          const inside: { m: string; from: number }[] = [];
          for (const mark of EMPHASIS_MARKS.concat('code')) {
            const node = markNodeAt(view.state, sel.head, mark);
            const m = INLINE_MARKERS[mark];
            if (node && sel.head > node.from + m.length && sel.head < node.to - m.length) {
              inside.push({ m, from: node.from });
            }
          }
          inside.sort((a, b) => b.from - a.from);
          const closes = inside.map((x) => x.m).join('');
          const opens = inside
            .map((x) => x.m)
            .reverse()
            .join('');
          if (closes) {
            view.dispatch({
              changes: { from: sel.head, insert: closes + opens },
              selection: EditorSelection.cursor(sel.head + closes.length),
              userEvent: 'input.type',
            });
          }
          return false;
        },
      },
    ])
  ),
];

/** The `mark` node whose text holds the selection, read off the syntax tree
    (so a selection that takes in a hidden `**`, or stops short of one,
    still counts as inside the bold run). */
function markNodeHolding(
  state: EditorState,
  from: number,
  to: number,
  mark: InlineMark
): SyntaxNode | null {
  const n = INLINE_MARKERS[mark].length;
  const probes = [from, to, Math.floor((from + to) / 2)];
  for (const pos of probes) {
    for (const side of [-1, 1] as const) {
      for (
        let node: SyntaxNode | null = syntaxTree(state).resolveInner(pos, side);
        node;
        node = node.parent
      ) {
        if (node.name !== NODE_FOR_MARK[mark]) continue;
        // The selection's text (without the markers) must lie inside this run.
        if (Math.max(from, node.from + n) >= Math.min(to, node.to - n)) continue;
        if (from >= node.from && to <= node.to) return node;
      }
    }
  }
  return null;
}

/** Take a format off the selected text, as a word processor does: the whole
    run when all of it is selected, else just the selected part (the run is
    closed before it and reopened after). False when the selection is not
    inside a run of that format. */
function unformatSelection(view: EditorView, mark: InlineMark): boolean {
  const state = view.state;
  const { from, to } = state.selection.main;
  return unformatRange(view, from, to, mark, null);
}

/** Takes `mark` off `from..to` (inside one run of it). The run is closed
    before the range and reopened after it; a closing marker never follows a
    space and an opening one never precedes one (`**one **` would not close,
    and its asterisks would show), so the split moves past the spaces, and a
    side left with only spaces loses its markers. `cursor`, when given, is
    where the caret goes (else the range is selected). */
function unformatRange(
  view: EditorView,
  from: number,
  to: number,
  mark: InlineMark,
  cursor: number | null
): boolean {
  const state = view.state;
  const node = markNodeHolding(state, from, to, mark);
  if (!node) return false;
  const m = INLINE_MARKERS[mark];
  const start = node.from + m.length;
  const end = node.to - m.length;
  const a = Math.max(from, start);
  const b = Math.min(to, end);
  const space = (pos: number) => /\s/.test(state.sliceDoc(pos, pos + 1));
  let close = a;
  while (close > start && space(close - 1)) close -= 1;
  let open = b;
  while (open < end && space(open)) open += 1;
  const changes = state.changes([
    close <= start ? { from: node.from, to: start, insert: '' } : { from: close, insert: m },
    open >= end ? { from: end, to: node.to, insert: '' } : { from: open, insert: m },
  ]);
  view.dispatch({
    changes,
    selection:
      cursor === null
        ? EditorSelection.range(changes.mapPos(a, 1), changes.mapPos(b, -1))
        : EditorSelection.cursor(changes.mapPos(cursor, 1)),
    scrollIntoView: true,
    userEvent: 'input.format',
  });
  return true;
}

/** Formats a one-line selection that overlaps runs of `mark` without lying
    inside one: the selection and those runs become one run, the way a word
    processor bolds a half-bold selection (and never `**a **b****`). False
    when no run overlaps, or the selection spans lines. */
function mergeIntoRun(view: EditorView, mark: InlineMark): boolean {
  if (mark === 'code') return false;
  const state = view.state;
  const { from, to } = state.selection.main;
  if (from === to || state.sliceDoc(from, to).includes('\n')) return false;
  ensureSyntaxTree(state, Math.min(state.doc.length, to + 1), 50);
  const n = INLINE_MARKERS[mark].length;
  const runs: { from: number; to: number }[] = [];
  syntaxTree(state).iterate({
    from,
    to,
    enter: (node) => {
      if (node.name !== NODE_FOR_MARK[mark]) return;
      if (node.to <= from || node.from >= to) return;
      runs.push({ from: node.from, to: node.to });
      return false;
    },
  });
  if (runs.length === 0) return false;
  let a = Math.min(from, ...runs.map((r) => r.from));
  let b = Math.max(to, ...runs.map((r) => r.to));
  const line = state.doc.lineAt(a);
  if (b > line.to) return false;
  while (a < b && /\s/.test(state.sliceDoc(a, a + 1))) a += 1;
  while (b > a && /\s/.test(state.sliceDoc(b - 1, b))) b -= 1;
  const m = INLINE_MARKERS[mark];
  const edits: { from: number; to?: number; insert: string }[] = [];
  for (const r of runs) {
    edits.push(
      { from: r.from, to: r.from + n, insert: '' },
      { from: r.to - n, to: r.to, insert: '' }
    );
  }
  const outerStart = runs.some((r) => r.from === a);
  const outerEnd = runs.some((r) => r.to === b);
  // A run already starting/ending the union keeps its marker there.
  const kept = edits.filter((e) => !(outerStart && e.from === a) && !(outerEnd && e.to === b));
  if (!outerStart) kept.push({ from: a, insert: m });
  if (!outerEnd) kept.push({ from: b, insert: m });
  const changes = state.changes(kept);
  view.dispatch({
    changes,
    selection: EditorSelection.range(changes.mapPos(from, 1), changes.mapPos(to, -1)),
    scrollIntoView: true,
    userEvent: 'input.format',
  });
  return true;
}

/** Widens `from..to` so that it never cuts through a link's hidden syntax:
    a selection that takes in the whole label, or reaches into the `[` or the
    `](url)`, takes in the whole link (`**[x](u)**`, not `**[x**](u)`, which
    shows its markup). A selection strictly inside the label stays put. */
export function widenOverLinks(
  state: EditorState,
  from: number,
  to: number
): { from: number; to: number } {
  if (from === to) return { from, to };
  ensureSyntaxTree(state, Math.min(state.doc.length, to + 1), 50);
  let a = from;
  let b = to;
  syntaxTree(state).iterate({
    from,
    to,
    enter: (node) => {
      if (node.name !== 'Link' && node.name !== 'Autolink') return;
      if (node.to <= from || node.from >= to) return false;
      const marks = node.node.getChildren('LinkMark');
      if (node.name === 'Link' && marks.length >= 2) {
        const la = marks[0].to;
        const lb = marks[1].from;
        const inside = from >= la && to <= lb && !(from === la && to === lb);
        if (inside) return false;
      }
      if (from > node.from && from < node.to) a = Math.min(a, node.from);
      if (to > node.from && to < node.to) b = Math.max(b, node.to);
      return false;
    },
  });
  return { from: a, to: b };
}

export function toggleMark(view: EditorView, mark: InlineMark): void {
  {
    const { from, to } = view.state.selection.main;
    const wide = widenOverLinks(view.state, from, to);
    if (wide.from !== from || wide.to !== to) {
      view.dispatch({ selection: EditorSelection.range(wide.from, wide.to) });
    }
  }
  const sel = view.state.selection.main;
  if (sel.empty) {
    const h = sel.head;
    const inWord =
      WORD.test(view.state.sliceDoc(h - 1, h)) && WORD.test(view.state.sliceDoc(h, h + 1));
    if (inWord && mark !== 'code') {
      // The caret in a word of a run: just that word comes out of it.
      let a = h;
      let b = h;
      while (a > 0 && WORD.test(view.state.sliceDoc(a - 1, a))) a -= 1;
      while (b < view.state.doc.length && WORD.test(view.state.sliceDoc(b, b + 1))) b += 1;
      if (unformatRange(view, a, b, mark, h)) {
        view.focus();
        return;
      }
    }
    if (!inWord) {
      // Nothing to format yet: the format is switched for what comes next.
      const pending = { ...(view.state.field(pendingField, false) ?? {}) };
      const written = writtenMarks(view.state)[mark];
      const next = !(pending[mark] ?? written);
      if (next === written) delete pending[mark];
      else pending[mark] = next;
      view.dispatch({ effects: setPending.of(pending) });
      view.focus();
      return;
    }
  }
  if (!view.state.selection.main.empty && unformatSelection(view, mark)) {
    view.focus();
    return;
  }
  if (mergeIntoRun(view, mark)) {
    view.focus();
    return;
  }
  const { from, to } = view.state.selection.main;
  const edit = toggleInline(view.state.doc.toString(), from, to, mark);
  const changes = view.state.changes(edit.changes);
  const selection = edit.select
    ? EditorSelection.range(changes.mapPos(edit.select.from, 1), changes.mapPos(edit.select.to, -1))
    : EditorSelection.cursor(edit.cursor ?? from);
  view.dispatch({ changes, selection, scrollIntoView: true, userEvent: 'input.format' });
  view.focus();
}

/** Whether the selection sits in code (a block or a span), where inline
    formats would be literal characters, not formatting. */
export function selectionInCode(state: EditorState): boolean {
  const { from, to } = state.selection.main;
  ensureSyntaxTree(state, Math.min(state.doc.length, to + 1), 50);
  for (const pos of [from, to]) {
    for (const side of [-1, 1] as const) {
      for (let n: SyntaxNode | null = syntaxTree(state).resolveInner(pos, side); n; n = n.parent) {
        if (n.name === 'FencedCode' || n.name === 'CodeBlock' || n.name === 'InlineCode') {
          return true;
        }
      }
    }
  }
  return false;
}

/** Quote or un-quote the selected lines. */
export function toggleQuote(view: EditorView): void {
  const { from, to } = view.state.selection.main;
  const doc = view.state.doc;
  const first = doc.lineAt(from).number;
  const last = doc.lineAt(to).number;
  const lines: string[] = [];
  for (let n = first; n <= last; n++) lines.push(doc.line(n).text);
  if (lines.every((l) => l.trim() === '')) {
    // Starting a quote on an empty line: the typing goes after the marker.
    const start = doc.line(first).from;
    const insert = lines.map(() => '> ').join('\n');
    view.dispatch({
      changes: { from: start, to: doc.line(last).to, insert },
      selection: EditorSelection.cursor(start + 2),
      userEvent: 'input.format',
    });
    view.focus();
    return;
  }
  const allQuoted = lines.every((l) => /^>\s?/.test(l) || l.trim() === '');
  // Quoting keeps what the lines already are (a heading stays a heading,
  // `> # text`); un-quoting takes one level of `>` off. A blank line inside
  // a quote carries a bare `>`, so the quote stays one block.
  const out = lines.map((l) => {
    if (allQuoted) return l.replace(/^>[ \t]?/, '');
    if (l.trim() === '') return '>';
    return `> ${l}`;
  });
  const start = doc.line(first).from;
  const insert = out.join('\n');
  view.dispatch({
    changes: { from: start, to: doc.line(last).to, insert },
    // Keep the lines selected, so the same button un-quotes them again.
    selection: EditorSelection.range(start, start + insert.length),
    userEvent: 'input.format',
  });
  view.focus();
}

// ---------------------------------------------------------------- links

export interface LinkContext {
  /** The range the link will replace: an existing link, a bare address, or the selection. */
  from: number;
  to: number;
  /** Visible text: the existing label, or the selected text. */
  text: string;
  /** The current target, or '' for a new link. */
  url: string;
  /** True when this edits a `[label](url)` already in the note. */
  existing: boolean;
}

const BLOCK_NOT_PLAIN = new Set(['FencedCode', 'CodeBlock', 'HTMLBlock']);
const INLINE_NOT_PLAIN = new Set(['InlineCode', 'Link', 'Image', 'Autolink', 'HTMLTag']);

/** Whether `pos` is ordinary prose (not inside code, HTML, a link, or a bare URL).
    Delimited inline nodes (`InlineCode`, `Link`, …) only count strictly between
    their opening and closing marks, so typing right before `[link](…)` or right
    after `` `code` `` still gets normal prose typography; a bare `URL` has no
    closing mark, so its trailing edge is still part of the address. */
function isPlainText(state: EditorState, pos: number): boolean {
  ensureSyntaxTree(state, Math.min(state.doc.length, pos + 1), 50);
  for (const side of [-1, 1] as const) {
    let node: SyntaxNode | null = syntaxTree(state).resolveInner(pos, side);
    while (node) {
      if (BLOCK_NOT_PLAIN.has(node.name)) return false;
      if (INLINE_NOT_PLAIN.has(node.name) && node.from < pos && pos < node.to) return false;
      if (node.name === 'URL' && node.from < pos && pos <= node.to) return false;
      node = node.parent;
    }
  }
  return true;
}

function enclosing(state: EditorState, pos: number, side: -1 | 1, name: string) {
  let node: SyntaxNode | null = syntaxTree(state).resolveInner(pos, side);
  while (node && node.name !== name) node = node.parent;
  return node;
}

/** What the link dialog should start from, for the current selection. */
export function linkContext(state: EditorState): LinkContext {
  const sel = state.selection.main;
  const link = enclosing(state, sel.from, 1, 'Link') ?? enclosing(state, sel.head, -1, 'Link');
  if (link) {
    const marks: SyntaxNode[] = [];
    let url = '';
    for (let c = link.firstChild; c; c = c.nextSibling) {
      if (c.name === 'LinkMark') marks.push(c);
      else if (c.name === 'URL') url = state.sliceDoc(c.from, c.to);
    }
    if (marks.length >= 2) {
      return {
        from: link.from,
        to: link.to,
        text: state.sliceDoc(marks[0].to, marks[1].from),
        url,
        existing: true,
      };
    }
  }
  if (sel.empty) {
    const bare = enclosing(state, sel.head, 1, 'URL') ?? enclosing(state, sel.head, -1, 'URL');
    if (bare) {
      const text = state.sliceDoc(bare.from, bare.to);
      return { from: bare.from, to: bare.to, text, url: hrefFor(text) ?? text, existing: false };
    }
  }
  return {
    from: sel.from,
    to: sel.to,
    text: state.sliceDoc(sel.from, sel.to),
    url: '',
    existing: false,
  };
}

const RUN_NODES = new Set(['Emphasis', 'StrongEmphasis', 'Strikethrough', 'InlineCode']);

/** A new link over `from..to` that never cuts a formatted run in half. The
    link takes the selected words (not spaces at its edges); a run whose
    hidden marker the selection stops at or starts after is taken in whole
    (or left out whole); a run the link really cuts through is closed at the
    link's edge and reopened inside it (`_ab_ [_c d_](u)`, never
    `_ab [c d](u)_`, which shows its `_`). A run around the whole link stays.
    Returns the changes and where the link ends. */
export function linkOverRuns(
  state: EditorState,
  from: number,
  to: number,
  href: string
): { changes: { from: number; to?: number; insert: string }[]; end: number } {
  ensureSyntaxTree(state, Math.min(state.doc.length, to + 1), 100);
  const space = (pos: number) => /\s/.test(state.sliceDoc(pos, pos + 1));
  const runs: { from: number; to: number; open: number; close: number; m: string }[] = [];
  syntaxTree(state).iterate({
    from: Math.max(0, from - 1),
    to: Math.min(state.doc.length, to + 1),
    enter: (n) => {
      if (!RUN_NODES.has(n.name)) return;
      const first = n.node.firstChild;
      const last = n.node.lastChild;
      if (!first || !last || first === last || !/Mark$/.test(first.name)) return;
      runs.push({
        from: n.from,
        to: n.to,
        open: first.to,
        close: last.from,
        m: state.sliceDoc(first.from, first.to),
      });
    },
  });
  let a = from;
  let b = to;
  while (a < b && space(a)) a += 1;
  while (b > a && space(b - 1)) b -= 1;
  // Edges sitting on hidden markers move to take the run in whole, or leave it.
  for (const r of runs) {
    if (a > r.from && a <= r.open && r.to <= b) a = r.from;
    if (b >= r.close && b < r.to && r.from >= a) b = r.to;
    if (a >= r.close && a < r.to) a = r.to;
    if (b > r.from && b <= r.open) b = r.from;
  }
  if (b < a) b = a;
  const crossStart = runs
    .filter((r) => r.from < a && a < r.to && r.to <= b)
    .sort((x, y) => y.from - x.from); // innermost first
  const crossEnd = runs
    .filter((r) => a <= r.from && r.from < b && b < r.to)
    .sort((x, y) => y.from - x.from);
  const changes: { from: number; to?: number; insert: string }[] = [];
  // The part of a run left before the link closes before any spaces there;
  // a part that is only spaces loses its opening marker instead.
  for (const r of crossStart) {
    let p = a;
    while (p > r.open && space(p - 1)) p -= 1;
    if (p <= r.open) changes.push({ from: r.from, to: r.open, insert: '' });
    else changes.push({ from: p, insert: r.m });
  }
  const label = state.sliceDoc(a, b);
  const openIn = [...crossStart]
    .reverse()
    .map((r) => r.m)
    .join('');
  const closeIn = crossEnd.map((r) => r.m).join('');
  const inner = label.trim() ? openIn + label + closeIn : href;
  const link = markdownLink(inner, href);
  changes.push({ from: a, to: b, insert: link });
  // The part after the link reopens past any spaces, or loses its close.
  for (const r of [...crossEnd].reverse()) {
    let q = b;
    while (q < r.close && space(q)) q += 1;
    if (q >= r.close) changes.push({ from: r.close, to: r.to, insert: '' });
    else changes.push({ from: q, insert: r.m });
  }
  // Everything before the link shifts it by what the closes before it added.
  const shift = changes
    .slice(0, crossStart.length)
    .reduce((n, c) => n + c.insert.length - ((c.to ?? c.from) - c.from), 0);
  return { changes, end: a + shift + link.length };
}

export function applyLink(view: EditorView, ctx: LinkContext, url: string, text: string): void {
  const href = normalizeHref(url);
  // A selection linked with its text unchanged keeps its formatting whole.
  const edit =
    !ctx.existing && ctx.to > ctx.from && text === ctx.text
      ? linkOverRuns(view.state, ctx.from, ctx.to, href)
      : (() => {
          const insert = markdownLink(text.trim() || href, href);
          return {
            changes: [{ from: ctx.from, to: ctx.to, insert }],
            end: ctx.from + insert.length,
          };
        })();
  view.dispatch({
    changes: edit.changes,
    selection: EditorSelection.cursor(edit.end),
    scrollIntoView: true,
    userEvent: 'input.format',
  });
  view.focus();
}

/** Drop the link, keep its text. */
export function removeLink(view: EditorView, ctx: LinkContext): void {
  view.dispatch({
    changes: { from: ctx.from, to: ctx.to, insert: ctx.text },
    selection: EditorSelection.cursor(ctx.from + ctx.text.length),
    userEvent: 'input.format',
  });
  view.focus();
}

// ---------------------------------------------------------- link hover card

/** What the hover card shows for the link at `pos`: its target, where the
    caret goes to edit it, and the link to remove (a written link only — a
    bare address has no markup to take off). */
export interface LinkCard {
  href: string;
  /** The link's whole range: the card stays up while the pointer is over it. */
  from: number;
  to: number;
  caret: number;
  remove: LinkContext | null;
}

export function linkCardAt(state: EditorState, pos: number): LinkCard | null {
  const tree = syntaxTree(state);
  for (const side of [-1, 1] as const) {
    for (let n: SyntaxNode | null = tree.resolveInner(pos, side); n; n = n.parent) {
      if (n.name === 'Link') {
        const marks: SyntaxNode[] = [];
        let url = '';
        for (let c = n.firstChild; c; c = c.nextSibling) {
          if (c.name === 'LinkMark') marks.push(c);
          else if (c.name === 'URL') url = state.sliceDoc(c.from, c.to);
        }
        if (marks.length < 2 || !url) return null;
        return {
          href: url,
          from: n.from,
          to: n.to,
          caret: marks[0].to,
          remove: {
            from: n.from,
            to: n.to,
            text: state.sliceDoc(marks[0].to, marks[1].from),
            url,
            existing: true,
          },
        };
      }
      if (n.name === 'URL') {
        const p = n.parent?.name;
        // A link's own target is handled by the Link case above.
        if (p === 'Link' || p === 'Image') continue;
        const href = hrefFor(state.sliceDoc(n.from, n.to));
        if (!href) return null;
        return { href, from: n.from, to: n.to, caret: n.from, remove: null };
      }
    }
  }
  return null;
}

/** The card over a hovered link: its target, and Open / Edit / Remove. It
    never takes the editor's focus; the buttons act on the link in place.
    Edit puts the caret in the link and opens the same dialog the shortcut
    does; Remove keeps the label's text. */
export function linkHoverCard(
  onOpenSource?: (sourceId: string) => void,
  onRequestLink?: () => void
): Extension {
  return hoverTooltip(
    (view, pos) => {
      // While text is selected the selection bubble is the surface, not this.
      if (!view.state.selection.main.empty) return null;
      const card = linkCardAt(view.state, pos);
      if (!card) return null;
      const openable =
        /^(https?:|mailto:)/i.test(card.href) ||
        (card.href.startsWith('bacon-source:') && !!onOpenSource);
      return {
        // The whole link, not the hovered character: the card stays while the
        // pointer crosses the link on its way up to the buttons.
        pos: card.from,
        end: card.to,
        above: true,
        arrow: false,
        create: () => {
          const dom = document.createElement('div');
          dom.className = 'cm-link-card';
          dom.setAttribute('role', 'toolbar');
          dom.setAttribute('aria-label', 'Link');
          const icon = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
          icon.setAttribute('viewBox', '0 0 16 16');
          icon.setAttribute('width', '13');
          icon.setAttribute('height', '13');
          icon.setAttribute('fill', 'none');
          icon.setAttribute('stroke', 'currentColor');
          icon.setAttribute('stroke-width', '1.5');
          icon.setAttribute('stroke-linecap', 'round');
          icon.setAttribute('stroke-linejoin', 'round');
          icon.setAttribute('aria-hidden', 'true');
          icon.setAttribute('class', 'cm-link-card-icon');
          const p1 = document.createElementNS('http://www.w3.org/2000/svg', 'path');
          p1.setAttribute('d', 'M6.8 9.2a3.2 3.2 0 0 0 4.5 0l1.8-1.8a3.2 3.2 0 0 0-4.5-4.5L7.5 4');
          const p2 = document.createElementNS('http://www.w3.org/2000/svg', 'path');
          p2.setAttribute(
            'd',
            'M9.2 6.8a3.2 3.2 0 0 0-4.5 0L2.9 8.6a3.2 3.2 0 0 0 4.5 4.5l1.1-1.1'
          );
          icon.appendChild(p1);
          icon.appendChild(p2);
          dom.appendChild(icon);
          const href = document.createElement('span');
          href.className = 'cm-link-card-href';
          href.textContent = card.href.replace(/^mailto:/i, '');
          href.title = card.href;
          dom.appendChild(href);
          const sep = document.createElement('span');
          sep.className = 'cm-link-card-sep';
          sep.setAttribute('aria-hidden', 'true');
          dom.appendChild(sep);
          const actions = document.createElement('div');
          actions.className = 'cm-link-card-actions';
          const button = (label: string, title: string, variant: string, run: () => void) => {
            const b = document.createElement('button');
            b.type = 'button';
            b.className = variant ? `cm-link-card-btn ${variant}` : 'cm-link-card-btn';
            b.textContent = label;
            b.title = title;
            b.setAttribute('aria-label', title);
            // Keep the editor's focus and selection.
            b.addEventListener('mousedown', (e) => e.preventDefault());
            b.addEventListener('click', run);
            actions.appendChild(b);
          };
          if (openable) {
            button('Open', 'Open this link', 'is-open', () => {
              if (card.href.startsWith('bacon-source:')) {
                onOpenSource?.(card.href.slice('bacon-source:'.length));
              } else {
                void ipc.openLink(card.href).catch(() => {});
              }
            });
          }
          button('Edit', 'Edit this link', '', () => {
            view.dispatch({ selection: { anchor: card.caret } });
            onRequestLink?.();
          });
          if (card.remove) {
            const ctx = card.remove;
            button('Remove', 'Remove the link, keep its text', 'is-remove', () =>
              removeLink(view, ctx)
            );
          }
          dom.appendChild(actions);
          return { dom };
        },
      };
    },
    { hoverTime: 350, hideOnChange: true }
  );
}

// ------------------------------------------------------------ citations

export interface CiteContext {
  /** The text to replace (a trailing newline from a triple-click is left out). */
  from: number;
  to: number;
  text: string;
  guess: ReferenceGuess;
  /** End of the line the selection is on (where an entry inserted below goes). */
  lineEnd: number;
}

/** The selection as something to look up: a DOI, an ISBN, or an author-and-title
    line. Null when the selection is not one of those. */
export function citeContext(state: EditorState): CiteContext | null {
  const sel = state.selection.main;
  if (sel.empty) return null;
  const line = state.doc.lineAt(sel.from);
  // Selecting a whole line by triple-click also takes its newline: ignore that.
  const to = sel.to === line.to + 1 && sel.to <= state.doc.length ? line.to : sel.to;
  if (to > line.to) return null; // a selection across lines is not one reference
  const text = state.sliceDoc(sel.from, to);
  const guess = guessReference(text, line.text);
  return guess ? { from: sel.from, to, text, guess, lineEnd: line.to } : null;
}

/** Replace a range (the selection that was cited) with the finished entry. */
export function replaceRange(view: EditorView, from: number, to: number, text: string): void {
  view.dispatch({
    changes: { from, to, insert: text },
    selection: EditorSelection.cursor(from + text.length),
    scrollIntoView: true,
    userEvent: 'input.cite',
  });
  view.focus();
}

/** Put the entry on its own line beneath the line that ends at `lineEnd`. */
export function insertBelow(view: EditorView, lineEnd: number, text: string): void {
  const insert = '\n' + text;
  view.dispatch({
    changes: { from: lineEnd, insert },
    selection: EditorSelection.cursor(lineEnd + insert.length),
    scrollIntoView: true,
    userEvent: 'input.cite',
  });
  view.focus();
}

// ------------------------------------------------------------ auto-links

/** The edit that turns the address ending at `pos` into a link, if there is
    one: `https://x.com` → `[https://x.com](https://x.com)`. Not in code, and
    not inside something that is already a link. */
function pendingLink(state: EditorState, pos: number) {
  const line = state.doc.lineAt(pos);
  const addr = trailingAddress(state.sliceDoc(line.from, pos));
  if (!addr) return null;
  const from = line.from + addr.from;
  const to = line.from + addr.to;
  if (!isPlainText(state, from)) return null;
  return { from, to, insert: markdownLink(state.sliceDoc(from, to), addr.href) };
}

/** Web addresses and email addresses become links as you finish typing them
    (a space or Enter after them) and when one is pasted on its own; pasting
    an address over selected text links that text, as in Slack. */
export const autolink: Extension = [
  EditorView.inputHandler.of((view, from, to, text) => {
    if (text !== ' ' || from !== to) return false;
    if (view.state.selection.ranges.length > 1) return false;
    const change = pendingLink(view.state, from);
    if (!change) return false;
    view.dispatch({
      changes: [change, { from, to, insert: ' ' }],
      selection: EditorSelection.cursor(
        from + (change.insert.length - (change.to - change.from)) + 1
      ),
      userEvent: 'input.type',
    });
    return true;
  }),
  Prec.high(
    keymap.of([
      {
        key: 'Enter',
        run: (view) => {
          const sel = view.state.selection.main;
          if (!sel.empty) return false;
          const change = pendingLink(view.state, sel.head);
          // Convert, then let Enter do its normal job on the updated text.
          if (change) view.dispatch({ changes: change, userEvent: 'input.type' });
          return false;
        },
      },
    ])
  ),
  EditorView.domEventHandlers({
    paste: (event, view) => {
      if (view.state.selection.ranges.length > 1) return false;
      const pasted = event.clipboardData?.getData('text/plain').trim() ?? '';
      const href = hrefFor(pasted);
      if (!href || /\s/.test(pasted)) return false;
      const sel = view.state.selection.main;
      if (!isPlainText(view.state, sel.from)) return false;
      const label = sel.empty ? pasted : view.state.sliceDoc(sel.from, sel.to);
      const insert = markdownLink(label, href);
      event.preventDefault();
      view.dispatch({
        changes: { from: sel.from, to: sel.to, insert },
        selection: EditorSelection.cursor(sel.from + insert.length),
        userEvent: 'input.paste',
      });
      return true;
    },
  }),
];

/** Opening links: a `bacon-source:` link opens that source with a plain
    click; web and email links open in the system's handler with Ctrl/Cmd+click
    (a plain click places the cursor so the text stays editable), or with a
    plain click where the text is read-only. */
export function linkClicks(onOpenSource?: (sourceId: string) => void): Extension {
  return EditorView.domEventHandlers({
    click: (event, view) => {
      const el = (event.target as HTMLElement | null)?.closest?.('[data-href]');
      const href = el?.getAttribute('data-href');
      if (!href) return false;
      if (href.startsWith('bacon-source:')) {
        onOpenSource?.(href.slice('bacon-source:'.length));
        return !!onOpenSource;
      }
      const editable = view.state.facet(EditorView.editable);
      if (editable && !(event.ctrlKey || event.metaKey)) return false;
      if (!/^(https?:|mailto:)/i.test(href)) return false;
      event.preventDefault();
      void ipc.openLink(href).catch(() => {});
      return true;
    },
  });
}

// ------------------------------------------------------------ shortcuts

export interface FormattingActions {
  /** Ordered / bulleted list, code block and the dialogs live outside CodeMirror's text model. */
  list: (ordered: boolean) => void;
  codeBlock: () => void;
  link: () => void;
  comment: () => void;
  /** Look up the selected DOI, ISBN or author-and-title (only when it looks like one). */
  cite: () => void;
}

/** The editor's formatting shortcuts, built from the user's bindings. The
    defaults are Slack's (Ctrl+B, +I, +Shift+X strikethrough, +Shift+C code,
    +Shift+U link, +Shift+7/8/9 lists and quote, +Alt+Shift+C code block);
    comment is Ctrl+Alt+M, as in Google Docs. Rebuilt (in a compartment) when
    the user changes a binding. */
export function formattingKeymap(
  actions: FormattingActions,
  bindings: Record<HotkeyId, string>
): Extension {
  const commands: [HotkeyId, (v: EditorView) => boolean][] = [
    ['bold', (v) => (toggleMark(v, 'bold'), true)],
    ['italic', (v) => (toggleMark(v, 'italic'), true)],
    ['strike', (v) => (toggleMark(v, 'strike'), true)],
    ['code', (v) => (toggleMark(v, 'code'), true)],
    ['link', () => (actions.link(), true)],
    ['ordered', () => (actions.list(true), true)],
    ['bullets', () => (actions.list(false), true)],
    ['quote', (v) => (toggleQuote(v), true)],
    ['codeblock', () => (actions.codeBlock(), true)],
    ['comment', () => (actions.comment(), true)],
    [
      'cite',
      (v) => {
        if (!citeContext(v.state)) return false;
        actions.cite();
        return true;
      },
    ],
  ];
  return Prec.high(
    keymap.of(
      commands.flatMap(([id, run]) => {
        const key = toCodeMirrorKey(bindings[id]);
        return key ? [{ key, run }] : [];
      })
    )
  );
}

// ------------------------------------------------------ selection popup

const setDragging = StateEffect.define<boolean>();

/** True while the mouse button is held, so the popup waits for the drag to end. */
const draggingField = StateField.define<boolean>({
  create: () => false,
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(setDragging)) return effect.value;
    return value;
  },
});

const ICONS = {
  link: '<svg width="15" height="15" viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M6.8 9.2a3 3 0 0 0 4.2 0l2-2a3 3 0 0 0-4.2-4.2l-.8.8M9.2 6.8a3 3 0 0 0-4.2 0l-2 2a3 3 0 0 0 4.2 4.2l.8-.8" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>',
  comment:
    '<svg width="15" height="15" viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M2 3.5A1.5 1.5 0 0 1 3.5 2h9A1.5 1.5 0 0 1 14 3.5v6a1.5 1.5 0 0 1-1.5 1.5H6l-3 2.5V11H3.5A1.5 1.5 0 0 1 2 9.5v-6Z" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/></svg>',
};

interface BubbleButton {
  label: string;
  title: string;
  /** Its shortcut is appended to the title (the user may have changed it). */
  hotkey?: HotkeyId;
  html?: string;
  text?: string;
  className?: string;
  mark?: keyof MarkState;
  /** Only shown while this holds for the current selection. */
  visible?: (state: EditorState) => boolean;
  run: (view: EditorView) => void;
}

/** The truncated toolbar that floats above a selection: bold, italic,
    strikethrough, link and comment — plus Cite when the selection is a DOI,
    an ISBN or an author-and-title line. */
export function selectionBubble(
  actions: {
    link: () => void;
    comment: () => void;
    cite: () => void;
    /** False in the vault: nothing there is shared with the assistant. */
    canComment: () => boolean;
  },
  shortcuts: () => Record<HotkeyId, string>
): Extension {
  const buttons: BubbleButton[] = [
    {
      label: 'Bold',
      title: 'Bold',
      hotkey: 'bold',
      text: 'B',
      className: 'is-bold',
      mark: 'bold',
      // In code these would write literal characters, not formatting.
      visible: (state) => !selectionInCode(state),
      run: (v) => toggleMark(v, 'bold'),
    },
    {
      label: 'Italic',
      title: 'Italic',
      hotkey: 'italic',
      text: 'I',
      className: 'is-italic',
      mark: 'italic',
      visible: (state) => !selectionInCode(state),
      run: (v) => toggleMark(v, 'italic'),
    },
    {
      label: 'Strikethrough',
      title: 'Strikethrough',
      hotkey: 'strike',
      text: 'S',
      className: 'is-strike',
      mark: 'strike',
      visible: (state) => !selectionInCode(state),
      run: (v) => toggleMark(v, 'strike'),
    },
    {
      label: 'Link',
      title: 'Link',
      hotkey: 'link',
      html: ICONS.link,
      mark: 'link',
      visible: (state) => !selectionInCode(state),
      run: () => actions.link(),
    },
    {
      label: 'Comment',
      title: 'Comment',
      hotkey: 'comment',
      html: ICONS.comment,
      visible: () => actions.canComment(),
      run: () => actions.comment(),
    },
    {
      label: 'Create citation',
      title: 'Turn this into a bibliographic entry',
      hotkey: 'cite',
      text: 'Cite',
      className: 'cite-btn',
      visible: (state) => citeContext(state) !== null,
      run: () => actions.cite(),
    },
  ];

  // One `create` function for every tooltip this extension produces, so
  // CodeMirror keeps the same popup (and just moves it) as the selection changes.
  const create = (view: EditorView) => {
    const dom = document.createElement('div');
    dom.className = 'cm-selection-bubble';
    dom.setAttribute('role', 'toolbar');
    dom.setAttribute('aria-label', 'Format selection');
    const els = buttons.map((b, i) => {
      if (i === 3) {
        const sep = document.createElement('span');
        sep.className = 'bubble-sep';
        dom.appendChild(sep);
      }
      const el = document.createElement('button');
      el.type = 'button';
      el.className = `bubble-btn ${b.className ?? ''}`;
      el.setAttribute('aria-label', b.label);
      if (b.html) el.innerHTML = b.html;
      else el.textContent = b.text ?? '';
      // Keep the editor's focus and selection: the click acts on what is selected.
      el.addEventListener('mousedown', (e) => e.preventDefault());
      el.addEventListener('click', () => b.run(view));
      dom.appendChild(el);
      return el;
    });
    const refresh = (state: EditorState) => {
      const marks = activeMarks(state);
      buttons.forEach((b, i) => {
        if (b.visible) els[i].hidden = !b.visible(state);
        els[i].title = b.hotkey ? `${b.title} (${shortcuts()[b.hotkey]})` : b.title;
        const on = b.mark ? marks[b.mark] : false;
        els[i].setAttribute('aria-pressed', String(on));
        els[i].classList.toggle('active', on);
      });
    };
    refresh(view.state);
    return { dom, update: (u: { state: EditorState }) => refresh(u.state) };
  };

  const bubbleFor = (state: EditorState): Tooltip | null => {
    const sel = state.selection.main;
    if (sel.empty || state.field(draggingField)) return null;
    return { pos: sel.from, end: sel.to, above: true, strictSide: true, arrow: false, create };
  };

  const bubbleField = StateField.define<Tooltip | null>({
    create: bubbleFor,
    update(value, tr) {
      if (!tr.docChanged && !tr.selection && !tr.effects.some((e) => e.is(setDragging))) {
        return value;
      }
      return bubbleFor(tr.state);
    },
    provide: (field) => showTooltip.from(field),
  });

  return [
    draggingField,
    bubbleField,
    EditorView.domEventHandlers({
      mousedown: (_event, view) => {
        view.dispatch({ effects: setDragging.of(true) });
        window.addEventListener(
          'mouseup',
          () => view.dispatch({ effects: setDragging.of(false) }),
          {
            once: true,
          }
        );
        return false;
      },
    }),
  ];
}
