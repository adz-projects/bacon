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

  ignoreEvent(): boolean {
    return false;
  }
}

function build(view: EditorView): DecorationSet {
  const { state } = view;
  const doc = state.doc;
  const cursorLine = doc.lineAt(state.selection.main.head).number;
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

  const hide = (from: number, to: number) => {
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
          hide(node.from, node.to);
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
          hide(node.from, node.to);
        } else if (name === 'FencedCode') {
          addLineClass(node.from, node.to, 'cm-codeblock');
        } else if (name === 'Blockquote') {
          addLineClass(node.from, node.to, 'cm-quote');
        } else if (name === 'QuoteMark') {
          hide(node.from, node.to);
        } else if (name === 'ListMark') {
          const parent = node.node.parent;
          const isBullet = parent?.name === 'BulletList';
          if (isBullet && doc.lineAt(node.from).number !== cursorLine) {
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
        } else if (name === 'Link') {
          const label = node.node.getChild('LinkLabel');
          if (label) {
            ranges.push({
              from: label.from,
              to: label.to,
              deco: Decoration.mark({ class: 'cm-link-label' }),
            });
            let child = node.node.firstChild;
            while (child) {
              if (child.name !== 'LinkLabel') hide(child.from, child.to);
              child = child.nextSibling;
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

export const livePreview = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;

    constructor(view: EditorView) {
      this.decorations = build(view);
    }

    update(update: ViewUpdate) {
      if (update.docChanged || update.selectionSet || update.viewportChanged) {
        this.decorations = build(update.view);
      }
    }
  },
  { decorations: (v) => v.decorations }
);

export type { Range };
