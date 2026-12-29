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
import { quoteText, shorten } from '@/lib/clipboardText';
import {
  applyDeltaEvent,
  applyStatusEvent,
  initialStatus,
  resolveVisibleStatus,
  type StatusTracker,
} from '@/lib/chatStatus';
import { ipc, onCommentDelta, onCommentDone, onCommentStatus } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import { scrollToShow } from '@/lib/keepInView';
import { displayModelName } from '@/lib/models';
import { extractFindingSlots, hasHumanSlot } from '@/lib/critiqueSlots';
import { splitCommentEdits, streamingCommentFenceStatus, streamingCommentProse } from '@/lib/draft';
import { computeInlineDiff } from '@/lib/noteDiff';
import type { AskContext, ContextUsed, HistoryMessage, ThreadView } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import AnswerText from '@/components/shared/AnswerText';
import ChatStatusLine from '@/components/shared/ChatStatusLine';
import ContextUsedPill from '@/components/shared/ContextUsedPill';
import CollapsibleReply from './CollapsibleReply';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import { useContextMenu } from '@/components/shared/ContextMenu';
import GrowingTextarea from '@/components/shared/GrowingTextarea';
import SendButton from '@/components/shared/SendButton';
import { useStackStore } from '@/stores/stackStore';
import { DRAFT_THREAD_ID } from './editor/commentAnchors';
import PartnerPanel from './PartnerPanel';

export type PanelTab = 'comments' | 'partner';

export interface DraftComment {
  start: number;
  end: number;
  quote: string;
}

interface ThreadPanelProps {
  noteId: string;
  noteBody: string;
  partnerFocusTick?: number;
  /** Which tab is showing: the comment threads, or the writing partner. */
  tab: PanelTab;
  onTabChange: (tab: PanelTab) => void;
  threads: ThreadView[];
  activeThreadId: string | null;
  /** Ephemeral margin draft before the first send or save-as-note. */
  draftComment?: DraftComment | null;
  onSubmitDraft?: (
    message: string,
    mode: 'ask' | 'note'
  ) => Promise<{ failedThreadId: string; error: string } | void>;
  onCancelDraft?: () => void;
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
  /** Live selection in the note editor (for Partner context). */
  editorSelection?: { from: number; to: number; text: string } | null;
  /** Open inline Diff mode on the note against a snapshot. */
  onShowDiff?: (versionId?: string | null) => void;
  /** Whether Diff mode is open (the partner's Show diff toggles it). */
  diffOpen?: boolean;
  /** Close Diff mode. */
  onHideDiff?: () => void;
  /** Reveal a passage inside the note editor. */
  onRevealQuote?: (quote: string) => void;
  /** Focus and select a `[YOUR TURN: …]` placeholder after inserting a slot. */
  onSlotInserted?: (hintByteOffset: number, insertedText: string) => void;
}

/** Space between cards that would otherwise overlap. */
const GAP = 6;
/** Messages a thread shows before "Show N earlier messages": the latest
    exchange (your reply and its answer). */
const RECENT_MESSAGES = 2;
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
  draftComment = null,
  onSubmitDraft,
  onCancelDraft,
  onFocusThread,
  onChanged,
  onBeforeSend,
  onClose,
  threadTop,
  layoutTick = 0,
  noteScrollRef,
  onMarginHeight,
  editorSelection = null,
  onShowDiff,
  diffOpen,
  onHideDiff,
  onRevealQuote,
  onSlotInserted,
}: ThreadPanelProps) {
  const [histories, setHistories] = useState<Record<string, HistoryMessage[]>>({});
  // Threads whose earlier messages are shown (folded away by default, so a
  // long thread stays short enough to sit beside its passage).
  const [olderShown, setOlderShown] = useState<Record<string, boolean>>({});
  const [streaming, setStreaming] = useState<Record<string, string>>({});
  const [contextByThread, setContextByThread] = useState<Record<string, ContextUsed>>({});
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [draftText, setDraftText] = useState('');
  const [draftBusy, setDraftBusy] = useState(false);
  const [editingSuggestion, setEditingSuggestion] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [trackers, setTrackers] = useState<Record<string, StatusTracker>>({});
  const [busyThreads, setBusyThreads] = useState<Record<string, boolean>>({});
  const [deleting, setDeleting] = useState<ThreadView | null>(null);
  const [showResolved, setShowResolved] = useState(false);
  const currentNote = useNotesStore((s) => s.currentNote);
  const cardRefs = useRef<Record<string, HTMLDivElement | null>>({});
  // A card's reply box shows only on the card in use, so a busy margin stays
  // short; Reply on another card makes it the one in use and focuses its box.
  const composerRefs = useRef<Record<string, HTMLTextAreaElement | null>>({});
  const replyFocus = useRef<string | null>(null);
  const [context, setContext] = useState<AskContext | null>(null);
  const stackStatus = useStackStore((s) => s.status);
  useEffect(() => {
    let live = true;
    void ipc
      .askContext()
      .then((c) => live && setContext(c))
      .catch(() => live && setContext(null));
    return () => {
      live = false;
    };
  }, [stackStatus]);
  const offline = context !== null && (!context.engine_up || !context.comments_model);
  useEffect(() => {
    const id = replyFocus.current;
    if (!id || id !== activeThreadId) return;
    replyFocus.current = null;
    requestAnimationFrame(() => composerRefs.current[id]?.focus());
  }, [activeThreadId]);
  const draftInputRef = useRef<HTMLTextAreaElement>(null);

  const active = threads.filter((t) => t.status !== 'resolved');
  const resolved = threads.filter((t) => t.status === 'resolved');

  useEffect(() => {
    setDraftText('');
    setDraftBusy(false);
    if (draftComment) {
      requestAnimationFrame(() => draftInputRef.current?.focus());
    }
  }, [draftComment]);

  // In the margin, a comment whose passage is highlighted sits beside it;
  // detached and resolved comments are listed after the last of those.
  const anchorTops = new Map<string, number>();
  for (const t of active) {
    const y = t.status === 'open' ? (threadTop?.(t.id) ?? null) : null;
    if (y !== null) anchorTops.set(t.id, y);
  }
  const draftY = draftComment ? (threadTop?.(DRAFT_THREAD_ID) ?? null) : null;
  if (draftY !== null) anchorTops.set(DRAFT_THREAD_ID, draftY);

  type AnchoredEntry =
    { id: string; kind: 'thread'; thread: ThreadView } | { id: string; kind: 'draft' };

  const anchored: AnchoredEntry[] = [
    ...active
      .filter((t) => anchorTops.has(t.id))
      .map((thread) => ({ id: thread.id, kind: 'thread' as const, thread })),
    ...(draftComment && anchorTops.has(DRAFT_THREAD_ID)
      ? [{ id: DRAFT_THREAD_ID, kind: 'draft' as const }]
      : []),
  ].sort((a, b) => anchorTops.get(a.id)! - anchorTops.get(b.id)!);

  const loose = active.filter((t) => !anchorTops.has(t.id));
  const draftLoose = Boolean(draftComment && !anchorTops.has(DRAFT_THREAD_ID));
  const anchoredKey = anchored.map((item) => `${item.id}@${anchorTops.get(item.id)}`).join(',');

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

  // The comment column follows the note's scrolling: the track is shifted by
  // the note's scroll offset (the pane itself never scrolls). The scroll event
  // comes later than the scrolling, so whatever scrolls the note from here, or
  // measures against the track, calls this first: a card placed against a track
  // that lags behind lands in the wrong spot.
  const followNote = useCallback(() => {
    const scroll = noteScrollRef?.current;
    const track = trackRef.current;
    if (scroll && track) track.style.transform = `translateY(${-scroll.scrollTop}px)`;
  }, [noteScrollRef]);

  // Place each card level with its passage, pushed down only as far as it
  // takes not to overlap the card above. The partner tab is a chat column,
  // not a margin layout.
  useLayoutEffect(() => {
    if (tab !== 'comments') return;
    const track = trackRef.current;
    if (!track) return;
    followNote();
    const base = track.getBoundingClientRect().top;
    const height = (id: string) => cardRefs.current[id]?.offsetHeight ?? 0;
    const desiredOf = (id: string) => anchorTops.get(id)! - base - CARD_MARGIN / 2;
    // The comment in use sits level with its passage whatever is above it:
    // the cards before it are pushed up (as far as the top of the page) to
    // make room, and the ones after it down. With none in use, each card is
    // pushed down only as far as it takes not to overlap the one above.
    const activeIndex = anchored.findIndex((item) => item.id === activeThreadId);
    const wanted: number[] = anchored.map((item) => desiredOf(item.id));
    if (activeIndex > 0) {
      let next = wanted[activeIndex];
      for (let i = activeIndex - 1; i >= 0; i--) {
        const id = anchored[i].id;
        wanted[i] = Math.min(wanted[i], next - GAP - CARD_MARGIN - height(id));
        next = wanted[i];
      }
    }
    const head = 0;
    let bottom = head;
    const tops: Record<string, number> = {};
    anchored.forEach((item, i) => {
      const top = Math.max(wanted[i], bottom + (bottom === head ? 0 : GAP));
      tops[item.id] = Math.round(top);
      bottom = top + height(item.id) + CARD_MARGIN;
    });
    const restTop = Math.round(bottom + (anchored.length > 0 ? GAP : 0));
    const next = { tops, restTop, height: restTop + (restRef.current?.offsetHeight ?? 0) };
    setLayout((prev) => (JSON.stringify(prev) === JSON.stringify(next) ? prev : next));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    anchoredKey,
    activeThreadId,
    layoutTick,
    measureTick,
    threads,
    histories,
    streaming,
    showResolved,
    tab,
    draftComment,
    draftText,
    drafts,
    editingSuggestion,
    trackers,
    busyThreads,
  ]);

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
      setTrackers((prev) => ({
        ...prev,
        [p.thread_id]: applyDeltaEvent(prev[p.thread_id]),
      }));
    });
    const un2 = onCommentStatus((p) => {
      if (p.phase === 'clear') {
        setTrackers((prev) => {
          if (!(p.thread_id in prev)) return prev;
          const next = { ...prev };
          delete next[p.thread_id];
          return next;
        });
        setBusyThreads((prev) => {
          if (!(p.thread_id in prev)) return prev;
          const next = { ...prev };
          delete next[p.thread_id];
          return next;
        });
        setBusy((cur) => (cur === p.thread_id ? null : cur));
        return;
      }
      setBusyThreads((prev) => (prev[p.thread_id] ? prev : { ...prev, [p.thread_id]: true }));
      setTrackers((prev) => ({
        ...prev,
        [p.thread_id]: applyStatusEvent(prev[p.thread_id], p.status, p.phase),
      }));
    });
    const un3 = onCommentDone((p) => {
      setStreaming((prev) => {
        const next = { ...prev };
        delete next[p.thread_id];
        return next;
      });
      if (p.context_used) {
        setContextByThread((prev) => ({ ...prev, [p.thread_id]: p.context_used! }));
      }
      setTrackers((prev) => {
        if (!(p.thread_id in prev)) return prev;
        const next = { ...prev };
        delete next[p.thread_id];
        return next;
      });
      setBusyThreads((prev) => {
        if (!(p.thread_id in prev)) return prev;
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
      void un3.then((f) => f());
    };
  }, [loadHistories, onChanged]);

  useLayoutEffect(() => {
    if (tab !== 'comments') return;
    const scroll = noteScrollRef?.current;
    if (!scroll) return;
    followNote();
    scroll.addEventListener('scroll', followNote, { passive: true });
    return () => scroll.removeEventListener('scroll', followNote);
  }, [tab, noteScrollRef, followNote]);

  // The note must be able to scroll far enough to show the last card. The
  // cards start below the pane's head, so its height counts as well.
  useEffect(() => {
    onMarginHeight?.(tab === 'comments' ? layout.height + (headRef.current?.offsetHeight ?? 0) : 0);
  }, [layout.height, measureTick, tab, onMarginHeight]);
  useEffect(() => () => onMarginHeight?.(0), [onMarginHeight]);

  // The head's height and the room for the cards change with the window.
  useEffect(() => {
    const seen = [headRef.current, viewportRef.current].filter((el) => el !== null);
    for (const el of seen) observer.current?.observe(el);
    return () => {
      for (const el of seen) observer.current?.unobserve(el);
    };
  }, [tab]);

  /** Scroll the note so this part of the comment column shows. */
  const scrollIntoColumn = (el: HTMLElement, prefer: 'top' | 'bottom') => {
    const viewport = viewportRef.current;
    const scroll = noteScrollRef?.current;
    if (!viewport || !scroll) return;
    followNote();
    const view = viewport.getBoundingClientRect();
    // A bottom ribbon may float over the foot of the column.
    const ribbon = parseFloat(getComputedStyle(viewport).getPropertyValue('--ribbon-clear')) || 0;
    const by = scrollToShow(
      el.getBoundingClientRect(),
      { top: view.top, bottom: view.bottom - ribbon },
      prefer
    );
    if (by === 0) return;
    scroll.scrollTop += by;
    followNote();
  };

  // Bring the focused thread's card (or draft card) into view when clicked.
  const revealPending = useRef<string | null>(null);
  useEffect(() => {
    revealPending.current = activeThreadId;
  }, [activeThreadId]);
  useEffect(() => {
    const id = revealPending.current;
    if (!id || id !== activeThreadId) return;
    const isDraft = id === DRAFT_THREAD_ID;
    const thread = isDraft ? null : threads.find((t) => t.id === id);
    if (!isDraft && !thread) return;
    if (
      (isDraft || thread?.status === 'open') &&
      (!anchorTops.has(id) || layout.tops[id] === undefined)
    ) {
      return;
    }
    const card = cardRefs.current[id];
    if (!card || !viewportRef.current || !noteScrollRef?.current) return;
    revealPending.current = null;
    scrollIntoColumn(card, 'top');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeThreadId, layout, threads, noteScrollRef, draftComment]);

  // The box being typed in stays on screen while its card grows (an answer
  // streaming in above it, a longer reply), until the user looks elsewhere:
  // scrolls, or presses or focuses something outside it. Typing takes it up
  // again. The column cannot scroll itself, so nothing else would do it.
  const typingIn = useRef<HTMLElement | null>(null);
  // A sent draft becomes a thread, whose reply box takes over from the draft's.
  const draftSent = useRef(false);
  const stopFollowing = useCallback(() => {
    typingIn.current = null;
    draftSent.current = false;
  }, []);
  const keepTypingInView = () => {
    if (typingIn.current && !typingIn.current.isConnected) typingIn.current = null;
    const box = activeThreadId ? composerRefs.current[activeThreadId] : null;
    if (draftSent.current && box) {
      draftSent.current = false;
      typingIn.current = box;
    }
    const el = typingIn.current;
    if (el) scrollIntoColumn(el.closest<HTMLElement>('form, .suggestion-card') ?? el, 'bottom');
  };
  const followTyping = (target: EventTarget) => {
    if (target instanceof HTMLTextAreaElement) {
      typingIn.current = target;
      keepTypingInView();
    } else if (!(target instanceof Element && target.closest('form'))) {
      stopFollowing();
    }
  };
  useEffect(() => {
    keepTypingInView();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [layout, measureTick, activeThreadId, threads, draftText, drafts, editingSuggestion]);
  useEffect(() => {
    const scroll = noteScrollRef?.current;
    if (!scroll) return;
    const events = ['wheel', 'pointerdown', 'focusin'] as const;
    for (const name of events) scroll.addEventListener(name, stopFollowing, { passive: true });
    return () => {
      for (const name of events) scroll.removeEventListener(name, stopFollowing);
    };
  }, [noteScrollRef, stopFollowing]);

  // Scrolling over the comment column scrolls the note, as it always did.
  const forwardWheel = (e: ReactWheelEvent<HTMLDivElement>) => {
    stopFollowing();
    const scroll = noteScrollRef?.current;
    if (!scroll) return;
    const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? scroll.clientHeight : 1;
    scroll.scrollTop += e.deltaY * unit;
  };

  const submitDraft = async (mode: 'ask' | 'note') => {
    const message = draftText.trim();
    if (!message || draftBusy || !onSubmitDraft) return;
    setDraftBusy(true);
    draftSent.current = true;
    try {
      const outcome = await onSubmitDraft(message, mode);
      if (outcome?.failedThreadId) {
        setDrafts((prev) => ({ ...prev, [outcome.failedThreadId]: message }));
        useToastStore.getState().show(outcome.error, 'warn');
      }
    } catch (e) {
      draftSent.current = false;
      useToastStore.getState().show(String(e), 'warn');
    } finally {
      setDraftBusy(false);
    }
  };

  const send = async (threadId: string) => {
    const message = (drafts[threadId] ?? '').trim();
    if (!message) return;
    setBusy(threadId);
    setBusyThreads((prev) => ({ ...prev, [threadId]: true }));
    setTrackers((prev) => ({ ...prev, [threadId]: initialStatus('Reading note…') }));
    setDrafts((prev) => ({ ...prev, [threadId]: '' }));
    try {
      // The model reads the whole note: make sure it has the text as it is now.
      await onBeforeSend?.();
      await ipc.sendComment(threadId, message);
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
      setBusy(null);
      setBusyThreads((prev) => {
        const next = { ...prev };
        delete next[threadId];
        return next;
      });
      setTrackers((prev) => {
        const next = { ...prev };
        delete next[threadId];
        return next;
      });
    }
  };

  const stop = (threadId: string) => {
    void ipc.stopTurn('comment', threadId).catch(() => {});
  };

  /** Take queued comments back into the reply box (offline). */
  const takeBack = async (thread: ThreadView) => {
    try {
      const text = await ipc.cancelWaitingComments(thread.id);
      setDrafts((prev) => ({
        ...prev,
        [thread.id]: [prev[thread.id]?.trim(), text].filter(Boolean).join('\n\n'),
      }));
      replyFocus.current = thread.id;
      onFocusThread(thread.id);
      await loadHistories();
      await onChanged();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const accept = async (
    suggestionId: string,
    customReplacement: string | null,
    slotInsertInfo: { hintStart: number; text: string } | null
  ) => {
    try {
      // The suggestion is applied to the saved body: save the typing first.
      await onBeforeSend?.();
      const note = await ipc.acceptSuggestion(suggestionId, customReplacement);
      useNotesStore.getState().adoptNote(note);
      setEditingSuggestion((prev) => {
        if (!(suggestionId in prev)) return prev;
        const next = { ...prev };
        delete next[suggestionId];
        return next;
      });
      await onChanged();
      if (slotInsertInfo) {
        requestAnimationFrame(() =>
          onSlotInserted?.(slotInsertInfo.hintStart, slotInsertInfo.text)
        );
      }
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const reject = async (suggestionId: string) => {
    try {
      await ipc.rejectSuggestion(suggestionId);
      setEditingSuggestion((prev) => {
        if (!(suggestionId in prev)) return prev;
        const next = { ...prev };
        delete next[suggestionId];
        return next;
      });
      await onChanged();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const insertSlot = async (thread: ThreadView, slotText: string) => {
    try {
      await onBeforeSend?.();
      const note = await ipc.insertThreadSlot(thread.id, slotText);
      useNotesStore.getState().adoptNote(note);
      await onChanged();
      requestAnimationFrame(() => onSlotInserted?.(thread.anchor_start, slotText));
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

  const isThreadEmpty = (t: ThreadView) =>
    !t.finding &&
    !t.user_note &&
    (histories[t.id]?.length ?? 0) === 0 &&
    t.suggestions.length === 0;

  const requestDelete = (thread: ThreadView) => {
    if (isThreadEmpty(thread)) {
      void run(() => ipc.deleteThread(thread.id));
    } else {
      setDeleting(thread);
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
          {
            kind: 'item',
            label: isThreadEmpty(thread) ? 'Delete comment' : 'Delete comment…',
            danger: true,
            run: () => requestDelete(thread),
          },
        ],
      ],
    };
  });

  const renderDraftCard = (place?: CSSProperties) => {
    if (!draftComment) return null;
    return (
      <div
        className="card thread-card active"
        key={DRAFT_THREAD_ID}
        ref={(el) => {
          cardRefs.current[DRAFT_THREAD_ID] = el;
          observe(el);
        }}
        style={{ margin: '0.5rem', ...place }}
      >
        <div className="thread-head">
          <span className="thread-quote">“{shorten(quoteText(draftComment.quote))}”</span>
          <span className="thread-actions">
            <button
              className="icon-btn thread-delete"
              onClick={() => onCancelDraft?.()}
              aria-label="Discard comment"
              title="Discard (Escape)"
            >
              <CrossIcon />
            </button>
          </span>
        </div>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void submitDraft('ask');
          }}
          style={{ marginTop: '0.45rem' }}
        >
          <GrowingTextarea
            ref={draftInputRef}
            maxLines={4}
            value={draftText}
            onValueChange={setDraftText}
            onSubmit={() => void submitDraft('ask')}
            onKeyDown={(e) => {
              if (e.key === 'Escape' && !draftText.trim()) {
                e.preventDefault();
                onCancelDraft?.();
              }
            }}
            placeholder="Ask about this passage, or keep a margin note… @ brings in a note"
            aria-label="Comment on the selected passage"
            style={{ width: '100%', fontSize: '0.82rem' }}
            disabled={draftBusy}
          />
          <div className="form-actions" style={{ marginTop: '0.45rem' }}>
            <button type="submit" className="primary-btn" disabled={draftBusy || !draftText.trim()}>
              Send
            </button>
            <button
              type="button"
              className="ghost-btn"
              disabled={draftBusy || !draftText.trim()}
              onClick={() => void submitDraft('note')}
              title="Save this as your own margin note without asking the assistant"
            >
              Keep as note
            </button>
          </div>
        </form>
      </div>
    );
  };

  const renderThread = (thread: ThreadView, place?: CSSProperties) => {
    const isResolved = thread.status === 'resolved';
    const slots = !isResolved && thread.finding ? extractFindingSlots(thread.finding) : [];
    const liveStream = streaming[thread.id];
    const visibleStream = liveStream !== undefined ? streamingCommentProse(liveStream) : '';
    const fenceStatus = liveStream !== undefined ? streamingCommentFenceStatus(liveStream) : null;
    const isThreadBusy =
      busy === thread.id || Boolean(busyThreads[thread.id]) || liveStream !== undefined;
    const statusLine = resolveVisibleStatus(
      isThreadBusy,
      visibleStream,
      fenceStatus,
      trackers[thread.id],
      'Reading note…'
    );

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
            “{shorten(quoteText(thread.anchor_quote))}”
            {thread.status === 'detached' && (
              <span
                className="badge badge-warn"
                style={{ marginLeft: '0.4rem' }}
                title="The commented text was deleted from the note"
              >
                detached
              </span>
            )}
            {thread.revision_id && !isResolved && (
              <span
                className="badge"
                style={{ marginLeft: '0.4rem' }}
                title="A change your writing partner proposed with Revise"
              >
                revision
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
              onClick={() => requestDelete(thread)}
              aria-label="Delete comment"
              title="Delete"
            >
              <CrossIcon />
            </button>
          </span>
        </div>
        {thread.user_note && <div className="thread-msg user">{thread.user_note}</div>}
        {thread.finding && (
          // What the critique found here: the thread's first card.
          <div className="thread-msg assistant critique-finding">
            <AnswerText text={thread.finding} citations={[]} onCite={() => {}} />
            {slots.length > 0 && thread.status === 'open' && (
              <div className="critique-slot-actions">
                {slots.map((slot, idx) => (
                  <button
                    key={idx}
                    type="button"
                    className="ghost-btn"
                    onClick={() => void insertSlot(thread, slot.text)}
                    title="Insert this sketch into the note and select the [YOUR TURN: …] slot to fill in"
                  >
                    {slots.length === 1
                      ? 'Insert & fill in'
                      : `Insert ${slot.label || 'slot'} & fill in`}
                  </button>
                ))}
              </div>
            )}
          </div>
        )}
        {(() => {
          const all = histories[thread.id] ?? [];
          const hidden =
            all.length > RECENT_MESSAGES && !olderShown[thread.id]
              ? all.length - RECENT_MESSAGES
              : 0;
          if (all.length <= RECENT_MESSAGES) return null;
          return (
            <button
              type="button"
              className="link-btn thread-older"
              aria-expanded={hidden === 0}
              onClick={() => setOlderShown((prev) => ({ ...prev, [thread.id]: !prev[thread.id] }))}
            >
              {hidden > 0
                ? `Show ${hidden} earlier ${hidden === 1 ? 'message' : 'messages'}`
                : 'Hide earlier messages'}
            </button>
          );
        })()}
        {(histories[thread.id] ?? []).map((m, i, all) => {
          if (
            all.length > RECENT_MESSAGES &&
            !olderShown[thread.id] &&
            i < all.length - RECENT_MESSAGES
          ) {
            return null;
          }
          if (m.role === 'assistant' && thread.waiting > 0 && i === all.length - 1) {
            // The offline placeholder: the comment is queued, not lost.
            return (
              <div key={i} className="thread-msg assistant thread-queued" role="status">
                <span>{m.text}</span>
                <button
                  type="button"
                  className="link-btn"
                  onClick={() => void takeBack(thread)}
                  title="Take the waiting comment back into the reply box"
                >
                  Take back
                </button>
              </div>
            );
          }
          if (m.role !== 'assistant') {
            return (
              <div key={i} className={`thread-msg ${m.role}`}>
                {m.text}
              </div>
            );
          }
          const { prose, editCount } = splitCommentEdits(m.text);
          return (
            <CollapsibleReply
              key={i}
              className="thread-msg assistant"
              contentKey={prose || m.text}
              initiallyExpanded={i === all.length - 1}
            >
              {prose.trim() !== '' ? (
                <AnswerText
                  text={prose}
                  citations={m.citations ?? []}
                  onCite={(c) => void openCitation(c)}
                />
              ) : (
                <span className="hint">
                  {editCount === 1
                    ? 'Proposed an edit below.'
                    : `Proposed ${editCount} edit options below.`}
                </span>
              )}
              {i === all.length - 1 && contextByThread[thread.id] && (
                <ContextUsedPill context={contextByThread[thread.id]} />
              )}
            </CollapsibleReply>
          );
        })}
        {visibleStream.trim() !== '' && (
          <div className="thread-msg assistant">
            <AnswerText text={visibleStream} citations={[]} onCite={() => {}} />
            {!statusLine && '▍'}
          </div>
        )}
        {statusLine && <ChatStatusLine status={statusLine} compact />}
        {!isResolved &&
          thread.suggestions
            .filter((s) => s.status === 'pending')
            .map((s) => {
              const isEditing = s.id in editingSuggestion;
              const targetText = isEditing ? editingSuggestion[s.id] : s.replacement;
              const isSlot = hasHumanSlot(targetText);
              const diffParts = isEditing
                ? []
                : computeInlineDiff(thread.anchor_quote, s.replacement);
              return (
                <div key={s.id} className="suggestion-card">
                  <div className="card-sub">{s.label ?? 'Proposed edit'}</div>
                  {isEditing ? (
                    <GrowingTextarea
                      maxLines={8}
                      value={editingSuggestion[s.id]}
                      onValueChange={(v) =>
                        setEditingSuggestion((prev) => ({ ...prev, [s.id]: v }))
                      }
                      onSubmit={() => {
                        if (editingSuggestion[s.id].trim()) {
                          void accept(
                            s.id,
                            editingSuggestion[s.id],
                            isSlot ? { hintStart: thread.anchor_start, text: targetText } : null
                          );
                        }
                      }}
                      className="suggestion-edit"
                      aria-label="Edit proposed replacement"
                    />
                  ) : (
                    <div className="suggestion-diff">
                      {diffParts.length > 0 ? (
                        diffParts.map((part, idx) =>
                          part.removed ? (
                            <del key={idx} className="diff-del-inline">
                              {part.text}
                            </del>
                          ) : part.added ? (
                            <ins key={idx} className="diff-add-inline">
                              {part.text}
                            </ins>
                          ) : (
                            <span key={idx}>{part.text}</span>
                          )
                        )
                      ) : (
                        <span>{s.replacement}</span>
                      )}
                    </div>
                  )}
                  <div className="form-actions" style={{ marginTop: '0.4rem' }}>
                    <button
                      className="primary-btn"
                      disabled={isEditing && !editingSuggestion[s.id].trim()}
                      onClick={() =>
                        void accept(
                          s.id,
                          isEditing ? editingSuggestion[s.id] : null,
                          isSlot ? { hintStart: thread.anchor_start, text: targetText } : null
                        )
                      }
                      title={
                        isSlot
                          ? 'Insert into the note and select the [YOUR TURN: …] slot to fill in'
                          : s.label
                            ? 'Put this sketch into the note in place of the passage; the previous text is kept in History and any other sketch is set aside'
                            : undefined
                      }
                    >
                      {isSlot ? 'Insert & fill in' : 'Accept'}
                    </button>
                    {isEditing ? (
                      <button
                        type="button"
                        className="ghost-btn"
                        onClick={() =>
                          setEditingSuggestion((prev) => {
                            const next = { ...prev };
                            delete next[s.id];
                            return next;
                          })
                        }
                      >
                        Cancel
                      </button>
                    ) : (
                      <>
                        <button
                          type="button"
                          className="ghost-btn"
                          onClick={() =>
                            setEditingSuggestion((prev) => ({ ...prev, [s.id]: s.replacement }))
                          }
                        >
                          Edit
                        </button>
                        <button className="ghost-btn" onClick={() => void reject(s.id)}>
                          Reject
                        </button>
                      </>
                    )}
                  </div>
                </div>
              );
            })}
        {thread.status === 'open' &&
          (thread.id === activeThreadId ||
          isThreadBusy ||
          (drafts[thread.id] ?? '').trim() !== '' ? (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void send(thread.id);
              }}
              className="field-row"
              style={{ marginTop: '0.5rem' }}
            >
              <GrowingTextarea
                ref={(el) => {
                  composerRefs.current[thread.id] = el;
                }}
                maxLines={4}
                value={drafts[thread.id] ?? ''}
                onValueChange={(v) => setDrafts((prev) => ({ ...prev, [thread.id]: v }))}
                onSubmit={() => void send(thread.id)}
                placeholder={
                  offline
                    ? 'Comment… (saved and answered once a model can be reached)'
                    : currentNote
                      ? 'Comment… @ brings in a note'
                      : ''
                }
                aria-label="Comment on the selected passage"
                style={{ flex: 1, fontSize: '0.82rem' }}
                disabled={isThreadBusy}
              />
              <SendButton
                busy={isThreadBusy}
                onStop={() => stop(thread.id)}
                disabled={!(drafts[thread.id] ?? '').trim()}
                className="ghost-btn"
              />
            </form>
          ) : (
            <button
              type="button"
              className="link-btn thread-reply-link"
              onClick={() => {
                replyFocus.current = thread.id;
                onFocusThread(thread.id);
              }}
            >
              Reply
            </button>
          ))}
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
                Comments{active.length > 0 ? ` (${active.length})` : ''}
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
          {tab === 'comments' && offline && (
            <p className="hint thread-margin-hint thread-offline" role="status">
              {context && !context.engine_up
                ? 'The engine is not running.'
                : 'No comments model is set (Settings → AI models).'}{' '}
              Comments you send are saved and answered automatically once a model can be reached.
              The partner and Ask need a connection.
            </p>
          )}
          {tab === 'comments' && !offline && context?.comments_model && (
            <p
              className="hint thread-model"
              title="Comments, the note and the passages retrieved for them are sent to this model (Settings → AI models)"
            >
              Comments answered by {displayModelName(context.comments_model)}
            </p>
          )}
          {tab === 'comments' && active.length === 0 && !draftComment && (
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
            openCommentCount={active.length}
            editorSelection={editorSelection}
            onBeforeSend={onBeforeSend}
            onChanged={onChanged}
            onShowComments={() => onTabChange('comments')}
            onShowDiff={onShowDiff}
            diffOpen={diffOpen}
            onHideDiff={onHideDiff}
            onRevealQuote={onRevealQuote}
          />
        )}
      </>
      {tab === 'comments' && (
        <div
          className="thread-viewport"
          ref={viewportRef}
          onWheel={forwardWheel}
          onFocus={(e) => followTyping(e.target)}
          onInput={(e) => followTyping(e.target)}
          onPointerDown={(e) => {
            // A press in a box focuses it, which is what takes it up.
            if (!(e.target instanceof HTMLTextAreaElement)) followTyping(e.target);
          }}
        >
          <div className="thread-track" ref={trackRef}>
            {anchored.map((item) => {
              const place: CSSProperties = {
                position: 'absolute',
                left: 0,
                right: 0,
                top: layout.tops[item.id] ?? 0,
              };
              return item.kind === 'draft'
                ? renderDraftCard(place)
                : renderThread(item.thread, place);
            })}
            <div
              ref={(el) => {
                restRef.current = el;
                observe(el);
              }}
              className="thread-rest"
              style={{ position: 'absolute', left: 0, right: 0, top: layout.restTop }}
            >
              {draftLoose && renderDraftCard()}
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
