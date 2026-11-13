import { useEffect, useRef, type MutableRefObject } from 'react';
import { EditorState } from '@codemirror/state';
import { EditorView, keymap, drawSelection, dropCursor } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import { search, searchKeymap } from '@codemirror/search';
import { markdown } from '@codemirror/lang-markdown';
import { syntaxTree } from '@codemirror/language';
import {
  applyStyleToLine,
  styleAtLine,
  TABLE_SKELETON,
  toggleListPrefix,
  type BlockStyle,
} from '@/lib/markdown';
import { toByteOffset } from '@/lib/offsets';
import type { AnchorSync, CommentThread } from '@/lib/types';
import { livePreview } from './livePreview';
import {
  commentAnchors,
  externalReplace,
  locateThreadRange,
  rangeOf,
  readAnchors,
  setCommentRanges,
} from './commentAnchors';

export interface EditorController {
  applyStyle: (style: BlockStyle) => void;
  insertTable: () => void;
  toggleList: (ordered: boolean) => void;
  currentStyle: () => BlockStyle;
  focus: () => void;
  getSelection: () => { from: number; to: number; text: string } | null;
  revealText: (text: string) => boolean;
  insertText: (text: string) => void;
  /** Live positions of the comment highlights (after any edits). */
  getAnchors: () => AnchorSync[];
  /** Scroll a comment's passage into view. */
  revealThread: (id: string) => boolean;
}

interface EditorProps {
  noteId: string;
  body: string;
  controllerRef: MutableRefObject<EditorController | null>;
  onBodyChange: (body: string) => void;
  onStyleChange: (style: BlockStyle) => void;
  onOpenSource?: (sourceId: string) => void;
  /** Comment threads to highlight in the text, and the one in focus. */
  threads?: CommentThread[];
  activeThreadId?: string | null;
  onThreadClick?: (threadId: string) => void;
}

export default function Editor({
  noteId,
  body,
  controllerRef,
  onBodyChange,
  onStyleChange,
  onOpenSource,
  threads = [],
  activeThreadId = null,
  onThreadClick,
}: EditorProps) {
  const host = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const callbacks = useRef({ onBodyChange, onStyleChange, onOpenSource, onThreadClick });
  callbacks.current = { onBodyChange, onStyleChange, onOpenSource, onThreadClick };
  const comments = useRef({ threads, activeThreadId });
  comments.current = { threads, activeThreadId };

  // Place the comment highlights from the stored threads. Each is looked up
  // by its quoted text, so a stale offset still lands on the right words.
  const pushComments = (view: EditorView) => {
    const doc = view.state.doc.toString();
    const ranges = comments.current.threads.flatMap((t) => {
      const at = locateThreadRange(doc, t);
      return at ? [{ id: t.id, from: at.from, to: at.to }] : [];
    });
    view.dispatch({
      effects: setCommentRanges.of({ ranges, activeId: comments.current.activeThreadId }),
    });
  };

  useEffect(() => {
    if (!host.current) return;

    const reportStyle = (view: EditorView) => {
      const line = view.state.doc.lineAt(view.state.selection.main.head);
      callbacks.current.onStyleChange(styleAtLine(view.state.doc.toString(), line.number - 1));
    };

    const view = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: body,
        extensions: [
          history(),
          drawSelection(),
          dropCursor(),
          EditorView.lineWrapping,
          markdown(),
          search(),
          keymap.of([...defaultKeymap, ...historyKeymap, ...searchKeymap, indentWithTab]),
          livePreview,
          commentAnchors((id) => callbacks.current.onThreadClick?.(id)),
          EditorView.domEventHandlers({
            click: (event, view) => {
              const openSource = callbacks.current.onOpenSource;
              if (!openSource) return false;
              const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
              if (pos == null) return false;
              let node: ReturnType<ReturnType<typeof syntaxTree>['resolveInner']> | null =
                syntaxTree(view.state).resolveInner(pos, 1);
              while (node && node.name !== 'Link' && node.parent) node = node.parent;
              if (node?.name !== 'Link') return false;
              const urlNode = node.node.getChild('URL');
              if (!urlNode) return false;
              const url = view.state.sliceDoc(urlNode.from, urlNode.to);
              if (url.startsWith('bacon-source:')) {
                openSource(url.slice('bacon-source:'.length));
                return true;
              }
              return false;
            },
          }),
          EditorView.contentAttributes.of({
            spellcheck: 'true',
            'aria-label': 'Note body, markdown',
          }),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) {
              callbacks.current.onBodyChange(update.state.doc.toString());
            }
            if (update.selectionSet || update.docChanged) {
              reportStyle(update.view);
            }
          }),
        ],
      }),
    });
    viewRef.current = view;
    reportStyle(view);
    pushComments(view);

    const selectedLines = (v: EditorView) => {
      const { from, to } = v.state.selection.main;
      const first = v.state.doc.lineAt(from).number;
      const last = v.state.doc.lineAt(to).number;
      const lines: string[] = [];
      for (let n = first; n <= last; n++) lines.push(v.state.doc.line(n).text);
      return { first, last, lines };
    };

    controllerRef.current = {
      focus: () => view.focus(),
      getAnchors: () => readAnchors(view.state),
      revealThread: (id: string) => {
        const range = rangeOf(view.state, id);
        if (!range) return false;
        view.dispatch({
          effects: EditorView.scrollIntoView(range.from, { y: 'center' }),
        });
        return true;
      },
      insertText: (text: string) => {
        const cursor = view.state.selection.main.head;
        view.dispatch({
          changes: { from: cursor, insert: text },
          selection: { anchor: cursor + text.length },
        });
        view.focus();
      },
      getSelection: () => {
        const { from, to } = view.state.selection.main;
        if (from === to) return null;
        const doc = view.state.doc.toString();
        return {
          from: toByteOffset(doc, from),
          to: toByteOffset(doc, to),
          text: view.state.sliceDoc(from, to),
        };
      },
      revealText: (text: string) => {
        const doc = view.state.doc.toString();
        const at = doc.indexOf(text);
        if (at < 0) return false;
        view.dispatch({
          selection: { anchor: at },
          effects: EditorView.scrollIntoView(at, { y: 'center' }),
        });
        view.focus();
        return true;
      },
      currentStyle: () => {
        const line = view.state.doc.lineAt(view.state.selection.main.head);
        return styleAtLine(view.state.doc.toString(), line.number - 1);
      },
      applyStyle: (style) => {
        const { first, last, lines } = selectedLines(view);
        if (style.kind === 'code') {
          const current = styleAtLine(view.state.doc.toString(), first - 1);
          if (current.kind === 'code') {
            const doc = view.state.doc;
            let open = first;
            while (open > 1 && !/^(```|~~~)/.test(doc.line(open).text)) open -= 1;
            let close = last;
            while (close < doc.lines && !/^(```|~~~)/.test(doc.line(close).text)) close += 1;
            const changes = [];
            if (/^(```|~~~)/.test(doc.line(open).text)) {
              changes.push({ from: doc.line(open).from, to: doc.line(open).to + 1 });
            }
            if (close <= doc.lines && /^(```|~~~)/.test(doc.line(close).text)) {
              const closeLine = doc.line(close);
              const from = closeLine.from > 0 ? closeLine.from - 1 : closeLine.from;
              changes.push({ from, to: closeLine.to });
            }
            view.dispatch({ changes });
          } else {
            const from = view.state.doc.line(first).from;
            const to = view.state.doc.line(last).to;
            view.dispatch({
              changes: { from, to, insert: '```\n' + lines.join('\n') + '\n```' },
            });
          }
        } else {
          const from = view.state.doc.line(first).from;
          const to = view.state.doc.line(last).to;
          const replaced = lines.map((l) => applyStyleToLine(l, style)).join('\n');
          view.dispatch({ changes: { from, to, insert: replaced } });
        }
        view.focus();
      },
      insertTable: () => {
        const cursor = view.state.selection.main.head;
        const line = view.state.doc.lineAt(cursor);
        const prefix = line.text.trim() === '' ? '' : '\n';
        view.dispatch({
          changes: { from: line.to, insert: prefix + TABLE_SKELETON },
          selection: { anchor: line.to + prefix.length + 2 },
        });
        view.focus();
      },
      toggleList: (ordered) => {
        const { first, last, lines } = selectedLines(view);
        const from = view.state.doc.line(first).from;
        const to = view.state.doc.line(last).to;
        view.dispatch({
          changes: { from, to, insert: toggleListPrefix(lines, ordered).join('\n') },
        });
        view.focus();
      },
    };

    return () => {
      controllerRef.current = null;
      view.destroy();
      viewRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [noteId]);

  useEffect(() => {
    const view = viewRef.current;
    if (view && view.state.doc.toString() !== body) {
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: body },
        annotations: externalReplace.of(true),
      });
      pushComments(view);
    }
  }, [body]);

  useEffect(() => {
    const view = viewRef.current;
    if (view) pushComments(view);
  }, [threads, activeThreadId]);

  return <div ref={host} className="editor-host" />;
}
