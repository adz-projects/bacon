import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type RefObject,
  type WheelEvent as ReactWheelEvent,
  type KeyboardEvent as ReactKeyboardEvent,
} from 'react';
import { ipc, onCommentDelta, onCommentDone } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import type { HistoryMessage, ThreadView } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import AnswerText from '@/components/shared/AnswerText';
import CollapsibleReply from './CollapsibleReply';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import { useContextMenu } from '@/components/shared/ContextMenu';
import GrowingTextarea from '@/components/shared/GrowingTextarea';
import PartnerPanel from './PartnerPanel';

export type PanelTab = 'comments' | 'partner';

interface ThreadPanelProps {
  noteId: string;
  noteBody: string;
  partnerFocusTick?: number;
  /** Which tab is showing: the comment threads, or the writing partner. */
  tab: PanelTab;
  onTabChange: (tab: PanelTab) => void;
  threads: ThreadView[];
  activeThreadId: string | null;
  /** Select a thread and scroll the note to its passage. */
  onFocusThread: (threadId: string) => void;
  /** Reload the thread list (after a reply, a resolve, a delete…). */
  onChanged: () => Promise<void>;
  /** Runs before a comment is sent: saves the note so the model reads its latest text. */
  onBeforeSend?: () => Promise<void>;
  onClose: () => void;
  /** Where a comment's passage starts on screen (client y), or null when it
      has no highlight. With it, each card sits beside its passage. */
  threadTop?: (threadId: string) => number | null;
  /** Changes whenever the note's lines move, so the cards are placed again. */
  layoutTick?: number;
  /** The note's scroll area. The pane sits beside it (its scrollbar runs
      between the note and the pane), and the comment cards follow its
      scrolling. */
  noteScrollRef?: RefObject<HTMLDivElement | null>;
  /** How tall the comment column is, so the note can scroll far enough to
      show its last card. */
  onMarginHeight?: (height: number) => void;
}

/** Space between cards that would otherwise overlap. */
const GAP = 6;
/** The card's own margin (0.5rem above and below). */
const CARD_MARGIN = 16;

interface MarginLayout {
  tops: Record<string, number>;
  restTop: number;
  height: number;
}

function CheckIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path
        d="M3 8.5 6.5 12 13 4.5"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function CrossIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
    </svg>
  );
}

export default function ThreadPanel({
  noteId,
  noteBody,
  partnerFocusTick = 0,
  tab,
  onTabChange,
  threads,
  activeThreadId,
  onFocusThread,
  onChanged,
  onBeforeSend,
  onClose,
  threadTop,
  layoutTick = 0,
  noteScrollRef,
  onMarginHeight,
}: ThreadPanelProps) {
  const [histories, setHistories] = useState<Record<string, HistoryMessage[]>>({});
  const [streaming, setStreaming] = useState<Record<string, string>>({});
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<ThreadView | null>(null);
  const [showResolved, setShowResolved] = useState(false);
  const currentNote = useNotesStore((s) => s.currentNote);
  const cardRefs = useRef<Record<string, HTMLDivElement | null>>({});

  const active = threads.filter((t) => t.status !== 'resolved');
  const resolved = threads.filter((t) => t.status === 'resolved');

  // In the margin, a comment whose passage is highlighted sits beside it;
  // detached and resolved comments are listed after the last of those.
  const anchorTops = new Map<string, number>();
  for (const t of active) {
    const y = t.status === 'open' ? (threadTop?.(t.id) ?? null) : null;
    if (y !== null) anchorTops.set(t.id, y);
  }
  const anchored = active
    .filter((t) => anchorTops.has(t.id))
    .sort((a, b) => anchorTops.get(a.id)! - anchorTops.get(b.id)!);
  const loose = active.filter((t) => !anchorTops.has(t.id));
  const anchoredKey = anchored.map((t) => `${t.id}@${anchorTops.get(t.id)}`).join(',');

  const rootRef = useRef<HTMLDivElement>(null);
  const viewportRef = useRef<HTMLDivElement>(null);
  const trackRef = useRef<HTMLDivElement>(null);
  const headRef = useRef<HTMLDivElement>(null);
  const restRef = useRef<HTMLDivElement | null>(null);
  const [layout, setLayout] = useState<MarginLayout>({ tops: {}, restTop: 0, height: 0 });
  const [measureTick, setMeasureTick] = useState(0);
  const observer = useRef<ResizeObserver | null>(null);
  if (!observer.current && typeof ResizeObserver !== 'undefined') {
    observer.current = new ResizeObserver(() => setMeasureTick((n) => n + 1));
  }
  useEffect(() => () => observer.current?.disconnect(), []);
  const observe = (el: HTMLElement | null) => {
    if (el) observer.current?.observe(el);
  };

  // Place each card level with its passage, pushed down only as far as it
  // takes not to overlap the card above. The partner tab is a chat column,
  // not a margin layout.
  useLayoutEffect(() => {
    if (tab !== 'comments') return;
    const track = trackRef.current;
    if (!track) return;
    // The track moves with the note's scrolling, as the passages do, so a
    // card's place relative to it does not change when the note scrolls.
    const base = track.getBoundingClientRect().top;
    const head = 0;
    let bottom = head;
    const tops: Record<string, number> = {};
    for (const t of anchored) {
      const desired = anchorTops.get(t.id)! - base - CARD_MARGIN / 2;
      const top = Math.max(desired, bottom + (bottom === head ? 0 : GAP));
      tops[t.id] = Math.round(top);
      bottom = top + (cardRefs.current[t.id]?.offsetHeight ?? 0) + CARD_MARGIN;
    }
    const restTop = Math.round(bottom + (anchored.length > 0 ? GAP : 0));
    const next = { tops, restTop, height: restTop + (restRef.current?.offsetHeight ?? 0) };
    setLayout((prev) => (JSON.stringify(prev) === JSON.stringify(next) ? prev : next));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [anchoredKey, layoutTick, measureTick, threads, histories, streaming, showResolved, tab]);

  // Histories live in the engine; re-fetch them when the set of threads
  // changes (not on every anchor update).
  const threadKey = threads.map((t) => t.id).join(',');
  const loadHistories = useCallback(async () => {
    const entries = await Promise.all(
      threads.map(async (t) => [t.id, await ipc.threadHistory(t.id).catch(() => [])] as const)
    );
    setHistories(Object.fromEntries(entries));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [threadKey]);

  useEffect(() => {
    void loadHistories();
  }, [loadHistories]);

  useEffect(() => {
    const un1 = onCommentDelta((p) => {
      setStreaming((prev) => ({ ...prev, [p.thread_id]: (prev[p.thread_id] ?? '') + p.text }));
    });
    const un2 = onCommentDone((p) => {
      setStreaming((prev) => {
        const next = { ...prev };
        delete next[p.thread_id];
        return next;
      });
      setBusy((cur) => (cur === p.thread_id ? null : cur));
      if (p.error) {
        useToastStore.getState().show(p.error, 'warn');
      }
      void loadHistories();
      void onChanged();
    });
    return () => {
      void un1.then((f) => f());
      void un2.then((f) => f());
    };
  }, [loadHistories, onChanged]);

  // The comment column follows the note's scrolling: the track is shifted by
  // the note's scroll offset (the pane itself never scrolls).
  useLayoutEffect(() => {
    if (tab !== 'comments') return;
    const scroll = noteScrollRef?.current;
    const track = trackRef.current;
    if (!scroll || !track) return;
    const follow = () => {
      track.style.transform = `translateY(${-scroll.scrollTop}px)`;
    };
    follow();
    scroll.addEventListener('scroll', follow, { passive: true });
    return () => scroll.removeEventListener('scroll', follow);
  }, [tab, noteScrollRef]);

  // The note must be able to scroll far enough to show the last card.
  useEffect(() => {
    onMarginHeight?.(tab === 'comments' ? layout.height : 0);
  }, [layout.height, tab, onMarginHeight]);
  useEffect(() => () => onMarginHeight?.(0), [onMarginHeight]);

  // Bring the focused thread's card into view when its text is clicked, by
  // scrolling the note (the cards move with it). Only once the card has been
  // placed beside its passage: a card just created (or a panel just opened)
  // first renders at the top of the column, and scrolling to it there threw
  // the note back to its start.
  const revealPending = useRef<string | null>(null);
  useEffect(() => {
    revealPending.current = activeThreadId;
  }, [activeThreadId]);
  useEffect(() => {
    const id = revealPending.current;
    if (!id || id !== activeThreadId) return;
    const thread = threads.find((t) => t.id === id);
    if (!thread) return;
    // An open comment waits for its highlight (the editor draws it after the
    // thread list arrives) and then for its place in the margin.
    if (thread.status === 'open' && (!anchorTops.has(id) || layout.tops[id] === undefined)) return;
    const card = cardRefs.current[id];
    const viewport = viewportRef.current;
    const scroll = noteScrollRef?.current;
    if (!card || !viewport || !scroll) return;
    revealPending.current = null;
    const c = card.getBoundingClientRect();
    const v = viewport.getBoundingClientRect();
    if (c.top < v.top) scroll.scrollTop -= v.top - c.top + 8;
    else if (c.bottom > v.bottom)
      scroll.scrollTop += Math.min(c.bottom - v.bottom + 8, c.top - v.top);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeThreadId, layout, threads, noteScrollRef]);

  // Scrolling over the comment column scrolls the note, as it always did.
  const forwardWheel = (e: ReactWheelEvent<HTMLDivElement>) => {
    const scroll = noteScrollRef?.current;
    if (!scroll) return;
    const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? scroll.clientHeight : 1;
    scroll.scrollTop += e.deltaY * unit;
  };

  const send = async (threadId: string) => {
    const message = (drafts[threadId] ?? '').trim();
    if (!message) return;
    setBusy(threadId);
    setDrafts((prev) => ({ ...prev, [threadId]: '' }));
    try {
      // The model reads the whole note: make sure it has the text as it is now.
      await onBeforeSend?.();
      await ipc.sendComment(threadId, message);
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
      setBusy(null);
    }
  };

  const accept = async (suggestionId: string) => {
    try {
      // The suggestion is applied to the saved body: save the typing first.
      await onBeforeSend?.();
      const note = await ipc.acceptSuggestion(suggestionId);
      useNotesStore.setState({ currentNote: note, dirty: false });
      await onChanged();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const reject = async (suggestionId: string) => {
    try {
      await ipc.rejectSuggestion(suggestionId);
      await onChanged();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const run = async (action: () => Promise<void>) => {
    try {
      await action();
      await onChanged();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  // Right-click on a comment card: show its passage, resolve or reopen it,
  // delete it (the same as its buttons). Replies inside have their own menu.
  useContextMenu(rootRef, (ctx) => {
    const id = ctx.target.closest<HTMLElement>('[data-thread-card]')?.dataset.threadCard;
    const thread = id ? threads.find((t) => t.id === id) : undefined;
    if (!thread) return null;
    const resolved = thread.status === 'resolved';
    return {
      groups: [
        [{ kind: 'item', label: 'Show in the note', run: () => onFocusThread(thread.id) }],
        [
          resolved
            ? {
                kind: 'item',
                label: 'Reopen',
                run: () => void run(() => ipc.reopenThread(thread.id)),
              }
            : {
                kind: 'item',
                label: 'Resolve',
                run: () => void run(() => ipc.resolveThread(thread.id)),
              },
          { kind: 'item', label: 'Delete comment…', danger: true, run: () => setDeleting(thread) },
        ],
      ],
    };
  });

  const renderThread = (thread: ThreadView, place?: CSSProperties) => {
    const isResolved = thread.status === 'resolved';
    return (
      <div
        className={`card thread-card${thread.id === activeThreadId ? ' active' : ''}${
          isResolved ? ' resolved' : ''
        }`}
        key={thread.id}
        data-thread-card={thread.id}
        ref={(el) => {
          cardRefs.current[thread.id] = el;
          observe(el);
        }}
        style={{ margin: '0.5rem', ...place }}
      >
        <div className="thread-head">
          <button
            className="thread-quote"
            onClick={() => onFocusThread(thread.id)}
            title={isResolved ? 'This comment is resolved' : 'Show this passage in the note'}
          >
            “{thread.anchor_quote.slice(0, 120)}
            {thread.anchor_quote.length > 120 ? '…' : ''}”
            {thread.status === 'detached' && (
              <span
                className="badge badge-warn"
                style={{ marginLeft: '0.4rem' }}
                title="The commented text was deleted from the note"
              >
                detached
              </span>
            )}
          </button>
          <span className="thread-actions">
            {isResolved ? (
              <button
                className="icon-btn"
                onClick={() => void run(() => ipc.reopenThread(thread.id))}
                aria-label="Reopen comment"
                title="Reopen"
              >
                ↺
              </button>
            ) : (
              <button
                className="icon-btn thread-resolve"
                onClick={() => void run(() => ipc.resolveThread(thread.id))}
                aria-label="Resolve comment"
                title="Resolve (archive)"
              >
                <CheckIcon />
              </button>
            )}
            <button
              className="icon-btn thread-delete"
              onClick={() => setDeleting(thread)}
              aria-label="Delete comment"
              title="Delete"
            >
              <CrossIcon />
            </button>
          </span>
        </div>
        {thread.finding && (
          // What the critique found here: the thread's first card.
          <div className="thread-msg assistant critique-finding">
            <AnswerText text={thread.finding} citations={[]} onCite={() => {}} />
          </div>
        )}
        {(histories[thread.id] ?? []).map((m, i, all) =>
          m.role === 'assistant' ? (
            <CollapsibleReply
              key={i}
              className="thread-msg assistant"
              contentKey={m.text}
              initiallyExpanded={i === all.length - 1}
            >
              <AnswerText
                text={m.text}
                citations={m.citations ?? []}
                onCite={(c) => void openCitation(c)}
              />
            </CollapsibleReply>
          ) : (
            <div key={i} className={`thread-msg ${m.role}`}>
              {m.text}
            </div>
          )
        )}
        {streaming[thread.id] !== undefined && (
          <div className="thread-msg assistant">
            <AnswerText text={streaming[thread.id]} citations={[]} onCite={() => {}} />▍
          </div>
        )}
        {busy === thread.id && streaming[thread.id] === undefined && (
          <div className="thread-msg assistant hint">Reading your note and library…</div>
        )}
        {!isResolved &&
          thread.suggestions
            .filter((s) => s.status === 'pending')
            .map((s) => (
              <div key={s.id} className="suggestion-card">
                <div className="card-sub">{s.label ?? 'Proposed edit'}</div>
                <pre className="suggestion-preview">{s.replacement}</pre>
                <div className="form-actions" style={{ marginTop: '0.4rem' }}>
                  <button
                    className="primary-btn"
                    onClick={() => void accept(s.id)}
                    title={
                      s.label
                        ? 'Put this sketch into the note in place of the passage; the previous text is kept in History and any other sketch is set aside'
                        : undefined
                    }
                  >
                    Accept
                  </button>
                  <button className="ghost-btn" onClick={() => void reject(s.id)}>
                    Reject
                  </button>
                </div>
              </div>
            ))}
        {thread.status === 'open' && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void send(thread.id);
            }}
            className="field-row"
            style={{ marginTop: '0.5rem' }}
          >
            <GrowingTextarea
              maxLines={4}
              value={drafts[thread.id] ?? ''}
              onValueChange={(v) => setDrafts((prev) => ({ ...prev, [thread.id]: v }))}
              onSubmit={() => void send(thread.id)}
              placeholder={currentNote ? 'Comment… @ brings in a note' : ''}
              aria-label="Comment on the selected passage"
              style={{ flex: 1, fontSize: '0.82rem' }}
              disabled={busy === thread.id}
            />
            <button type="submit" className="ghost-btn" disabled={busy === thread.id}>
              Send
            </button>
          </form>
        )}
      </div>
    );
  };

  const onTabKey = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    e.preventDefault();
    const next: PanelTab = tab === 'comments' ? 'partner' : 'comments';
    onTabChange(next);
    e.currentTarget.querySelector<HTMLButtonElement>(`#panel-tab-${next}`)?.focus();
  };

  return (
    <div
      ref={rootRef}
      className={`thread-panel thread-margin${tab === 'partner' ? ' partner-mode' : ''}`}
      aria-label="Comments and writing partner"
    >
      <>
        {/* Pinned to the top of the margin: the two tabs, and while there are
            no comments, how to start one. */}
        <div className="thread-margin-head" ref={headRef}>
          <div className="history-header">
            <div
              className="panel-tabs"
              role="tablist"
              aria-label="Comments and partner"
              onKeyDown={onTabKey}
            >
              <button
                role="tab"
                id="panel-tab-comments"
                aria-selected={tab === 'comments'}
                className="panel-tab"
                onClick={() => onTabChange('comments')}
              >
                Comments{threads.length > 0 ? ` (${threads.length})` : ''}
              </button>
              <button
                role="tab"
                id="panel-tab-partner"
                aria-selected={tab === 'partner'}
                className="panel-tab"
                onClick={() => onTabChange('partner')}
              >
                Partner
              </button>
            </div>
            <button className="icon-btn" onClick={onClose} aria-label="Close comments and partner">
              ✕
            </button>
          </div>
          {tab === 'comments' && active.length === 0 && (
            <p className="hint thread-margin-hint">
              Select text in the note and press Comment to start a thread. The commented passage
              stays highlighted and moves with the text as you edit. Resolve a comment (✓) to
              archive it, or delete it (✕).
            </p>
          )}
        </div>
        {tab === 'partner' && (
          <PartnerPanel
            noteId={noteId}
            noteBody={noteBody}
            focusTick={partnerFocusTick}
            onBeforeSend={onBeforeSend}
            onChanged={onChanged}
            onShowComments={() => onTabChange('comments')}
          />
        )}
      </>
      {tab === 'comments' && (
        <div className="thread-viewport" ref={viewportRef} onWheel={forwardWheel}>
          <div className="thread-track" ref={trackRef}>
            {anchored.map((t) =>
              renderThread(t, {
                position: 'absolute',
                left: 0,
                right: 0,
                top: layout.tops[t.id] ?? 0,
              })
            )}
            <div
              ref={(el) => {
                restRef.current = el;
                observe(el);
              }}
              className="thread-rest"
              style={{ position: 'absolute', left: 0, right: 0, top: layout.restTop }}
            >
              {loose.map((t) => renderThread(t))}
              {resolved.length > 0 && (
                <>
                  <button
                    className="thread-resolved-toggle"
                    onClick={() => setShowResolved((v) => !v)}
                    aria-expanded={showResolved}
                  >
                    {showResolved ? '▾' : '▸'} Resolved ({resolved.length})
                  </button>
                  {showResolved && resolved.map((t) => renderThread(t))}
                </>
              )}
            </div>
          </div>
        </div>
      )}
      {deleting && (
        <ConfirmDialog
          title="Delete this comment?"
          message="The comment, its conversation and any proposed edits are deleted. The note's text is not changed. This cannot be undone."
          confirmLabel="Delete comment"
          danger
          onConfirm={() => void run(() => ipc.deleteThread(deleting.id))}
          onClose={() => setDeleting(null)}
        />
      )}
    </div>
  );
}
