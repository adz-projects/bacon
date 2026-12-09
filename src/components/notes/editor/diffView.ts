import { StateEffect, StateField, type Range, type Text } from '@codemirror/state';
import { Decoration, EditorView, WidgetType, type DecorationSet } from '@codemirror/view';
import { computeNoteDiff, diffHunks, type DiffHunk } from '@/lib/noteDiff';

export const setDiffBase = StateEffect.define<string | null>();

/** The user event a per-change undo carries (not `input`/`delete`, so the
    typing filters leave it alone). */
export const REVERT_EVENT = 'revert.diff';

/** Takes one change back: the hunk's span of the current text gets the
    earlier text again. An ordinary edit, so Ctrl+Z brings the change back. */
export function revertDiffHunk(view: EditorView, hunk: DiffHunk): void {
  const len = view.state.doc.length;
  const from = Math.min(hunk.from, len);
  const to = Math.min(Math.max(hunk.to, from), len);
  view.dispatch({
    changes: { from, to, insert: hunk.insert },
    userEvent: REVERT_EVENT,
    scrollIntoView: false,
  });
  view.focus();
}

function revertButton(view: EditorView, hunk: DiffHunk): HTMLButtonElement {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'cm-diff-revert';
  btn.textContent = '↶';
  const label =
    hunk.to === hunk.from
      ? 'Undo this deletion'
      : hunk.insert
        ? 'Undo this change'
        : 'Undo this addition';
  btn.title = label;
  btn.setAttribute('aria-label', label);
  // Keep the editor's selection; act on click.
  btn.addEventListener('mousedown', (e) => e.preventDefault());
  btn.addEventListener('click', (e) => {
    e.preventDefault();
    e.stopPropagation();
    revertDiffHunk(view, hunk);
  });
  return btn;
}

function sameHunk(a: DiffHunk | null, b: DiffHunk | null): boolean {
  if (a === null || b === null) return a === b;
  return a.from === b.from && a.to === b.to && a.insert === b.insert;
}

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
  constructor(
    readonly text: string,
    readonly hunk: DiffHunk | null = null
  ) {
    super();
  }

  toDOM(view: EditorView): HTMLElement {
    const wrap = document.createElement('div');
    wrap.className = 'cm-diff-del-block';
    const del = document.createElement('del');
    del.className = 'cm-diff-del';
    del.textContent = this.text;
    del.setAttribute('aria-label', `Deleted: ${this.text}`);
    wrap.appendChild(del);
    if (this.hunk) wrap.appendChild(revertButton(view, this.hunk));
    return wrap;
  }

  eq(other: DeletedBlockWidget): boolean {
    return this.text === other.text && sameHunk(this.hunk, other.hunk);
  }

  ignoreEvent(e: Event): boolean {
    // The undo button handles its own clicks.
    return e.target instanceof HTMLElement && e.target.closest('.cm-diff-revert') !== null;
  }
}

/** The ↶ beside a change: takes just that change back. */
export class RevertWidget extends WidgetType {
  constructor(readonly hunk: DiffHunk) {
    super();
  }

  toDOM(view: EditorView): HTMLElement {
    return revertButton(view, this.hunk);
  }

  eq(other: RevertWidget): boolean {
    return sameHunk(this.hunk, other.hunk);
  }

  ignoreEvent(): boolean {
    return true;
  }
}

export function buildDiffDecorations(doc: Text, base: string | null): DecorationSet {
  if (base === null) return Decoration.none;
  const { ops } = computeNoteDiff(base, doc.toString());
  if (ops.length === 0) return Decoration.none;

  const hunks = diffHunks(ops);
  // A hunk that is only a whole-line deletion carries its undo button in the
  // deleted block; every other hunk gets one at its end.
  const inBlock = new Set<DiffHunk>();

  const hunkAt = (pos: number): DiffHunk | null =>
    hunks.find((h) => h.from === pos && h.to === pos) ?? null;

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
    const pure = hunkAt(op.at);
    if (op.text.endsWith('\n') && at === line.from) {
      const display = op.text.slice(0, -1);
      if (display.trim().length > 0) {
        if (pure) inBlock.add(pure);
        ranges.push(
          Decoration.widget({
            widget: new DeletedBlockWidget(display, pure),
            block: true,
            side: -1,
          }).range(at)
        );
      }
    } else if (op.text.startsWith('\n') && at === line.to) {
      const display = op.text.slice(1);
      if (display.trim().length > 0) {
        if (pure) inBlock.add(pure);
        ranges.push(
          Decoration.widget({
            widget: new DeletedBlockWidget(display, pure),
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

  for (const hunk of hunks) {
    if (inBlock.has(hunk)) continue;
    // Only whitespace changed with nothing to show: no button either.
    const added = doc.sliceString(Math.min(hunk.from, doc.length), Math.min(hunk.to, doc.length));
    if (!added.trim() && !hunk.insert.trim()) continue;
    let pos = Math.max(0, Math.min(hunk.to, doc.length));
    // An addition that ends with its line break: put the button at the end
    // of the added text, not at the start of the next line.
    if (pos > hunk.from && doc.sliceString(pos - 1, pos) === '\n') pos -= 1;
    ranges.push(Decoration.widget({ widget: new RevertWidget(hunk), side: 2 }).range(pos));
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
