import { syntaxTree } from '@codemirror/language';
import {
  Decoration,
  EditorView,
  ViewPlugin,
  ViewUpdate,
  WidgetType,
  type DecorationSet,
} from '@codemirror/view';
import type { Range } from '@codemirror/state';
import { hrefFor } from '@/lib/linkify';

interface Pending {
  from: number;
  to: number;
  deco: Decoration;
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

/** The hover hint for a link: where it goes, and how to follow it. */
function linkTitle(href: string): string {
  return href.startsWith('bacon-source:') ? 'Open source' : `${href} (Ctrl+click to open)`;
}

function build(view: EditorView): DecorationSet {
  const { state } = view;
  const doc = state.doc;
  const head = state.selection.main.head;
  const cursorLine = doc.lineAt(head).number;
  // In a read-only viewer there is no editing cursor, so every marker is
  // hidden and the content reads as formatted text.
  const readOnly = !view.state.facet(EditorView.editable);
  const ranges: Pending[] = [];
  const lineClasses = new Map<number, Set<string>>();

  const addLineClass = (from: number, to: number, cls: string) => {
    const first = doc.lineAt(from).number;
    const last = doc.lineAt(Math.max(from, to - 1)).number;
    for (let n = first; n <= last; n++) {
      const set = lineClasses.get(n) ?? new Set<string>();
      set.add(cls);
      lineClasses.set(n, set);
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

  // A code fence is a whole line of its own; it shows while the caret is on
  // it so its language can be edited (nothing else on the line moves).
  const hideUnlessOnLine = (from: number, to: number) => {
    if (to > from && (readOnly || doc.lineAt(from).number !== cursorLine)) {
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
            deco: Decoration.mark({ class: 'cm-inline-code' }),
          });
        } else if (name === 'CodeMark') {
          if (node.node.parent?.name === 'FencedCode') hideUnlessOnLine(node.from, node.to);
          else hideAlways(node.from, node.to);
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
        } else if (name === 'FencedCode') {
          addLineClass(node.from, node.to, 'cm-codeblock');
        } else if (name === 'Blockquote') {
          addLineClass(node.from, node.to, 'cm-quote');
        } else if (name === 'QuoteMark') {
          hide(node.from, node.to);
        } else if (name === 'ListMark') {
          const parent = node.node.parent;
          const isBullet = parent?.name === 'BulletList';
          if (isBullet) {
            ranges.push({
              from: node.from,
              to: node.to,
              deco: Decoration.replace({ widget: new BulletWidget() }),
            });
          } else {
            ranges.push({
              from: node.from,
              to: node.to,
              deco: Decoration.mark({ class: 'cm-list-marker' }),
            });
          }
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
        } else if (name === 'Link') {
          // [label](target): the label shows as a link and the brackets and
          // target stay hidden, even with the caret in the label (showing them
          // made the line jump). The link dialog edits the target.
          const marks: { from: number; to: number }[] = [];
          let child = node.node.firstChild;
          let target = '';
          while (child) {
            if (child.name === 'LinkMark') marks.push({ from: child.from, to: child.to });
            else if (child.name === 'URL') target = doc.sliceString(child.from, child.to);
            child = child.nextSibling;
          }
          if (marks.length >= 2 && target) {
            const open = marks[0];
            const close = marks[1];
            ranges.push({
              from: open.to,
              to: close.from,
              deco: Decoration.mark({
                class: 'cm-link-label',
                attributes: { 'data-href': target, title: linkTitle(target) },
              }),
            });
            hideAlways(open.from, open.to);
            hideAlways(close.from, node.to);
          }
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
                  attributes: { 'data-href': href, title: linkTitle(href) },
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

  for (const [lineNumber, classes] of lineClasses) {
    const line = doc.line(lineNumber);
    ranges.push({
      from: line.from,
      to: line.from,
      deco: Decoration.line({ class: [...classes].join(' ') }),
    });
  }

  ranges.sort((a, b) => a.from - b.from || a.to - b.to);
  return Decoration.set(
    ranges.map((r) => r.deco.range(r.from, r.to)),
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
      // enters/leaves a link; anything else would rebuild the same set.
      if (update.docChanged || update.viewportChanged || key !== this.selectionKey) {
        this.decorations = build(update.view);
      }
      this.selectionKey = key;
    }
  },
  { decorations: (v) => v.decorations }
);

export type { Range };
