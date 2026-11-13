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
  type EditorState,
  type Extension,
} from '@codemirror/state';
import { EditorView, keymap, showTooltip, type Tooltip } from '@codemirror/view';
import { ensureSyntaxTree, syntaxTree } from '@codemirror/language';
import { openUrl } from '@tauri-apps/plugin-opener';
import { toggleInline, type InlineMark } from '@/lib/markdown';
import { hrefFor, markdownLink, normalizeHref, trailingAddress } from '@/lib/linkify';
import { guessReference, type ReferenceGuess } from '@/lib/reference';
import type { HotkeyId } from '@/lib/hotkeys';
import { toCodeMirrorKey } from '@/lib/shortcut';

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

/** Which formats the selection (or the cursor) is inside. A format counts
    only if both ends are inside it, so typing at its very edge reads as
    outside, matching where the text would land. */
export function activeMarks(state: EditorState): MarkState {
  const { from, to, empty, head } = state.selection.main;
  const a = ancestorNames(state, empty ? head : from, 1);
  const b = ancestorNames(state, empty ? head : to, -1);
  const out = { ...NO_MARKS };
  for (const key of Object.keys(NODE_FOR_MARK) as (keyof MarkState)[]) {
    out[key] = a.has(NODE_FOR_MARK[key]) && b.has(NODE_FOR_MARK[key]);
  }
  return out;
}

export function toggleMark(view: EditorView, mark: InlineMark): void {
  const { from, to } = view.state.selection.main;
  const edit = toggleInline(view.state.doc.toString(), from, to, mark);
  const changes = view.state.changes(edit.changes);
  const selection = edit.select
    ? EditorSelection.range(changes.mapPos(edit.select.from, 1), changes.mapPos(edit.select.to, -1))
    : EditorSelection.cursor(edit.cursor ?? from);
  view.dispatch({ changes, selection, scrollIntoView: true, userEvent: 'input.format' });
  view.focus();
}

/** Quote or un-quote the selected lines. */
export function toggleQuote(view: EditorView): void {
  const { from, to } = view.state.selection.main;
  const doc = view.state.doc;
  const first = doc.lineAt(from).number;
  const last = doc.lineAt(to).number;
  const lines: string[] = [];
  for (let n = first; n <= last; n++) lines.push(doc.line(n).text);
  const allQuoted = lines.every((l) => /^>\s?/.test(l) || l.trim() === '');
  const out = lines.map((l) => {
    if (l.trim() === '') return l;
    const bare = l.replace(/^(#{1,6}\s+|>\s?|[-*+]\s+|\d+\.\s+)/, '');
    return allQuoted ? bare : `> ${bare}`;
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

const NOT_PLAIN = new Set([
  'InlineCode',
  'FencedCode',
  'CodeBlock',
  'CodeText',
  'Link',
  'Image',
  'Autolink',
  'HTMLTag',
  'HTMLBlock',
]);

/** Whether `pos` is ordinary text (not code, not already part of a link). */
function isPlainText(state: EditorState, pos: number): boolean {
  ensureSyntaxTree(state, Math.min(state.doc.length, pos + 1), 50);
  for (const side of [-1, 1] as const) {
    for (const name of ancestorNames(state, pos, side)) {
      if (NOT_PLAIN.has(name)) return false;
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

export function applyLink(view: EditorView, ctx: LinkContext, url: string, text: string): void {
  const href = normalizeHref(url);
  const insert = markdownLink(text.trim() || href, href);
  view.dispatch({
    changes: { from: ctx.from, to: ctx.to, insert },
    selection: EditorSelection.cursor(ctx.from + insert.length),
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
      void openUrl(href).catch(() => {});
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
      run: (v) => toggleMark(v, 'bold'),
    },
    {
      label: 'Italic',
      title: 'Italic',
      hotkey: 'italic',
      text: 'I',
      className: 'is-italic',
      mark: 'italic',
      run: (v) => toggleMark(v, 'italic'),
    },
    {
      label: 'Strikethrough',
      title: 'Strikethrough',
      hotkey: 'strike',
      text: 'S',
      className: 'is-strike',
      mark: 'strike',
      run: (v) => toggleMark(v, 'strike'),
    },
    {
      label: 'Link',
      title: 'Link',
      hotkey: 'link',
      html: ICONS.link,
      mark: 'link',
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
