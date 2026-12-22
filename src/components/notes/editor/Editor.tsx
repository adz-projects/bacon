import { useEffect, useMemo, useRef, type MutableRefObject } from 'react';
import { Compartment, EditorSelection, EditorState, type Text } from '@codemirror/state';
import {
  EditorView,
  keymap,
  drawSelection,
  dropCursor,
  panels,
  placeholder,
} from '@codemirror/view';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import { openSearchPanel, searchKeymap } from '@codemirror/search';
import { noteMarkdown } from './language';
import { visibleSearch } from './visibleSearch';
import {
  applyStyleToLine,
  cursorAfterRestyle,
  fenceBlockAt,
  styleAtLineOf,
  unfenceChanges,
  toggleListPrefix,
  type BlockStyle,
  type InlineMark,
} from '@/lib/markdown';
import { changedSpan } from '@/lib/mergeText';
import { fromByteOffset, toByteOffset } from '@/lib/offsets';
import { findHumanSlotRange } from '@/lib/critiqueSlots';
import { resolveBindings } from '@/lib/hotkeys';
import { useConfigStore } from '@/stores/configStore';
import { registerContextMenu } from '@/lib/contextMenu';
import { registerFindTarget } from '@/lib/findTarget';
import { noteTextMenu } from './contextMenu';
import type { AnchorSync, CommentThread } from '@/lib/types';
import { livePreview } from './livePreview';
import {
  cellLink,
  cellLinkRequest,
  insertTableAt,
  setCellLink,
  tableEditing,
  toggleCellMark,
} from './tableWidget';
import {
  activeMarks,
  applyLink,
  autolink,
  formattingKeymap,
  linkClicks,
  linkContext,
  linkHoverCard,
  NO_MARKS,
  removeLink,
  citeContext,
  type FormattingActions,
  insertBelow,
  replaceRange,
  type CiteContext,
  selectionBubble,
  toggleMark,
  toggleQuote,
  type LinkContext,
  type MarkState,
  wordProcessorTyping,
} from './formatting';
import {
  commentAnchors,
  DRAFT_THREAD_ID,
  externalReplace,
  locateThreadRange,
  rangeOf,
  readAnchors,
  readDraftAnchor,
  setCommentRanges,
} from './commentAnchors';
import { diffView, setDiffBase } from './diffView';
import { seamlessEditing } from './seamless';
import { richClipboard } from './clipboard';
import { lineAsRead } from './wholeRuns';
import { recheckSpelling, spellcheck } from './spellcheck';
import { onSpellcheckChanged } from '@/lib/ipc';
import { isAndroid } from '@/lib/platform';

export interface EditorController {
  /** Show `text`, changing only the part that differs, so the caret, the
      scroll position and the comment highlights around it stay put. */
  replaceBody: (text: string) => void;
  applyStyle: (style: BlockStyle) => void;
  /** Insert a table; `rows` counts the header row. */
  insertTable: (rows: number, cols: number) => void;
  toggleList: (ordered: boolean) => void;
  currentStyle: () => BlockStyle;
  focus: () => void;
  getSelection: () => { from: number; to: number; text: string } | null;
  revealText: (text: string) => boolean;
  insertText: (text: string) => void;
  /** Live positions of the comment highlights (after any edits). */
  getAnchors: () => AnchorSync[];
  /** Live position of the unsaved draft comment highlight, if open. */
  getDraftAnchor: () => { start: number; end: number; quote: string } | null;
  /** Scroll a comment's passage into view. */
  revealThread: (id: string) => boolean;
  /** Focus and select a `[YOUR TURN: …]` slot after inserting a sketch. */
  selectHumanSlot: (hintByteOffset: number, insertedText: string) => boolean;
  /** Where a comment's passage starts on screen (client y of its first line),
      or null when the comment has no highlight in the text. */
  threadTop: (id: string) => number | null;
  /** Scroll to a position and put the cursor there (jumping to a section). */
  jumpTo: (offset: number) => void;
  /** Scroll a position to the top of the page, leaving the cursor alone. */
  scrollToPos: (offset: number) => void;
  /** Inline formats: bold, italic, strikethrough, code. */
  toggleMark: (mark: InlineMark) => void;
  toggleQuote: () => void;
  toggleCodeBlock: () => void;
  /** Links: what the dialog starts from, and applying or removing one. */
  getLinkContext: () => LinkContext;
  applyLink: (ctx: LinkContext, url: string, text: string) => void;
  removeLink: (ctx: LinkContext) => void;
  /** The selection as a reference to look up, if it looks like one. */
  getCiteContext: () => CiteContext | null;
  replaceRange: (from: number, to: number, text: string) => void;
  insertBelow: (lineEnd: number, text: string) => void;
  /** Open the note's find and replace bar (Ctrl+F from outside the text). */
  find: () => void;
}

interface EditorProps {
  noteId: string;
  body: string;
  controllerRef: MutableRefObject<EditorController | null>;
  onBodyChange: (body: string) => void;
  onStyleChange: (style: BlockStyle) => void;
  /** Which inline formats the cursor or selection is in (for the toolbar). */
  onMarksChange?: (marks: MarkState) => void;
  /** The selection popup's and the shortcuts' requests. */
  onComment?: () => void;
  /** Whether comments are offered (not for vault notes). Default true. */
  canComment?: boolean;
  onRequestLink?: () => void;
  onRequestCite?: () => void;
  /** Keep a pasted picture; resolves to the address the note uses for it. */
  onKeepImage?: (picture: Blob) => Promise<string>;
  /** Something in a paste could not be taken. */
  onPasteProblem?: (message: string) => void;
  /** The document position at the top of the visible page, as it scrolls. */
  onViewportTop?: (pos: number) => void;
  /** Lines moved or changed height (an edit, a resize, wrapping), so anything
      laid out against the text must be placed again. */
  onLayoutChange?: () => void;
  onOpenSource?: (sourceId: string) => void;
  /** Comment threads to highlight in the text, and the one in focus. */
  threads?: CommentThread[];
  activeThreadId?: string | null;
  onThreadClick?: (threadId: string) => void;
  /** Unsaved draft comment range highlighted while composing in the margin. */
  draftComment?: { start: number; quote: string } | null;
  /** Reports selection changes (byte offsets) or null when collapsed. */
  onSelectionChange?: (selection: { from: number; to: number; text: string } | null) => void;
  /** Previous revision body to compare against in Diff mode (null = off). */
  diffAgainst?: string | null;
  /** Where the find and replace bar goes: an element at the bottom of the
      note's pane, so a short note does not put it mid-window. */
  findDockRef?: MutableRefObject<HTMLElement | null>;
}

/** Replace lines `first`..`last` (1-based) with `next`. A plain cursor stays
    on the same word of its line, and on an empty line it lands after the new
    `# ` / `- ` so what is typed next gets the style. A selection keeps
    covering the restyled lines. */
function restyleLines(view: EditorView, first: number, last: number, next: string[]): void {
  const doc = view.state.doc;
  const from = doc.line(first).from;
  const to = doc.line(last).to;
  const insert = next.join('\n');
  const sel = view.state.selection.main;
  if (sel.empty) {
    const line = doc.lineAt(sel.head);
    const index = line.number - first;
    let start = from;
    for (let i = 0; i < index; i++) start += next[i].length + 1;
    const column = cursorAfterRestyle(line.text, next[index], sel.head - line.from);
    view.dispatch({
      changes: { from, to, insert },
      selection: EditorSelection.cursor(start + column),
      userEvent: 'input.format',
    });
  } else {
    view.dispatch({ changes: { from, to, insert }, userEvent: 'input.format' });
  }
}

/** The block style at a 0-based line, reading only the lines up to it. */
function docStyleAt(doc: Text, lineIndex: number): BlockStyle {
  return styleAtLineOf(doc.lines, (i) => doc.line(i + 1).text, lineIndex);
}

export default function Editor({
  noteId,
  body,
  controllerRef,
  onBodyChange,
  onStyleChange,
  onMarksChange,
  onComment,
  canComment = true,
  onRequestLink,
  onRequestCite,
  onKeepImage,
  onPasteProblem,
  onViewportTop,
  onLayoutChange,
  onOpenSource,
  threads = [],
  activeThreadId = null,
  onThreadClick,
  draftComment = null,
  onSelectionChange,
  diffAgainst = null,
  findDockRef: dockRef,
}: EditorProps) {
  const host = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const callbacks = useRef({
    onBodyChange,
    onStyleChange,
    onMarksChange,
    onComment,
    onRequestLink,
    onRequestCite,
    onKeepImage,
    onPasteProblem,
    onViewportTop,
    onLayoutChange,
    onOpenSource,
    onThreadClick,
    onSelectionChange,
  });
  callbacks.current = {
    onBodyChange,
    onStyleChange,
    onMarksChange,
    onComment,
    onRequestLink,
    onRequestCite,
    onKeepImage,
    onPasteProblem,
    onViewportTop,
    onLayoutChange,
    onOpenSource,
    onThreadClick,
    onSelectionChange,
  };
  const canCommentRef = useRef(canComment);
  canCommentRef.current = canComment;
  const lastMarks = useRef('');
  const lastSelKey = useRef('');

  // Keyboard shortcuts: the user's bindings over the defaults. They sit in a
  // compartment so a change in Settings takes effect without reopening the note.
  const hotkeys = useConfigStore((c) => c.config?.hotkeys);
  const askShortcut = useConfigStore((c) => c.config?.ask_shortcut);
  const bindings = useMemo(
    () => resolveBindings({ hotkeys, ask_shortcut: askShortcut }),
    [hotkeys, askShortcut]
  );
  const bindingsRef = useRef(bindings);
  bindingsRef.current = bindings;
  const keymapCompartment = useRef(new Compartment());
  const tableCompartment = useRef(new Compartment());
  const spellCompartment = useRef(new Compartment());
  // Bacon's own spellchecker is desktop-only; Android keeps the keyboard's.
  const spellcheckEnabled = useConfigStore((c) => c.config?.spellcheck_enabled ?? true);
  const spellLocale = useConfigStore((c) => c.config?.spellcheck_locale ?? 'en-US');
  const spellOn = spellcheckEnabled && !isAndroid();
  const formattingActions: FormattingActions = {
    list: (ordered) => controllerRef.current?.toggleList(ordered),
    codeBlock: () => controllerRef.current?.toggleCodeBlock(),
    link: () => callbacks.current.onRequestLink?.(),
    cite: () => callbacks.current.onRequestCite?.(),
    comment: () => callbacks.current.onComment?.(),
  };
  const actionsRef = useRef(formattingActions);
  actionsRef.current = formattingActions;
  const comments = useRef({ threads, activeThreadId, draftComment });
  comments.current = { threads, activeThreadId, draftComment };

  // Place the comment highlights from the stored threads. Each is looked up
  // by its quoted text, so a stale offset still lands on the right words.
  const pushComments = (view: EditorView) => {
    const doc = view.state.doc.toString();
    const ranges = comments.current.threads.flatMap((t) => {
      const at = locateThreadRange(doc, t);
      return at ? [{ id: t.id, from: at.from, to: at.to }] : [];
    });
    if (comments.current.draftComment) {
      const at = locateThreadRange(doc, {
        anchor_start: comments.current.draftComment.start,
        anchor_quote: comments.current.draftComment.quote,
        status: 'open',
      });
      if (at) ranges.push({ id: DRAFT_THREAD_ID, from: at.from, to: at.to });
    }
    view.dispatch({
      effects: setCommentRanges.of({ ranges, activeId: comments.current.activeThreadId }),
    });
  };

  // Text from outside the editor (an accepted suggestion, a restore, another
  // window): only the stretch that differs is replaced.
  const replaceBody = (text: string) => {
    const view = viewRef.current;
    if (!view) return;
    const span = changedSpan(view.state.doc.toString(), text);
    if (!span) return;
    // `filter: false`: the typing rules must not rewrite it.
    view.dispatch({ changes: span, annotations: externalReplace.of(true), filter: false });
    pushComments(view);
  };

  useEffect(() => {
    if (!host.current) return;

    const reportStyle = (view: EditorView) => {
      const line = view.state.doc.lineAt(view.state.selection.main.head);
      callbacks.current.onStyleChange(docStyleAt(view.state.doc, line.number - 1));
    };

    const reportMarks = (view: EditorView) => {
      const marks = activeMarks(view.state);
      const key = JSON.stringify(marks);
      if (key === lastMarks.current) return;
      lastMarks.current = key;
      callbacks.current.onMarksChange?.(marks);
    };

    const view = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: body,
        extensions: [
          // Several carets at once (Mod-click, Mod-d): the seamless keys and
          // deletions act on every range, as in a word processor.
          EditorState.allowMultipleSelections.of(true),
          history(),
          drawSelection(),
          dropCursor(),
          EditorView.lineWrapping,
          // GFM: strikethrough, tables and bare web/email addresses as links;
          // plus the app's footnote syntax.
          noteMarkdown(),
          placeholder('Start writing…'),
          visibleSearch(),
          dockRef?.current ? panels({ bottomContainer: dockRef.current }) : [],
          keymapCompartment.current.of(
            formattingKeymap(
              {
                list: (o) => actionsRef.current.list(o),
                codeBlock: () => actionsRef.current.codeBlock(),
                link: () => actionsRef.current.link(),
                cite: () => actionsRef.current.cite(),
                comment: () => actionsRef.current.comment(),
              },
              bindingsRef.current
            )
          ),
          keymap.of([...defaultKeymap, ...historyKeymap, ...searchKeymap, indentWithTab]),
          livePreview,
          tableCompartment.current.of(diffAgainst !== null ? [] : tableEditing),
          autolink,
          wordProcessorTyping,
          seamlessEditing,
          cellLinkRequest.of(() => callbacks.current.onRequestLink?.()),
          richClipboard({
            keepImage: (picture) =>
              callbacks.current.onKeepImage?.(picture) ??
              Promise.reject(new Error('Pictures can’t be pasted here')),
            onProblem: (message) => callbacks.current.onPasteProblem?.(message),
          }),
          linkClicks((id) => callbacks.current.onOpenSource?.(id)),
          linkHoverCard(
            (id) => callbacks.current.onOpenSource?.(id),
            () => callbacks.current.onRequestLink?.()
          ),
          selectionBubble(
            {
              link: () => callbacks.current.onRequestLink?.(),
              cite: () => callbacks.current.onRequestCite?.(),
              comment: () => callbacks.current.onComment?.(),
              canComment: () => canCommentRef.current,
            },
            () => bindingsRef.current
          ),
          commentAnchors((id) => callbacks.current.onThreadClick?.(id)),
          diffView(diffAgainst),
          // The floating ribbon covers the bottom of the page: whenever the
          // caret is scrolled into view (typing, arrows, Enter), keep it above
          // the ribbon rather than behind it.
          EditorView.scrollMargins.of((v) => {
            const page = v.dom.closest('.editor-view');
            const bar = page?.querySelector<HTMLElement>('.toolbar:not(.toolbar-top)');
            const scroller = v.dom.closest<HTMLElement>('.editor-scroll');
            if (!bar || !scroller) return null;
            const covered =
              scroller.getBoundingClientRect().bottom - bar.getBoundingClientRect().top;
            return covered > 0 ? { bottom: covered + 16 } : null;
          }),
          EditorView.contentAttributes.of({
            'aria-label': 'Note body, markdown',
          }),
          spellCompartment.current.of(spellcheck(spellOn, isAndroid())),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) {
              callbacks.current.onBodyChange(update.state.doc.toString());
            }
            if (update.selectionSet || update.docChanged || update.transactions.length > 0) {
              reportStyle(update.view);
              reportMarks(update.view);
            }
            if (update.selectionSet || update.docChanged) {
              const { from, to } = update.state.selection.main;
              const selText = from === to ? '' : update.state.sliceDoc(from, to);
              const key = from === to ? '' : `${from}:${to}:${selText}`;
              if (key !== lastSelKey.current) {
                lastSelKey.current = key;
                if (from === to) {
                  callbacks.current.onSelectionChange?.(null);
                } else {
                  const prefix = update.state.doc.sliceString(0, to);
                  callbacks.current.onSelectionChange?.({
                    from: toByteOffset(prefix, from),
                    to: toByteOffset(prefix, to),
                    text: selText,
                  });
                }
              }
            }
            if (update.docChanged || update.geometryChanged || update.heightChanged) {
              callbacks.current.onLayoutChange?.();
            }
          }),
        ],
      }),
    });
    viewRef.current = view;
    reportStyle(view);
    lastMarks.current = JSON.stringify(NO_MARKS);
    pushComments(view);

    const selectedLines = (v: EditorView) => {
      const { from, to } = v.state.selection.main;
      const first = v.state.doc.lineAt(from).number;
      const last = v.state.doc.lineAt(to).number;
      const lines: string[] = [];
      for (let n = first; n <= last; n++) lines.push(v.state.doc.line(n).text);
      return { first, last, lines };
    };

    // Right-click in the text: Bacon's menu (`editor/contextMenu.ts`).
    const unregisterMenu = registerContextMenu(
      view.dom,
      noteTextMenu(view, {
        shortcut: (id) => bindingsRef.current[id] || undefined,
        onRequestLink: () => callbacks.current.onRequestLink?.(),
        onRequestCite: () => callbacks.current.onRequestCite?.(),
        onComment: callbacks.current.onComment ? () => callbacks.current.onComment?.() : undefined,
        canComment: () => canCommentRef.current,
        onOpenSource: (id) => callbacks.current.onOpenSource?.(id),
        onThreadClick: (id) => callbacks.current.onThreadClick?.(id),
      })
    );

    // Ctrl+F from outside the text opens this note's find bar.
    const unregisterFind = registerFindTarget(() => {
      view.focus();
      openSearchPanel(view);
    });

    controllerRef.current = {
      replaceBody: (text: string) => replaceBody(text),
      find: () => {
        view.focus();
        openSearchPanel(view);
      },
      focus: () => view.focus(),
      jumpTo: (offset: number) => {
        const at = Math.min(offset, view.state.doc.length);
        view.dispatch({
          selection: { anchor: at },
          effects: EditorView.scrollIntoView(at, { y: 'start', yMargin: 24 }),
        });
        view.focus();
      },
      scrollToPos: (offset: number) => {
        const at = Math.min(offset, view.state.doc.length);
        view.dispatch({ effects: EditorView.scrollIntoView(at, { y: 'start', yMargin: 24 }) });
      },
      toggleMark: (mark) => {
        if (!toggleCellMark(view, mark)) toggleMark(view, mark);
      },
      toggleQuote: () => toggleQuote(view),
      toggleCodeBlock: () => controllerRef.current?.applyStyle({ kind: 'code' }),
      getLinkContext: () => {
        const cell = cellLink(view);
        return cell ? { ...cell, raw: cell.text, cell } : linkContext(view.state);
      },
      applyLink: (ctx, url, text) => {
        if (ctx.cell) setCellLink(view, ctx.cell, url, text);
        else applyLink(view, ctx, url, text);
      },
      removeLink: (ctx) => {
        if (ctx.cell) setCellLink(view, ctx.cell, null, ctx.text);
        else removeLink(view, ctx);
      },
      getCiteContext: () => citeContext(view.state),
      replaceRange: (from, to, text) => replaceRange(view, from, to, text),
      insertBelow: (lineEnd, text) => insertBelow(view, lineEnd, text),
      getAnchors: () => readAnchors(view.state),
      getDraftAnchor: () => readDraftAnchor(view.state),
      threadTop: (id: string) => {
        const range = rangeOf(view.state, id);
        if (!range) return null;
        return view.documentTop + view.lineBlockAt(range.from).top;
      },
      revealThread: (id: string) => {
        const range = rangeOf(view.state, id);
        if (!range) return false;
        view.dispatch({
          effects: EditorView.scrollIntoView(range.from, { y: 'center' }),
        });
        return true;
      },
      selectHumanSlot: (hintByteOffset: number, insertedText: string) => {
        const doc = view.state.doc.toString();
        const hint = fromByteOffset(doc, hintByteOffset);
        const range = findHumanSlotRange(doc, hint, insertedText);
        if (!range) return false;
        view.dispatch({
          selection: { anchor: range.from, head: range.to },
          effects: EditorView.scrollIntoView(range.from, { y: 'center' }),
        });
        view.focus();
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
        return docStyleAt(view.state.doc, line.number - 1);
      },
      applyStyle: (style) => {
        const { first, last, lines } = selectedLines(view);
        if (style.kind === 'code') {
          const doc = view.state.doc;
          const lineAt = (i: number) => doc.line(i + 1).text;
          const block = fenceBlockAt(doc.lines, lineAt, first - 1);
          if (block) {
            view.dispatch({
              changes: unfenceChanges(
                block,
                doc.lines,
                (i) => doc.line(i + 1).from,
                (i) => doc.line(i + 1).to
              ),
            });
          } else {
            const from = view.state.doc.line(first).from;
            const to = view.state.doc.line(last).to;
            // Code has no formatting: the text goes in as it reads.
            const shown = lines.map((l, i) => lineAsRead(view.state, first + i, l));
            view.dispatch({
              changes: { from, to, insert: '```\n' + shown.join('\n') + '\n```' },
            });
          }
        } else {
          restyleLines(
            view,
            first,
            last,
            lines.map((l) => applyStyleToLine(l, style))
          );
        }
        view.focus();
      },
      insertTable: (rows, cols) => {
        insertTableAt(view, rows, cols);
      },
      toggleList: (ordered) => {
        const { first, last, lines } = selectedLines(view);
        restyleLines(view, first, last, toggleListPrefix(lines, ordered));
        view.focus();
      },
    };

    // Tell the page which part of the note is at the top as it scrolls (the
    // section-jump lines highlight it). The scrolling element is the page
    // around the editor, not CodeMirror itself.
    const scroller = host.current.closest('.editor-scroll');
    let frame = 0;
    const reportTop = () => {
      frame = 0;
      if (!scroller) return;
      const rect = scroller.getBoundingClientRect();
      const pos = view.posAtCoords({ x: rect.left + rect.width / 2, y: rect.top + 32 }, false);
      callbacks.current.onViewportTop?.(pos);
    };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(reportTop);
    };
    scroller?.addEventListener('scroll', onScroll, { passive: true });
    reportTop();

    return () => {
      unregisterMenu();
      unregisterFind();
      scroller?.removeEventListener('scroll', onScroll);
      if (frame) cancelAnimationFrame(frame);
      controllerRef.current = null;
      view.destroy();
      viewRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [noteId]);

  useEffect(() => {
    replaceBody(body);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [body]);

  // A binding was changed in Settings: swap the keymap in place.
  useEffect(() => {
    viewRef.current?.dispatch({
      effects: keymapCompartment.current.reconfigure(
        formattingKeymap(
          {
            list: (o) => actionsRef.current.list(o),
            codeBlock: () => actionsRef.current.codeBlock(),
            link: () => actionsRef.current.link(),
            cite: () => actionsRef.current.cite(),
            comment: () => actionsRef.current.comment(),
          },
          bindings
        )
      ),
    });
  }, [bindings]);

  useEffect(() => {
    const view = viewRef.current;
    if (view) pushComments(view);
  }, [threads, activeThreadId, draftComment]);

  // Spelling toggled or the dictionary changed: swap the checker in place and
  // re-run it (a locale change reloads the Rust dictionary on the next check).
  const spellMounted = useRef(false);
  useEffect(() => {
    if (!spellMounted.current) {
      spellMounted.current = true;
      return;
    }
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: spellCompartment.current.reconfigure(spellcheck(spellOn, isAndroid())),
    });
    if (spellOn) recheckSpelling(view);
  }, [spellOn, spellLocale]);

  // A word added to or removed from the personal dictionary (in this window or
  // another) refreshes the open note's underlines at once.
  useEffect(() => {
    const unlisten = onSpellcheckChanged(() => {
      const view = viewRef.current;
      if (view) recheckSpelling(view);
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [noteId]);

  // Diff mode: show inline additions/deletions against the selected previous
  // revision, and flatten pipe tables so cell diffs are visible in place.
  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: [
        setDiffBase.of(diffAgainst),
        tableCompartment.current.reconfigure(diffAgainst !== null ? [] : tableEditing),
      ],
    });
    callbacks.current.onLayoutChange?.();
  }, [diffAgainst]);

  return <div ref={host} className="editor-host" />;
}
