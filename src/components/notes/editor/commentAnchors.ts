// Comment anchors inside the editor: each comment thread is a highlighted
// range of the note that sticks to its text like a comment in Google Docs or
// Word. CodeMirror maps every range through each edit as the user types, so a
// comment follows its words when text is inserted or deleted before it,
// grows or shrinks with edits inside it, and collapses (detaches) if the text
// is deleted. The live positions are persisted by the caller (see
// `readAnchors`); the database stores byte offsets plus the quoted text.

import { Annotation, StateEffect, StateField, type EditorState } from '@codemirror/state';
import { Decoration, EditorView, type DecorationSet } from '@codemirror/view';
import { fromByteOffset, toByteOffset } from '@/lib/offsets';
import type { AnchorSync, CommentThread } from '@/lib/types';

export const DRAFT_THREAD_ID = '__draft__';

export interface CommentRange {
  id: string;
  /** UTF-16 positions in the document. */
  from: number;
  to: number;
}

interface CommentsValue {
  ranges: CommentRange[];
  activeId: string | null;
  decorations: DecorationSet;
}

export const setCommentRanges = StateEffect.define<{
  ranges: CommentRange[];
  activeId: string | null;
}>();

/** Marks a transaction that swaps the whole document for one that came from
    outside the editor (a restore, an accepted suggestion). Positions cannot be
    mapped through that, so the ranges are cleared and re-pushed by the owner. */
export const externalReplace = Annotation.define<boolean>();

function build(ranges: CommentRange[], activeId: string | null): DecorationSet {
  const marks = ranges
    .filter((r) => r.to > r.from)
    .map((r) =>
      Decoration.mark({
        class: r.id === activeId ? 'cm-comment cm-comment-active' : 'cm-comment',
        attributes: { 'data-thread-id': r.id },
      }).range(r.from, r.to)
    );
  return Decoration.set(marks, true);
}

const commentField = StateField.define<CommentsValue>({
  create: () => ({ ranges: [], activeId: null, decorations: Decoration.none }),
  update(value, tr) {
    let { ranges, activeId } = value;
    let changed = false;
    for (const effect of tr.effects) {
      if (effect.is(setCommentRanges)) {
        ranges = effect.value.ranges;
        activeId = effect.value.activeId;
        changed = true;
      }
    }
    if (tr.docChanged && !changed) {
      if (tr.annotation(externalReplace)) {
        ranges = [];
      } else {
        // Text typed exactly at an edge stays outside the comment.
        ranges = ranges.map((r) => ({
          id: r.id,
          from: tr.changes.mapPos(r.from, 1),
          to: tr.changes.mapPos(r.to, -1),
        }));
      }
      changed = true;
    }
    return changed ? { ranges, activeId, decorations: build(ranges, activeId) } : value;
  },
  provide: (field) => EditorView.decorations.from(field, (value) => value.decorations),
});

/** The live positions of every persisted comment, as byte offsets with the text
    now under each (an empty range means its text was deleted). Ephemeral draft
    ranges (`DRAFT_THREAD_ID`) are excluded. */
export function readAnchors(state: EditorState): AnchorSync[] {
  const doc = state.doc.toString();
  return state
    .field(commentField)
    .ranges.filter((r) => r.id !== DRAFT_THREAD_ID)
    .map((r) => {
      const collapsed = r.to <= r.from;
      return {
        id: r.id,
        start: toByteOffset(doc, r.from),
        end: toByteOffset(doc, collapsed ? r.from : r.to),
        quote: collapsed ? '' : state.sliceDoc(r.from, r.to),
      };
    });
}

/** Live byte range and quote for an unsaved draft comment highlight, if present. */
export function readDraftAnchor(
  state: EditorState
): { start: number; end: number; quote: string } | null {
  const r = state.field(commentField).ranges.find((x) => x.id === DRAFT_THREAD_ID);
  if (!r || r.to <= r.from) return null;
  const doc = state.doc.toString();
  return {
    start: toByteOffset(doc, r.from),
    end: toByteOffset(doc, r.to),
    quote: state.sliceDoc(r.from, r.to),
  };
}

export function rangeOf(state: EditorState, id: string): CommentRange | null {
  const r = state.field(commentField).ranges.find((x) => x.id === id);
  return r && r.to > r.from ? r : null;
}

/** Where a stored thread sits in `doc`: its saved offset when the quoted text
    is still there, else the nearest occurrence of the quote; null when the
    thread is detached or its text is gone. */
export function locateThreadRange(
  doc: string,
  thread: Pick<CommentThread, 'anchor_start' | 'anchor_quote' | 'status'>
): { from: number; to: number } | null {
  const quote = thread.anchor_quote;
  if (thread.status !== 'open' || quote === '') return null;
  const hint = fromByteOffset(doc, thread.anchor_start);
  if (doc.startsWith(quote, hint)) return { from: hint, to: hint + quote.length };
  let best: number | null = null;
  for (let at = doc.indexOf(quote); at >= 0; at = doc.indexOf(quote, at + 1)) {
    if (best === null || Math.abs(at - hint) < Math.abs(best - hint)) best = at;
  }
  return best === null ? null : { from: best, to: best + quote.length };
}

/** The highlight extension plus click-to-open: clicking a commented passage
    reports its thread so the comments panel can show it. */
export function commentAnchors(onThreadClick: (id: string) => void) {
  return [
    commentField,
    EditorView.domEventHandlers({
      click: (event) => {
        const el = (event.target as HTMLElement | null)?.closest?.('[data-thread-id]');
        const id = el?.getAttribute('data-thread-id');
        if (id) onThreadClick(id);
        return false;
      },
    }),
  ];
}
