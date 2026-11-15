import { StateEffect, StateField, type Range, type Text } from '@codemirror/state';
import { Decoration, EditorView, WidgetType, type DecorationSet } from '@codemirror/view';
import { computeNoteDiff } from '@/lib/noteDiff';

export const setDiffBase = StateEffect.define<string | null>();

class DeletedInlineWidget extends WidgetType {
  constructor(readonly text: string) {
    super();
  }

  toDOM(): HTMLElement {
    const del = document.createElement('del');
    del.className = 'cm-diff-del';
    del.textContent = this.text;
    del.setAttribute('aria-label', `Deleted: ${this.text}`);
    return del;
  }

  eq(other: DeletedInlineWidget): boolean {
    return this.text === other.text;
  }

  ignoreEvent(): boolean {
    return false;
  }
}

class DeletedBlockWidget extends WidgetType {
  constructor(readonly text: string) {
    super();
  }

  toDOM(): HTMLElement {
    const wrap = document.createElement('div');
    wrap.className = 'cm-diff-del-block';
    const del = document.createElement('del');
    del.className = 'cm-diff-del';
    del.textContent = this.text;
    del.setAttribute('aria-label', `Deleted: ${this.text}`);
    wrap.appendChild(del);
    return wrap;
  }

  eq(other: DeletedBlockWidget): boolean {
    return this.text === other.text;
  }

  ignoreEvent(): boolean {
    return false;
  }
}

export function buildDiffDecorations(doc: Text, base: string | null): DecorationSet {
  if (base === null) return Decoration.none;
  const { ops } = computeNoteDiff(base, doc.toString());
  if (ops.length === 0) return Decoration.none;

  const ranges: Range<Decoration>[] = [];
  for (const op of ops) {
    if (op.kind === 'add') {
      const from = Math.max(0, Math.min(op.from, doc.length));
      const to = Math.max(from, Math.min(op.to, doc.length));
      if (to > from) {
        ranges.push(Decoration.mark({ class: 'cm-diff-add' }).range(from, to));
      }
      continue;
    }

    const at = Math.max(0, Math.min(op.at, doc.length));
    const line = doc.lineAt(at);
    if (op.text.endsWith('\n') && at === line.from) {
      const display = op.text.slice(0, -1);
      if (display.trim().length > 0) {
        ranges.push(
          Decoration.widget({
            widget: new DeletedBlockWidget(display),
            block: true,
            side: -1,
          }).range(at)
        );
      }
    } else if (op.text.startsWith('\n') && at === line.to) {
      const display = op.text.slice(1);
      if (display.trim().length > 0) {
        ranges.push(
          Decoration.widget({
            widget: new DeletedBlockWidget(display),
            block: true,
            side: 1,
          }).range(at)
        );
      }
    } else {
      ranges.push(
        Decoration.widget({
          widget: new DeletedInlineWidget(op.text),
          side: -1,
        }).range(at)
      );
    }
  }
  return Decoration.set(ranges, true);
}

interface DiffState {
  base: string | null;
  decorations: DecorationSet;
}

export const diffField = StateField.define<DiffState>({
  create: () => ({ base: null, decorations: Decoration.none }),
  update(value, tr) {
    let base = value.base;
    let baseChanged = false;
    for (const effect of tr.effects) {
      if (effect.is(setDiffBase)) {
        base = effect.value;
        baseChanged = true;
      }
    }
    if (baseChanged || (base !== null && tr.docChanged)) {
      return { base, decorations: buildDiffDecorations(tr.state.doc, base) };
    }
    return value;
  },
  provide: (field) => EditorView.decorations.from(field, (value) => value.decorations),
});

export function diffView(initialBase: string | null = null) {
  return initialBase === null
    ? diffField
    : diffField.init((state) => ({
        base: initialBase,
        decorations: buildDiffDecorations(state.doc, initialBase),
      }));
}
