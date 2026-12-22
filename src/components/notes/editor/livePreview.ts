import { syntaxTree } from '@codemirror/language';
import {
  Decoration,
  EditorView,
  ViewPlugin,
  ViewUpdate,
  WidgetType,
  type DecorationSet,
} from '@codemirror/view';
import type { Range, Text } from '@codemirror/state';

type SyntaxNode = ReturnType<ReturnType<typeof syntaxTree>['resolveInner']>;
import { hrefFor } from '@/lib/linkify';
import { DEF_MARK } from '@/lib/footnotes';
import { decodeEntity } from '@/lib/entities';
import { imageKind, imageLabel, knownImage, loadImage } from '@/lib/images';
import { drawnTag } from '@/lib/runs';
import { linkTarget } from './wholeRuns';

interface Pending {
  from: number;
  to: number;
  deco: Decoration;
  /** A whole line's decoration, which covers no text of its own. */
  line?: boolean;
}

const HEADING_NODES = new Set([
  'ATXHeading1',
  'ATXHeading2',
  'ATXHeading3',
  'ATXHeading4',
  'ATXHeading5',
  'ATXHeading6',
]);

/// A real bullet glyph for unordered list markers, so `*`, `-` and `+`
/// all render identically to a list made from the toolbar.
class BulletWidget extends WidgetType {
  toDOM(): HTMLElement {
    const span = document.createElement('span');
    span.className = 'cm-bullet';
    span.textContent = '•';
    span.setAttribute('aria-hidden', 'true');
    return span;
  }

  // Stateless: every bullet is the same, so CodeMirror keeps the existing DOM
  // node across rebuilds instead of recreating it.
  eq(): boolean {
    return true;
  }

  ignoreEvent(): boolean {
    return false;
  }
}

/// An ordered list's number, as a fixed-width box so every item's text
/// starts at the same place (and wrapped lines line up under it).
class NumberWidget extends WidgetType {
  constructor(readonly label: string) {
    super();
  }

  toDOM(): HTMLElement {
    const span = document.createElement('span');
    span.className = 'cm-list-number';
    span.textContent = this.label;
    span.setAttribute('aria-hidden', 'true');
    return span;
  }

  eq(other: NumberWidget): boolean {
    return other.label === this.label;
  }

  ignoreEvent(): boolean {
    return false;
  }
}

/// The opening fence of a code block, drawn as a small language label in
/// place of the invisible ` ``` `. A click turns it into an input whose value
/// is written back to the fence's info string.
class FenceWidget extends WidgetType {
  constructor(
    readonly lang: string,
    readonly info: { from: number; to: number } | null,
    /** Where a language goes when the fence has none: right after the ```. */
    readonly insertAt: number
  ) {
    super();
  }

  toDOM(view: EditorView): HTMLElement {
    const editable = view.state.facet(EditorView.editable);
    const label = document.createElement('span');
    label.className = editable ? 'cm-code-label' : 'cm-code-label cm-code-label-static';
    label.textContent = this.lang || 'code';
    label.title = editable
      ? this.lang
        ? 'Code language (click to change)'
        : 'Add a code language'
      : this.lang
        ? `${this.lang} code block`
        : 'Code block';
    if (editable) {
      label.setAttribute('role', 'button');
      label.tabIndex = 0;
      label.setAttribute('aria-label', label.title);
      // Keep the editor's focus: the click opens the language input instead.
      label.addEventListener('mousedown', (e) => e.preventDefault());
      label.addEventListener('click', () => this.edit(view, label));
      label.addEventListener('keydown', (e) => {
        if (e.key === 'Tab') {
          // Tab stays in the editor (where it indents), never leaves it here.
          e.preventDefault();
          e.stopPropagation();
          view.focus();
          return;
        }
        if (e.key !== 'Enter' && e.key !== ' ') return;
        e.preventDefault();
        e.stopPropagation();
        this.edit(view, label);
      });
    }
    return label;
  }

  eq(other: FenceWidget): boolean {
    return (
      other.lang === this.lang &&
      other.info?.from === this.info?.from &&
      other.info?.to === this.info?.to &&
      other.insertAt === this.insertAt
    );
  }

  ignoreEvent(): boolean {
    return true;
  }

  private edit(view: EditorView, label: HTMLElement) {
    const input = document.createElement('input');
    input.className = 'cm-code-lang';
    input.value = this.lang;
    input.placeholder = 'language';
    input.setAttribute('aria-label', 'Code language');
    label.replaceWith(input);
    input.focus();
    input.select();
    let done = false;
    const finish = (save: boolean) => {
      if (done) return;
      done = true;
      const value = input.value.trim().replace(/\s+/g, '');
      if (!save || value === this.lang) {
        input.replaceWith(label);
        view.focus();
        return;
      }
      const from = this.info?.from ?? this.insertAt;
      const to = this.info?.to ?? this.insertAt;
      view.dispatch({
        changes: { from, to, insert: value },
        userEvent: 'input.format',
      });
      view.focus();
    };
    input.addEventListener('mousedown', (e) => e.stopPropagation());
    input.addEventListener('input', (e) => e.stopPropagation());
    input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === 'Enter' || e.key === 'Tab') {
        e.preventDefault();
        finish(true);
      } else if (e.key === 'Escape') {
        e.preventDefault();
        finish(false);
      }
    });
    input.addEventListener('blur', () => finish(true));
  }
}

/// A footnote reference (`[^1]`): a superscript chip. A click jumps to the
/// definition's line, as following a footnote does in a reader.
class FootnoteRefWidget extends WidgetType {
  constructor(readonly label: string) {
    super();
  }

  toDOM(view: EditorView): HTMLElement {
    const sup = document.createElement('sup');
    sup.className = 'cm-footnote-ref';
    sup.textContent = this.label;
    sup.title = `Footnote ${this.label} (click to go to it)`;
    sup.setAttribute('role', 'link');
    sup.setAttribute('aria-label', sup.title);
    sup.addEventListener('mousedown', (e) => e.preventDefault());
    sup.addEventListener('click', () => {
      const doc = view.state.doc;
      for (let n = 1; n <= doc.lines; n++) {
        const line = doc.line(n);
        const m = DEF_MARK.exec(line.text);
        if (m && m[1] === this.label) {
          view.dispatch({
            selection: { anchor: line.from + m[0].length },
            effects: EditorView.scrollIntoView(line.from, { y: 'center' }),
          });
          view.focus();
          return;
        }
      }
    });
    return sup;
  }

  eq(other: FootnoteRefWidget): boolean {
    return other.label === this.label;
  }

  ignoreEvent(): boolean {
    return true;
  }
}

/// A definition's `[^label]:` marker, drawn as a muted label so the line
/// reads as the note itself, not as markup.
class FootnoteLabelWidget extends WidgetType {
  constructor(readonly label: string) {
    super();
  }

  toDOM(): HTMLElement {
    const span = document.createElement('span');
    span.className = 'cm-footnote-label';
    span.textContent = this.label;
    span.setAttribute('aria-hidden', 'true');
    return span;
  }

  eq(other: FootnoteLabelWidget): boolean {
    return other.label === this.label;
  }

  ignoreEvent(): boolean {
    return false;
  }
}

/// A GFM task box (`[ ]` / `[x]`): a real checkbox, toggled by a click.
class TaskWidget extends WidgetType {
  constructor(
    readonly checked: boolean,
    readonly at: number
  ) {
    super();
  }

  toDOM(view: EditorView): HTMLElement {
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.className = 'cm-task';
    box.checked = this.checked;
    box.disabled = !view.state.facet(EditorView.editable);
    box.addEventListener('mousedown', (e) => e.preventDefault());
    box.addEventListener('click', (e) => {
      e.preventDefault();
      view.dispatch({
        changes: { from: this.at + 1, to: this.at + 2, insert: this.checked ? ' ' : 'x' },
        userEvent: 'input.format',
      });
    });
    return box;
  }

  eq(other: TaskWidget): boolean {
    return other.checked === this.checked && other.at === this.at;
  }

  ignoreEvent(): boolean {
    return true;
  }
}

/// A character written as a code (`&nbsp;`), or a line break written as a
/// tag (`<br>`): drawn as what it stands for.
class TextWidget extends WidgetType {
  constructor(readonly text: string) {
    super();
  }

  toDOM(): HTMLElement {
    const span = document.createElement('span');
    if (this.text === '\n') span.appendChild(document.createElement('br'));
    else span.textContent = this.text;
    return span;
  }

  get lineBreaks(): number {
    return this.text === '\n' ? 1 : 0;
  }

  eq(other: TextWidget): boolean {
    return other.text === this.text;
  }

  ignoreEvent(): boolean {
    return false;
  }
}

/// A link with no words of its own (`[](address)`): its address.
class AddressWidget extends WidgetType {
  constructor(readonly href: string) {
    super();
  }

  toDOM(): HTMLElement {
    const span = document.createElement('span');
    span.className = 'cm-link-label';
    span.dataset.href = this.href;
    span.textContent = this.href;
    return span;
  }

  eq(other: AddressWidget): boolean {
    return other.href === this.href;
  }

  ignoreEvent(): boolean {
    return false;
  }
}

/// A picture. One kept by Bacon shows by itself; one on the web is a button
/// that fetches it, so opening a note asks no site for anything.
class ImageWidget extends WidgetType {
  constructor(
    readonly src: string,
    readonly alt: string
  ) {
    super();
  }

  toDOM(view: EditorView): HTMLElement {
    const box = document.createElement('span');
    box.className = 'cm-image';
    const show = (url: string) => {
      const img = document.createElement('img');
      img.src = url;
      img.alt = this.alt;
      if (this.alt) img.title = this.alt;
      img.addEventListener('load', () => view.requestMeasure());
      box.replaceChildren(img);
    };
    const note = (text: string) => {
      const span = document.createElement('span');
      span.className = 'cm-image-missing';
      span.textContent = text;
      box.replaceChildren(span);
    };
    const load = () => {
      loadImage(this.src).then(show, (e: unknown) => {
        note(`${this.alt.trim() || 'Picture'} (${String(e)})`);
        view.requestMeasure();
      });
    };
    const known = knownImage(this.src);
    const kind = imageKind(this.src);
    if (known) show(known);
    else if (kind === 'web') {
      const button = document.createElement('button');
      button.type = 'button';
      button.className = 'cm-image-show';
      button.textContent = imageLabel(this.alt, this.src);
      button.addEventListener('mousedown', (e) => e.preventDefault());
      button.addEventListener('click', (e) => {
        e.preventDefault();
        load();
      });
      box.replaceChildren(button);
    } else {
      note(imageLabel(this.alt, this.src));
      if (kind === 'own') load();
    }
    return box;
  }

  eq(other: ImageWidget): boolean {
    return other.src === this.src && other.alt === this.alt;
  }

  ignoreEvent(event: Event): boolean {
    return (event.target as HTMLElement | null)?.tagName === 'BUTTON';
  }
}

/** How each HTML tag that imported text may hold is drawn. */
const TAG_CLASSES: Record<string, string> = {
  b: 'cm-strong',
  strong: 'cm-strong',
  i: 'cm-emphasis',
  em: 'cm-emphasis',
  s: 'cm-strike',
  del: 'cm-strike',
  strike: 'cm-strike',
  sub: 'cm-tag-sub',
  sup: 'cm-tag-sup',
  u: 'cm-tag-u',
  ins: 'cm-tag-u',
  mark: 'cm-tag-mark',
  small: 'cm-tag-small',
  kbd: 'cm-tag-kbd',
};

/** Widths (em) of the list marker boxes: the text's hanging indent. */
const BULLET_WIDTH = 1.25;
function numberWidth(label: string): number {
  return Math.max(BULLET_WIDTH, 0.55 * label.length + 0.5);
}

/** A line made only of a list marker (`- `) that the parser did not take as
    a list: an empty item right under a paragraph (a `-` there underlines the
    paragraph as a heading, a `*` continues it). It is shown as the bullet it
    is about to be. */
const LONE_BULLET = /^(\s*)([-*+])(\s+)$/;

/** The hover hint for a link: where it goes, and how to follow it. */
function linkTitle(href: string): string {
  return href.startsWith('bacon-source:') ? 'Open source' : `${href} (Ctrl+click to open)`;
}

/** The tag that closes an opening one, among what follows it in its text. */
function closingTag(doc: Text, open: SyntaxNode, name: string): SyntaxNode | null {
  let depth = 0;
  for (let n = open.nextSibling; n; n = n.nextSibling) {
    if (n.name !== 'HTMLTag') continue;
    const tag = drawnTag(doc.sliceString(n.from, n.to));
    if (tag?.name !== name) continue;
    if (tag.kind === 'open') depth += 1;
    else if (depth === 0) return n;
    else depth -= 1;
  }
  return null;
}

function build(view: EditorView): DecorationSet {
  const { state } = view;
  const doc = state.doc;
  const head = state.selection.main.head;
  // In a read-only viewer there is no editing cursor, so every marker is
  // hidden and the content reads as formatted text.
  const readOnly = !view.state.facet(EditorView.editable);
  const ranges: Pending[] = [];
  const lineClasses = new Map<number, Set<string>>();

  // Lines inside a list: their nesting depth and the width of their item's
  // marker, so wrapped text hangs under the text and not under the bullet.
  const listLines = new Map<number, { depth: number; marker: number }>();
  const setListLine = (n: number, depth: number, marker: number) => {
    if (lazyLines.has(n)) return;
    const cur = listLines.get(n);
    if (!cur || cur.depth <= depth) listLines.set(n, { depth, marker });
  };
  // Lines markdown counts in a list item but that the reader sees as the
  // paragraph after the list (see the ListItem case), and each top-level
  // list's line span.
  const lazyLines = new Set<number>();
  const topLists: { first: number; last: number }[] = [];
  // Each numbered list's items, read once however many of them are drawn.
  const numbered = new Map<number, { number: Map<number, number>; widest: number }>();
  const numberedList = (list: SyntaxNode) => {
    let known = numbered.get(list.from);
    if (!known) {
      const number = new Map<number, number>();
      let next: number | null = null;
      let widest = 1;
      let above = 0;
      for (let c = list.firstChild; c; c = c.nextSibling) {
        const m = c.firstChild;
        if (m?.name !== 'ListMark') continue;
        const line = doc.lineAt(m.from);
        // A paragraph between two items (flush left, so not part of either to
        // the reader) ends the list: the item after it starts another.
        if (next !== null && line.number > above + 1) {
          const before = doc.line(line.number - 1).text;
          if (/^\S/.test(before) && m.from === line.from) next = null;
        }
        if (next === null) {
          const start = parseInt(doc.sliceString(m.from, m.to), 10);
          next = Number.isFinite(start) ? start : 1;
        }
        number.set(m.from, next);
        widest = Math.max(widest, next);
        next += 1;
        above = line.number;
      }
      known = { number, widest };
      numbered.set(list.from, known);
    }
    return known;
  };

  const addLineClass = (from: number, to: number, cls: string) => {
    const first = doc.lineAt(from).number;
    const last = doc.lineAt(Math.max(from, to - 1)).number;
    for (let n = first; n <= last; n++) {
      const set = lineClasses.get(n) ?? new Set<string>();
      set.add(cls);
      lineClasses.set(n, set);
    }
  };

  // Per-line attributes (spellcheck off in code), merged into the line's
  // decoration below.
  const lineAttrs = new Map<number, Record<string, string>>();
  const addLineAttr = (from: number, to: number, attrs: Record<string, string>) => {
    const first = doc.lineAt(from).number;
    const last = doc.lineAt(Math.max(from, to - 1)).number;
    for (let n = first; n <= last; n++) {
      lineAttrs.set(n, { ...lineAttrs.get(n), ...attrs });
    }
  };

  // Block markers (# for headings, > for quotes, a rule's ---) stay hidden
  // when the caret is merely on their line: revealing them there shifted the
  // line's text sideways on every click. They show only once the caret is
  // inside the marker itself (e.g. after deleting the space that follows it).
  const hide = (from: number, to: number) => {
    if (to > from && (readOnly || !(head > from && head < to))) {
      ranges.push({ from, to, deco: Decoration.replace({}) });
    }
  };

  // Emphasis markers are hidden even on the cursor line: the bold/italic
  // styling carries the meaning, the raw * / ** never shows.
  const hideAlways = (from: number, to: number) => {
    if (to > from) {
      ranges.push({ from, to, deco: Decoration.replace({}) });
    }
  };

  for (const { from, to } of view.visibleRanges) {
    syntaxTree(state).iterate({
      from: Math.max(0, from - 2000),
      to: Math.min(doc.length, to + 2000),
      enter: (node) => {
        const name = node.name;
        if (HEADING_NODES.has(name)) {
          const level = Number(name.slice(-1));
          addLineClass(node.from, node.to, `cm-heading cm-heading${level}`);
        } else if (name === 'HeaderMark') {
          // A row of `-` or `=` under a line makes it a heading, in imported
          // text (typed ones are kept literal): the row itself is not drawn. A
          // single one is a dash, or a list being started (a bullet, below).
          const over = node.node.parent;
          if (over?.name.startsWith('SetextHeading')) {
            if (node.to - node.from < 2) return;
            const text = doc.lineAt(node.from).from - 1;
            addLineClass(over.from, text, `cm-heading cm-heading${over.name.slice(-1)}`);
            addLineClass(node.from, node.to, 'cm-no-row');
            hideAlways(node.from, node.to);
            return;
          }
          // The # and the space after it, so the heading text does not start
          // indented.
          const end = doc.sliceString(node.to, node.to + 1) === ' ' ? node.to + 1 : node.to;
          hide(node.from, end);
        } else if (name === 'StrongEmphasis') {
          ranges.push({
            from: node.from,
            to: node.to,
            deco: Decoration.mark({ class: 'cm-strong' }),
          });
        } else if (name === 'Emphasis') {
          ranges.push({
            from: node.from,
            to: node.to,
            deco: Decoration.mark({ class: 'cm-emphasis' }),
          });
        } else if (name === 'EmphasisMark') {
          hideAlways(node.from, node.to);
        } else if (name === 'InlineCode') {
          ranges.push({
            from: node.from,
            to: node.to,
            deco: Decoration.mark({
              class: 'cm-inline-code',
              attributes: { spellcheck: 'false' },
            }),
          });
        } else if (name === 'CodeMark') {
          // Inline backticks and a code block's closing fence: the code
          // styling is the signal, the markup never shows. An opening fence
          // is drawn as the block's language label instead (below).
          const parent = node.node.parent;
          if (!(parent?.name === 'FencedCode' && parent.firstChild?.from === node.from)) {
            hideAlways(node.from, node.to);
            if (parent?.name === 'FencedCode') addLineClass(node.from, node.to, 'cm-fence-end');
          }
        } else if (name === 'Entity') {
          const text = decodeEntity(doc.sliceString(node.from, node.to));
          if (text !== null) {
            ranges.push({
              from: node.from,
              to: node.to,
              deco: Decoration.replace({ widget: new TextWidget(text) }),
            });
          }
        } else if (name === 'HTMLTag') {
          const tag = drawnTag(doc.sliceString(node.from, node.to));
          if (tag?.kind === 'void') {
            ranges.push({
              from: node.from,
              to: node.to,
              deco: Decoration.replace({ widget: new TextWidget(tag.name === 'br' ? '\n' : '') }),
            });
          } else if (tag?.kind === 'open') {
            const close = closingTag(doc, node.node, tag.name);
            if (!close) return;
            hideAlways(node.from, node.to);
            ranges.push({
              from: node.to,
              to: close.from,
              deco: Decoration.mark({ class: TAG_CLASSES[tag.name] ?? '' }),
            });
            hideAlways(close.from, close.to);
          }
        } else if (name === 'HardBreak') {
          // A `\` at the end of a line: markdown's own line break.
          if (doc.sliceString(node.from, node.from + 1) === '\\') {
            hideAlways(node.from, node.from + 1);
          }
        } else if (name === 'LinkReference') {
          addLineClass(node.from, node.to, 'cm-link-def');
        } else if (name === 'CodeInfo') {
          hideAlways(node.from, node.to);
        } else if (name === 'Escape') {
          // `\*`: the backslash that keeps a character literal.
          hideAlways(node.from, node.from + 1);
        } else if (name === 'TaskMarker') {
          const checked = /x/i.test(doc.sliceString(node.from, node.to));
          // With the space after it: the box brings its own.
          const end = doc.sliceString(node.to, node.to + 1) === ' ' ? node.to + 1 : node.to;
          ranges.push({
            from: node.from,
            to: end,
            deco: Decoration.replace({ widget: new TaskWidget(checked, node.from) }),
          });
        } else if (name === 'FootnoteReference') {
          const label = doc.sliceString(node.from + 2, node.to - 1);
          ranges.push({
            from: node.from,
            to: node.to,
            deco: Decoration.replace({ widget: new FootnoteRefWidget(label) }),
          });
        } else if (name === 'FootnoteDefinition') {
          addLineClass(node.from, node.to, 'cm-footnote-def');
        } else if (name === 'FootnoteMark') {
          const m = DEF_MARK.exec(doc.sliceString(node.from, node.to));
          ranges.push({
            from: node.from,
            to: node.to,
            deco: Decoration.replace({ widget: new FootnoteLabelWidget(m?.[1] ?? '') }),
          });
        } else if (name === 'Paragraph' && node.node.parent?.name === 'Document') {
          // Lines split by a single line break (no blank line between) get
          // paragraph spacing, so text typed with one Enter reads as separate
          // paragraphs. A blank line already spaces itself.
          const first = doc.lineAt(node.from).number;
          const last = doc.lineAt(node.to).number;
          for (let n = first; n < last; n++) {
            const line = doc.line(n);
            addLineClass(line.from, line.to, 'cm-para-gap');
          }
        } else if (name === 'FencedCode' || name === 'CodeBlock') {
          addLineClass(node.from, node.to, 'cm-codeblock');
          addLineAttr(node.from, node.to, { spellcheck: 'false' });
          // The opening fence line is never blank: a small label carrying the
          // language stands in place of the ``` (a click edits the language).
          const open = node.node.firstChild;
          if (open && open.name === 'CodeMark') {
            const info = open.nextSibling;
            const lang =
              info && info.name === 'CodeInfo' ? doc.sliceString(info.from, info.to).trim() : '';
            ranges.push({
              from: open.from,
              to: open.to,
              deco: Decoration.replace({
                widget: new FenceWidget(
                  lang,
                  info && info.name === 'CodeInfo' ? { from: info.from, to: info.to } : null,
                  open.to
                ),
              }),
            });
          }
        } else if (name === 'Blockquote') {
          // Only the lines that carry a `>`: a line right under a quote with
          // none is, to the reader, an ordinary paragraph (markdown reads it
          // as "lazily" continuing the quote).
          const last = doc.lineAt(Math.max(node.from, node.to - 1)).number;
          for (let n = doc.lineAt(node.from).number; n <= last; n++) {
            const line = doc.line(n);
            if (/^\s{0,3}>/.test(line.text)) addLineClass(line.from, line.to, 'cm-quote');
            else if (line.text.trim() !== '' && n < last) {
              addLineClass(line.from, line.to, 'cm-para-gap');
            }
          }
        } else if (name === 'QuoteMark') {
          // The > and the space after it, so quoted text does not start indented.
          const end = doc.sliceString(node.to, node.to + 1) === ' ' ? node.to + 1 : node.to;
          hide(node.from, end);
        } else if (name === 'BulletList' || name === 'OrderedList') {
          // Room after a list's last item line (placed once every item is
          // known, below), before whatever follows it.
          if (node.node.parent?.name !== 'ListItem') {
            topLists.push({
              first: doc.lineAt(node.from).number,
              last: doc.lineAt(Math.max(node.from, node.to - 1)).number,
            });
          }
        } else if (name === 'ListItem') {
          const item = node.node;
          const mark = item.firstChild;
          if (!mark || mark.name !== 'ListMark') return;
          let depth = 0;
          for (let p = item.parent; p; p = p.parent) {
            if (p.name === 'BulletList' || p.name === 'OrderedList') depth += 1;
          }
          const ordered = item.parent?.name === 'OrderedList';
          // A task item shows its checkbox alone — no bullet beside it. (GFM wraps
          // a task item's content in a `Task` node carrying the TaskMarker.)
          const isTask = item.getChild('Task') !== null;
          // A list is numbered from its first item, sequentially: the numbers
          // written on the later items are ignored by markdown, and so are
          // they here (the export numbers them the same way). Every number
          // gets the box of the list's widest one, so the text lines up.
          let width = BULLET_WIDTH;
          let numberLabel = doc.sliceString(mark.from, mark.to);
          if (ordered && item.parent) {
            const { number, widest } = numberedList(item.parent);
            numberLabel = String(number.get(mark.from) ?? 1) + numberLabel.slice(-1);
            width = Math.max(BULLET_WIDTH, numberWidth(String(widest)));
          }
          const markLine = doc.lineAt(mark.from);
          const lastLine = doc.lineAt(Math.max(mark.from, item.to - 1));
          // Where the item's text starts: lines indented less than that are
          // "lazy" — markdown counts them in the item, but they were typed
          // as the paragraph after the list and read as one.
          const textColumn =
            mark.to - markLine.from + (doc.sliceString(mark.to, mark.to + 1) === ' ' ? 1 : 0);
          for (let n = markLine.number; n <= lastLine.number; n++) {
            const line = doc.line(n);
            const indent = line.text.length - line.text.trimStart().length;
            if (n > markLine.number && line.text.trim() !== '' && indent < textColumn) {
              lazyLines.add(n);
              if (n < lastLine.number) addLineClass(line.from, line.to, 'cm-para-gap');
              continue;
            }
            setListLine(n, depth, width);
            // A continuation line has no marker to hang: it starts at the
            // item's text column like the item's wrapped lines.
            // (A nested item's own first line starts with its marker.)
            if (n > markLine.number && !/^\s*([-+*]|\d{1,9}[.)])(\s|$)/.test(line.text)) {
              addLineClass(line.from, line.to, 'cm-list-cont');
            }
            // Indentation in the text is replaced by the line's own padding.
            const lead = line.text.length - line.text.trimStart().length;
            const leadEnd =
              n === markLine.number ? Math.min(line.from + lead, mark.from) : line.from + lead;
            if (leadEnd > line.from) hideAlways(line.from, leadEnd);
          }
          // The marker and the space after it become one fixed-width box.
          const end = doc.sliceString(mark.to, mark.to + 1) === ' ' ? mark.to + 1 : mark.to;
          const widget = ordered
            ? new NumberWidget(numberLabel)
            : isTask
              ? null
              : new BulletWidget();
          ranges.push({
            from: mark.from,
            to: end,
            deco: Decoration.replace(widget ? { widget } : {}),
          });
        } else if (name === 'HorizontalRule') {
          addLineClass(node.from, node.to, 'cm-hr');
          hide(node.from, node.to);
        } else if (name === 'Strikethrough') {
          ranges.push({
            from: node.from,
            to: node.to,
            deco: Decoration.mark({ class: 'cm-strike' }),
          });
        } else if (name === 'StrikethroughMark') {
          hideAlways(node.from, node.to);
        } else if (name === 'Link' || name === 'Image') {
          // [label](target): the label shows as a link and the brackets and
          // target stay hidden, even with the caret in the label (showing them
          // made the line jump). The link dialog edits the target.
          const marks: { from: number; to: number }[] = [];
          let child = node.node.firstChild;
          let target = '';
          while (child) {
            if (child.name === 'LinkMark') marks.push({ from: child.from, to: child.to });
            else if (child.name === 'URL') target = doc.sliceString(child.from, child.to);
            else if (child.name === 'LinkLabel' && !target) {
              target = linkTarget(doc, doc.sliceString(child.from + 1, child.to - 1)) ?? '';
            }
            child = child.nextSibling;
          }
          if (marks.length >= 2 && target && (name === 'Image' || marks[0].to >= marks[1].from)) {
            const label = doc.sliceString(marks[0].to, marks[1].from);
            ranges.push({
              from: node.from,
              to: node.to,
              deco: Decoration.replace({
                widget:
                  name === 'Image' ? new ImageWidget(target, label) : new AddressWidget(target),
              }),
            });
            return false;
          }
          if (marks.length >= 2 && target) {
            const open = marks[0];
            const close = marks[1];
            ranges.push({
              from: open.to,
              to: close.from,
              deco: Decoration.mark({
                class: 'cm-link-label',
                attributes: {
                  'data-href': target,
                  // While editing, the hover card shows the target; a native
                  // title tooltip would only double it.
                  ...(readOnly ? { title: linkTitle(target) } : {}),
                  spellcheck: 'false',
                },
              }),
            });
            hideAlways(open.from, open.to);
            hideAlways(close.from, node.to);
          }
        } else if (name === 'LinkMark' && node.node.parent?.name === 'Autolink') {
          // The < > around an autolink.
          hideAlways(node.from, node.to);
        } else if (name === 'URL') {
          // A bare address or email, or the target of an <autolink>: a link too.
          const parent = node.node.parent?.name;
          if (parent !== 'Link' && parent !== 'Image') {
            const text = doc.sliceString(node.from, node.to);
            const href = hrefFor(text);
            if (href) {
              ranges.push({
                from: node.from,
                to: node.to,
                deco: Decoration.mark({
                  class: 'cm-link-label',
                  attributes: {
                    'data-href': href,
                    ...(readOnly ? { title: linkTitle(href) } : {}),
                    spellcheck: 'false',
                  },
                }),
              });
            }
          }
        } else if (name === 'TableRow' || name === 'TableHeader') {
          addLineClass(node.from, node.to, 'cm-table-line');
        }
      },
    });
  }

  // Each list's closing space goes under its last item line, not under a
  // lazy paragraph after it.
  for (const list of topLists) {
    for (let n = list.last; n >= list.first; n--) {
      if (listLines.has(n)) {
        const line = doc.line(n);
        addLineClass(line.from, line.to, 'cm-list-end');
        break;
      }
    }
  }

  // `- ` alone on a line the parser did not make a list (see LONE_BULLET).
  for (const { from, to } of view.visibleRanges) {
    const last = doc.lineAt(to).number;
    for (let n = doc.lineAt(from).number; n <= last; n++) {
      const line = doc.line(n);
      const m = LONE_BULLET.exec(line.text);
      if (!m || listLines.has(n)) continue;
      let inCode = false;
      for (
        let p: SyntaxNode | null = syntaxTree(state).resolveInner(line.from + m[1].length, 1);
        p;
        p = p.parent
      ) {
        if (p.name === 'FencedCode' || p.name === 'CodeBlock' || p.name === 'Table') inCode = true;
      }
      if (inCode) continue;
      setListLine(n, 1, BULLET_WIDTH);
      addLineClass(line.from, line.to, 'cm-list-end');
      if (m[1].length > 0) hideAlways(line.from, line.from + m[1].length);
      const start = line.from + m[1].length;
      ranges.push({
        from: start,
        to: start + 2,
        deco: Decoration.replace({ widget: new BulletWidget() }),
      });
    }
  }

  for (const lineNumber of listLines.keys()) {
    const classes = lineClasses.get(lineNumber) ?? new Set<string>();
    classes.add('cm-list-line');
    lineClasses.set(lineNumber, classes);
  }

  for (const [lineNumber, classes] of lineClasses) {
    const line = doc.line(lineNumber);
    const list = listLines.get(lineNumber);
    const attributes: Record<string, string> = { ...lineAttrs.get(lineNumber) };
    if (list) {
      attributes.style = `--list-depth: ${list.depth - 1}; --marker-w: ${list.marker}em`;
    }
    ranges.push({
      from: line.from,
      to: line.from,
      line: true,
      deco: Decoration.line({
        class: [...classes].join(' '),
        ...(Object.keys(attributes).length > 0 ? { attributes } : {}),
      }),
    });
  }

  ranges.sort((a, b) => a.from - b.from || a.to - b.to);
  return Decoration.set(
    // (Only a line's own decoration may cover nothing.)
    ranges.filter((r) => r.to > r.from || r.line).map((r) => r.deco.range(r.from, r.to)),
    true
  );
}

/** What of the selection the decorations depend on: the cursor's line and the
    link (if any) it sits in. */
function selectionKey(view: EditorView): string {
  const { state } = view;
  const head = state.selection.main.head;
  const tree = syntaxTree(state);
  let link = '';
  for (const side of [-1, 1] as const) {
    for (
      let n: ReturnType<typeof tree.resolveInner> | null = tree.resolveInner(head, side);
      n;
      n = n.parent
    ) {
      if (n.name === 'Link') {
        link += `${n.from}-${n.to};`;
        break;
      }
    }
  }
  return `${state.doc.lineAt(head).number}|${link}`;
}

export const livePreview = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    selectionKey: string;

    constructor(view: EditorView) {
      this.decorations = build(view);
      this.selectionKey = selectionKey(view);
    }

    update(update: ViewUpdate) {
      const key = selectionKey(update.view);
      // A cursor move only changes the decorations when it changes line or
      // enters/leaves a link; anything else would rebuild the same set. The
      // parser finishing (a note just opened is parsed in the background, a
      // slice at a time) changes what is markup, so it rebuilds too — without
      // it the first paint's raw `**`/`_` stayed until the next edit.
      if (
        update.docChanged ||
        update.viewportChanged ||
        syntaxTree(update.startState) !== syntaxTree(update.state) ||
        key !== this.selectionKey
      ) {
        this.decorations = build(update.view);
      }
      this.selectionKey = key;
    }
  },
  { decorations: (v) => v.decorations }
);

/** The ranges of text the preview hides or draws as a widget (markup the
    reader never sees), overlapping `from`..`to`, in order. The editor's
    cursor movement and deletion work in visible characters off this. */
export function hiddenRanges(
  view: EditorView,
  from: number,
  to: number
): { from: number; to: number }[] {
  const decos = view.plugin(livePreview)?.decorations;
  const out: { from: number; to: number }[] = [];
  decos?.between(from, to, (a, b, value) => {
    const spec = value.spec as { class?: string; widget?: unknown };
    // Marks carry a class; line decorations are points. What is left replaces text.
    if (b > a && (spec.widget !== undefined || spec.class === undefined)) {
      out.push({ from: a, to: b });
    }
  });
  out.sort((x, y) => x.from - y.from);
  // Adjacent hidden ranges (`**` then `](url)`) act as one.
  const merged: { from: number; to: number }[] = [];
  for (const r of out) {
    const last = merged[merged.length - 1];
    if (last && r.from <= last.to) last.to = Math.max(last.to, r.to);
    else merged.push({ ...r });
  }
  return merged;
}

export type { Range };
