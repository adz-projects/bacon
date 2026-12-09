import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type RefObject,
} from 'react';
import { resolveVisibleStatus } from '@/lib/chatStatus';
import { nextStickyState } from '@/lib/stickyScroll';
import { ipc } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import {
  claimsNoteWritten,
  splitDrafts,
  streamingPartnerFenceStatus,
  streamingProse,
} from '@/lib/draft';
import { groupByProvider, modelKey, modelLabel, parseModelKey, sameModel } from '@/lib/models';
import {
  critiqueMessage,
  DEFAULT_CRITIQUE_OPTIONS,
  GENRES,
  STAGES,
  type CritiqueOptions,
  type Genre,
  type Stage,
} from '@/lib/critiqueOptions';
import type {
  AskContext,
  HistoryMessage,
  ModelInfo,
  PartnerSelection,
  PartnerSettings,
} from '@/lib/types';
import { useConfigStore } from '@/stores/configStore';
import { useNotesStore } from '@/stores/notesStore';
import { usePartnerStore } from '@/stores/partnerStore';
import { useStackStore } from '@/stores/stackStore';
import { useToastStore } from '@/stores/toastStore';
import AnswerText from '@/components/shared/AnswerText';
import ChatStatusLine from '@/components/shared/ChatStatusLine';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import GrowingTextarea from '@/components/shared/GrowingTextarea';
import SendButton from '@/components/shared/SendButton';
import FloatingPanel from './editor/FloatingPanel';

const DEFAULT_SETTINGS: PartnerSettings = {
  model: null,
  effort: null,
  critique_brief: false,
  protected_spans: [],
  pending_revision: null,
};

interface PartnerPanelProps {
  noteId: string;
  /** The live note body in the editor (may lead the saved store by 600ms). */
  noteBody: string;
  /** Bumped by the Partner shortcut so pressing it focuses the composer. */
  focusTick?: number;
  /** Number of open margin comments on this note. */
  openCommentCount?: number;
  /** Live selection in the editor, if any. */
  editorSelection?: { from: number; to: number; text: string } | null;
  /** Saves the note before a send or an apply, so the model reads the latest text. */
  onBeforeSend?: () => Promise<void>;
  /** Reload the comment list (an apply re-anchors the threads). */
  onChanged: () => Promise<void>;
  /** Switch the pane to the comments tab (where a critique's findings are). */
  onShowComments?: () => void;
  /** Open inline Diff mode against a snapshot. */
  onShowDiff?: (versionId?: string | null) => void;
  /** Whether Diff mode is open, so the chat's Show diff reads Hide diff. */
  diffOpen?: boolean;
  /** Close Diff mode. */
  onHideDiff?: () => void;
  /** Scroll the note editor to a passage. */
  onRevealQuote?: (quote: string) => void;
}

/** Partner mode: plan a piece of writing in conversation. Send talks (and
    becomes Stop while the partner answers); the menu beside it holds the
    rest. Write puts the partner's text into an empty note after a version
    snapshot; Revise marks its changes in the note as suggestions to accept or
    reject, one by one or all at once. Critique has the partner read the note
    as an editor: the card sets genre, stage and checks, the partner proposes
    a brief, and Run critique returns the memo here and marks the findings in
    the note as comment threads (`critique.rs`). */
export default function PartnerPanel({
  noteId,
  noteBody,
  focusTick = 0,
  openCommentCount = 0,
  editorSelection = null,
  onBeforeSend,
  onChanged,
  onShowComments,
  onShowDiff,
  diffOpen = false,
  onHideDiff,
  onRevealQuote,
}: PartnerPanelProps) {
  const [context, setContext] = useState<AskContext | null>(null);
  const [messages, setMessages] = useState<HistoryMessage[]>([]);
  const [resetting, setResetting] = useState(false);
  const [settings, setSettings] = useState<PartnerSettings>(DEFAULT_SETTINGS);
  const [protectedOpen, setProtectedOpen] = useState(false);
  const [dismissedSelKey, setDismissedSelKey] = useState('');
  const [menuOpen, setMenuOpen] = useState(false);
  const [critiqueOpen, setCritiqueOpen] = useState(false);
  const [critiqueOptions, setCritiqueOptions] = useState<CritiqueOptions>(DEFAULT_CRITIQUE_OPTIONS);
  const [reviewing, setReviewing] = useState(false);
  const menuAnchorRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  // The switched-on models of every provider (refetched when they change).
  const providersKey = useConfigStore((s) =>
    JSON.stringify(s.config?.providers.map((p) => [p.id, p.name, p.models, p.disabled_models]))
  );
  const [models, setModels] = useState<ModelInfo[]>([]);

  const streaming = usePartnerStore((s) => s.streaming[noteId] ?? '');
  const busy = usePartnerStore((s) => s.busy[noteId] ?? null);
  const tracker = usePartnerStore((s) => s.status[noteId]);
  const error = usePartnerStore((s) => s.error[noteId] ?? null);
  const input = usePartnerStore((s) => s.input[noteId] ?? '');
  const doneSeq = usePartnerStore((s) => s.doneSeq[noteId] ?? 0);
  const lastVersionId = usePartnerStore((s) => s.lastVersionId[noteId] ?? null);
  const setVisibleNote = usePartnerStore((s) => s.setVisibleNote);
  const setBusy = usePartnerStore((s) => s.setBusy);
  const setError = usePartnerStore((s) => s.setError);
  const setInput = usePartnerStore((s) => s.setInput);
  const clearNote = usePartnerStore((s) => s.clearNote);

  const stackStatus = useStackStore((s) => s.status);
  const activeProviderId = useConfigStore((s) => s.config?.active_provider_id);
  // Where a partner chat starts: the Writing partner model in Settings → AI models.
  const partnerDefault = useConfigStore((s) => s.config?.ai_defaults?.partner.model ?? null);

  const scrollRef = useRef<HTMLDivElement>(null);
  const stickyBottomRef = useRef(true);
  const lastScrollTopRef = useRef(0);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const noteRef = useRef(noteId);
  noteRef.current = noteId;
  const onChangedRef = useRef(onChanged);
  onChangedRef.current = onChanged;

  const hasText = noteBody.trim().length > 0;
  const degraded = context !== null && (!context.engine_up || !context.provider_name);

  const selKey = editorSelection
    ? `${editorSelection.from}:${editorSelection.to}:${editorSelection.text}`
    : '';
  useEffect(() => {
    if (selKey) setDismissedSelKey('');
  }, [selKey]);
  const activeSelection: PartnerSelection | null =
    editorSelection && selKey !== dismissedSelKey
      ? { start: editorSelection.from, quote: editorSelection.text }
      : null;

  useEffect(() => {
    setVisibleNote(noteId);
    return () => setVisibleNote(null);
  }, [noteId, setVisibleNote]);

  const loadHistory = useCallback(async (target: string, initial: boolean) => {
    try {
      const history = await ipc.partnerHistory(target);
      if (noteRef.current === target) setMessages(history);
    } catch (e) {
      if (noteRef.current !== target) return;
      if (initial) setMessages([]);
      usePartnerStore.getState().setError(target, String(e));
    }
  }, []);

  useEffect(() => {
    setMessages([]);
    setProtectedOpen(false);
    stickyBottomRef.current = true;
    lastScrollTopRef.current = 0;
    void loadHistory(noteId, true);
  }, [noteId, loadHistory]);

  useEffect(() => {
    if (doneSeq === 0) return;
    void loadHistory(noteId, false);
    // A Write / Revise turn may have rewritten the note and re-anchored its threads.
    void onChangedRef.current().catch(() => {});
  }, [noteId, doneSeq, loadHistory]);

  // This chat's own model and effort (the app default until chosen).
  useEffect(() => {
    let cancelled = false;
    setSettings(DEFAULT_SETTINGS);
    void ipc
      .partnerSettings(noteId)
      .then((s) => {
        if (!cancelled) setSettings(s);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [noteId]);

  // A critique turn sets or clears the waiting brief and protected spans; a
  // Revise leaves changes to review, which the comments tab may take one by one.
  useEffect(() => {
    if (doneSeq === 0 && openCommentCount === 0) return;
    let cancelled = false;
    void ipc
      .partnerSettings(noteId)
      .then((s) => {
        if (!cancelled) {
          setSettings((prev) => ({
            ...prev,
            critique_brief: s.critique_brief,
            protected_spans: s.protected_spans,
            pending_revision: s.pending_revision,
          }));
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [noteId, doneSeq, openCommentCount]);

  useEffect(() => {
    let live = true;
    void ipc
      .listModels()
      .then((list) => live && setModels(list))
      .catch(() => live && setModels([]));
    return () => {
      live = false;
    };
  }, [providersKey]);

  const choose = async (next: PartnerSettings) => {
    const target = noteId;
    const before = settings;
    setSettings(next);
    try {
      await ipc.setPartnerSettings(target, next.model, next.effort);
    } catch (e) {
      if (noteRef.current === target) setSettings(before);
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  useEffect(() => {
    let cancelled = false;
    void ipc
      .askContext()
      .then((ctx) => {
        if (!cancelled) setContext(ctx);
      })
      .catch(() => {
        if (!cancelled) setContext(null);
      });
    return () => {
      cancelled = true;
    };
  }, [noteId, stackStatus, activeProviderId]);

  useEffect(() => {
    inputRef.current?.focus();
  }, [noteId, focusTick]);

  useEffect(() => {
    setCritiqueOpen(false);
    setMenuOpen(false);
  }, [noteId]);

  const visibleStream = streamingProse(streaming);
  const fenceStatus = streaming ? streamingPartnerFenceStatus(streaming) : null;
  const statusLine = resolveVisibleStatus(
    busy !== null,
    visibleStream,
    fenceStatus,
    tracker,
    'Reading note…'
  );

  const scrollToBottom = useCallback(() => {
    const el = scrollRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
    lastScrollTopRef.current = el.scrollTop;
  }, []);

  const handleTranscriptScroll = useCallback(() => {
    const el = scrollRef.current;
    if (!el) return;
    stickyBottomRef.current = nextStickyState(
      stickyBottomRef.current,
      lastScrollTopRef.current,
      el
    );
    lastScrollTopRef.current = el.scrollTop;
  }, []);

  // The transcript scrolls inside the sticky margin column, never the note itself.
  // Follow incoming output only while the reader is at the bottom so scrolling
  // back up during generation stays where they put it.
  useEffect(() => {
    if (stickyBottomRef.current) {
      scrollToBottom();
    }
  }, [messages, streaming, busy, statusLine, scrollToBottom]);

  const send = async () => {
    const target = noteId;
    const message = input.trim();
    if (!message || busy || degraded) return;
    setError(target, null);
    stickyBottomRef.current = true;
    setBusy(target, 'chat', 'Reading note…');
    setInput(target, '');
    const optimistic: HistoryMessage = { role: 'user', text: message, citations: [] };
    setMessages((prev) => [...prev, optimistic]);
    try {
      await onBeforeSend?.();
      await ipc.sendPartner(target, message, activeSelection);
    } catch (e) {
      setBusy(target, null);
      setError(target, String(e));
      if (!usePartnerStore.getState().input[target]) {
        setInput(target, message);
      }
      if (noteRef.current === target) {
        setMessages((prev) => (prev[prev.length - 1] === optimistic ? prev.slice(0, -1) : prev));
      }
    }
  };

  /** Write / Revise: what was typed (if anything) plus the instruction to
      write the note. */
  const write = async (asNewNote = false) => {
    const target = noteId;
    if (busy || degraded) return;
    const message = input.trim();
    setError(target, null);
    stickyBottomRef.current = true;
    setBusy(target, 'write', 'Reading note…');
    setInput(target, '');
    const shown =
      message ||
      (asNewNote
        ? 'Write this up as a new note.'
        : hasText
          ? 'Revise the note now.'
          : 'Write the note now.');
    const optimistic: HistoryMessage = { role: 'user', text: shown, citations: [] };
    setMessages((prev) => [...prev, optimistic]);
    try {
      await onBeforeSend?.();
      await ipc.writeWithPartner(target, message || null, asNewNote, activeSelection);
    } catch (e) {
      setBusy(target, null);
      setError(target, String(e));
      if (message && !usePartnerStore.getState().input[target]) setInput(target, message);
      if (noteRef.current === target) {
        setMessages((prev) => (prev[prev.length - 1] === optimistic ? prev.slice(0, -1) : prev));
      }
    }
  };

  /** Critique (the brief) or, once a brief is waiting, Run critique. What was
      typed goes with the click: options before a brief, corrections before
      a run. */
  const critique = async (composed?: string) => {
    const target = noteId;
    if (busy || degraded || !hasText) return;
    const run = settings.critique_brief;
    const message = (composed ?? input).trim();
    setError(target, null);
    stickyBottomRef.current = true;
    setBusy(target, 'critique', 'Reading note…');
    setInput(target, '');
    const shown = message || (run ? 'Run the critique.' : 'Critique this note.');
    const optimistic: HistoryMessage = { role: 'user', text: shown, citations: [] };
    setMessages((prev) => [...prev, optimistic]);
    setCritiqueOpen(false);
    try {
      await onBeforeSend?.();
      await ipc.critiqueWithPartner(target, message || null, run);
    } catch (e) {
      setBusy(target, null);
      setError(target, String(e));
      if (message && !usePartnerStore.getState().input[target]) setInput(target, message);
      if (noteRef.current === target) {
        setMessages((prev) => (prev[prev.length - 1] === optimistic ? prev.slice(0, -1) : prev));
      }
    }
  };

  const stop = () => {
    void ipc.stopTurn('partner', noteId).catch(() => {});
  };

  const refreshRevision = async () => {
    const target = noteId;
    const s = await ipc.partnerSettings(target).catch(() => null);
    if (s && noteRef.current === target) {
      setSettings((prev) => ({ ...prev, pending_revision: s.pending_revision }));
    }
  };

  /** Accept or reject every change a Revise marked in the note. */
  const settleRevision = async (accept: boolean) => {
    const revision = settings.pending_revision;
    if (!revision || reviewing) return;
    setReviewing(true);
    try {
      await onBeforeSend?.();
      if (accept) {
        const done = await ipc.acceptRevision(noteId, revision.id);
        useNotesStore.setState({ currentNote: done.note, dirty: false });
        const skipped =
          done.skipped > 0
            ? ` ${done.skipped} could not be placed: their passage is gone from the note.`
            : '';
        useToastStore
          .getState()
          .show(
            `Accepted ${done.applied} change${done.applied === 1 ? '' : 's'}. The text before is in History.${skipped}`,
            'info',
            onShowDiff ? { label: 'Show diff', run: () => onShowDiff(null) } : undefined
          );
      } else {
        await ipc.rejectRevision(noteId, revision.id);
      }
      await onChanged();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    } finally {
      setReviewing(false);
      await refreshRevision();
    }
  };

  const cancelBrief = async () => {
    setCritiqueOpen(false);
    try {
      await ipc.cancelCritiqueBrief(noteId);
      setSettings((prev) => ({ ...prev, critique_brief: false }));
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const undoWrite = async (versionId: string) => {
    try {
      await onBeforeSend?.();
      const restored = await ipc.restoreVersion(noteId, versionId);
      useNotesStore.setState({ currentNote: restored, dirty: false });
      await onChanged();
      useToastStore.getState().show('Restored the previous text.', 'info');
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  /** A critique's memo as a note beside this one. */
  const saveMemo = async (text: string) => {
    try {
      const made = await ipc.saveCritiqueMemo(noteId, text);
      void useNotesStore.getState().refreshLists();
      useToastStore.getState().show(`Saved the memo as “${made.title || 'Untitled'}”`, 'info');
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const reset = async () => {
    const target = noteId;
    setResetting(false);
    try {
      await ipc.resetPartner(target);
      clearNote(target);
      setInput(target, '');
      if (noteRef.current === target) {
        // A new chat starts on the app's default model and effort.
        setSettings(DEFAULT_SETTINGS);
        setMessages([]);
        inputRef.current?.focus();
      }
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const { parsedMessages, lastWriteIdx } = useMemo(() => {
    let last = -1;
    const parsed = messages.map((m, idx) => {
      if (m.role !== 'assistant') return null;
      const segs = splitDrafts(m.text);
      if (segs.some((s) => s.kind === 'draft')) last = idx;
      return segs;
    });
    return { parsedMessages: parsed, lastWriteIdx: last };
  }, [messages]);

  // A chat reply that says it changed the note when nothing was written:
  // only the last reply, and only while no turn is running.
  const falseWriteIdx = useMemo(() => {
    const i = messages.length - 1;
    const m = messages[i];
    return m && m.role === 'assistant' && claimsNoteWritten(m.text) ? i : -1;
  }, [messages]);

  const renderAssistant = (m: HistoryMessage, i: number) => (
    <div key={i} className="thread-msg assistant">
      {(parsedMessages[i] ?? splitDrafts(m.text)).map((seg, j) => {
        if (seg.kind === 'prose') {
          return (
            <AnswerText
              key={j}
              text={seg.text}
              citations={m.citations ?? []}
              onCite={(c) => void openCitation(c)}
            />
          );
        }
        // The critique's working is the editor's own; the memo is what is read.
        if (seg.kind === 'notes') return null;
        if (seg.kind === 'critique') {
          return (
            <div key={j} className="partner-critique-line">
              <p className="hint partner-written">
                The findings are marked in the note as comments, with any sketches as edits to
                accept or reject.
              </p>
              <div className="partner-critique-actions">
                {onShowComments && (
                  <button type="button" className="ghost-btn" onClick={onShowComments}>
                    Show comments
                  </button>
                )}
                <button
                  type="button"
                  className="ghost-btn"
                  onClick={() => void saveMemo(m.text)}
                  title="Save this memo as a note beside this one; the critique's working and citation markers are left out"
                >
                  Save memo as note
                </button>
              </div>
            </div>
          );
        }
        if (seg.kind === 'newnote') {
          return (
            <p key={j} className="hint partner-written">
              Saved as a new note.
            </p>
          );
        }
        const isLatestWrite = i === lastWriteIdx;
        // A Revise's changes: marked in the note for review, unless they had
        // to go straight in (edits that build on each other).
        const isEdits = seg.text.includes('<<<<<<< SEARCH');
        if (isEdits && !(isLatestWrite && lastVersionId)) {
          const pending = isLatestWrite ? settings.pending_revision : null;
          return (
            <p key={j} className="hint partner-written">
              {pending
                ? `Proposed ${pending.pending} change${pending.pending === 1 ? '' : 's'}, marked in the note to accept or reject.`
                : 'Proposed changes to the note.'}
            </p>
          );
        }
        return (
          <div key={j} className="partner-critique-line">
            <p className="hint partner-written">
              Written into the note. The previous text is in History.
            </p>
            {(onShowDiff || (isLatestWrite && lastVersionId)) && (
              <div className="partner-critique-actions">
                {onShowDiff && (
                  <button
                    type="button"
                    className="ghost-btn"
                    aria-pressed={diffOpen}
                    onClick={() =>
                      diffOpen && onHideDiff
                        ? onHideDiff()
                        : onShowDiff(isLatestWrite ? lastVersionId : null)
                    }
                  >
                    {diffOpen && onHideDiff ? 'Hide diff' : 'Show diff'}
                  </button>
                )}
                {isLatestWrite && lastVersionId && (
                  <button
                    type="button"
                    className="ghost-btn"
                    onClick={() => void undoWrite(lastVersionId)}
                  >
                    Undo
                  </button>
                )}
              </div>
            )}
          </div>
        );
      })}
      {i === falseWriteIdx && !busy && (
        <div className="partner-critique-line partner-unwritten" role="note">
          <p className="hint partner-written">
            Nothing was written to the note: a chat reply never changes it.
          </p>
          <div className="partner-critique-actions">
            <button
              type="button"
              className="ghost-btn"
              disabled={degraded}
              onClick={() => void write(false)}
              title={
                hasText
                  ? 'Have the partner make these changes as suggestions in the note'
                  : 'Have the partner write the note'
              }
            >
              {hasText ? 'Revise now' : 'Write now'}
            </button>
          </div>
        </div>
      )}
    </div>
  );

  const defaultModel = models.find((m) => sameModel(m, partnerDefault)) ?? null;
  const current = models.find((m) => sameModel(m, settings.model)) ?? defaultModel;

  return (
    <div className="partner-panel">
      <div className="partner-meta">
        {models.length === 1 && (
          <span
            className="badge partner-model"
            title={`${models[0].name} (${models[0].provider_name}) — the model for this chat; your messages, the note and the retrieved passages are sent to it`}
          >
            {models[0].name}
          </span>
        )}
        {models.length > 1 && (
          <select
            className="partner-select"
            aria-label="Model for this chat"
            title="The model for this chat; your messages, the note and the retrieved passages are sent to it. A new chat goes back to the Writing partner model."
            value={current ? modelKey(current) : ''}
            disabled={busy !== null}
            onChange={(e) => {
              const picked = parseModelKey(e.target.value);
              // The Writing partner model (Settings → AI models) is stored as "no choice".
              void choose({
                ...settings,
                model: picked && !sameModel(picked, partnerDefault) ? picked : null,
              });
            }}
          >
            {!current && <option value="">Choose a model…</option>}
            {groupByProvider(models).map((g) => (
              <optgroup key={g.provider} label={g.provider}>
                {g.models.map((m) => (
                  <option key={modelKey(m)} value={modelKey(m)}>
                    {modelLabel(m)}
                  </option>
                ))}
              </optgroup>
            ))}
          </select>
        )}
        <span style={{ flex: 1 }} />
        {messages.length > 0 && (
          <button
            className="ghost-btn"
            disabled={busy !== null}
            onClick={() => setResetting(true)}
            title="Delete this plan and its conversation; the note's text is not changed"
          >
            New chat
          </button>
        )}
      </div>
      {settings.protected_spans.length > 0 && (
        <div className="partner-protected">
          <button
            type="button"
            className="thread-resolved-toggle"
            style={{ padding: '0.2rem 0.3rem' }}
            aria-expanded={protectedOpen}
            onClick={() => setProtectedOpen((v) => !v)}
          >
            {protectedOpen ? '▾' : '▸'} Protected strengths ({settings.protected_spans.length})
          </button>
          {protectedOpen && (
            <ul className="partner-protected-list">
              {settings.protected_spans.map((span, idx) => (
                <li key={idx}>
                  <button
                    type="button"
                    className="partner-protected-item"
                    onClick={() => onRevealQuote?.(span.quote)}
                    title="Show this protected passage in the note"
                  >
                    <strong>{span.title || 'Strong passage'}</strong>
                    {span.reason ? ` — ${span.reason}` : ''}
                    <span className="partner-protected-quote">
                      “{span.quote.slice(0, 90)}
                      {span.quote.length > 90 ? '…' : ''}”
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
      {degraded && (
        <p className="hint partner-hint">
          {!context?.engine_up
            ? 'The engine is down, so the partner cannot answer until it is back. Partner messages are not saved for later the way comments are: what you type stays in the box to send then.'
            : 'No provider is set — add one in Settings to talk to the partner.'}
        </p>
      )}
      <div
        className="partner-messages"
        ref={scrollRef}
        onScroll={handleTranscriptScroll}
        role="log"
        aria-live="polite"
        aria-label="Partner conversation"
      >
        {messages.length === 0 && !busy && !degraded && (
          <p className="hint partner-hint">
            Talk through what you want to write — its purpose, its audience, the claim you want to
            make. When the plan is ready, ask for a draft. Once there is text, Critique has the
            partner read it as an editor.
          </p>
        )}
        {messages.map((m, i) =>
          m.role === 'assistant' ? (
            renderAssistant(m, i)
          ) : (
            <div key={i} className="thread-msg user">
              {m.text}
            </div>
          )
        )}
        {visibleStream.trim() !== '' && (
          <div className="thread-msg assistant">
            <AnswerText text={visibleStream} citations={[]} onCite={() => {}} />
            {!statusLine && '▍'}
          </div>
        )}
        {statusLine && <ChatStatusLine status={statusLine} />}
      </div>
      {error && <p className="form-error">{error}</p>}
      <form
        className="partner-input"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        {settings.pending_revision && (
          <div
            className="partner-context-bar partner-revision-bar"
            role="group"
            aria-label="Proposed changes"
          >
            <span className="hint">
              {settings.pending_revision.pending} proposed change
              {settings.pending_revision.pending === 1 ? ' is' : 's are'} marked in the note.
            </span>
            <div className="partner-revision-actions">
              {onShowComments && (
                <button type="button" className="ghost-btn" onClick={onShowComments}>
                  Review
                </button>
              )}
              <button
                type="button"
                className="primary-btn"
                disabled={reviewing || busy !== null}
                onClick={() => void settleRevision(true)}
              >
                Accept all
              </button>
              <button
                type="button"
                className="ghost-btn"
                disabled={reviewing || busy !== null}
                onClick={() => void settleRevision(false)}
              >
                Reject all
              </button>
            </div>
          </div>
        )}
        {(critiqueOpen || settings.critique_brief) && hasText && (
          <div className="partner-critique-card" role="group" aria-label="Critique">
            {settings.critique_brief ? (
              <p className="hint">
                The brief is ready. Type any corrections below, then run the critique.
              </p>
            ) : (
              <>
                <div className="partner-critique-fields">
                  <label>
                    <span>Kind of writing</span>
                    <select
                      value={critiqueOptions.genre}
                      onChange={(e) =>
                        setCritiqueOptions((o) => ({ ...o, genre: e.target.value as Genre }))
                      }
                    >
                      {GENRES.map((g) => (
                        <option key={g.value} value={g.value}>
                          {g.label}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label>
                    <span>Stage</span>
                    <select
                      value={critiqueOptions.stage}
                      onChange={(e) =>
                        setCritiqueOptions((o) => ({ ...o, stage: e.target.value as Stage }))
                      }
                    >
                      {STAGES.map((st) => (
                        <option key={st.value} value={st.value}>
                          {st.label}
                        </option>
                      ))}
                    </select>
                  </label>
                </div>
                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={critiqueOptions.factCheck}
                    onChange={(e) =>
                      setCritiqueOptions((o) => ({ ...o, factCheck: e.target.checked }))
                    }
                  />
                  Check facts against my library
                </label>
                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={critiqueOptions.sketches}
                    onChange={(e) =>
                      setCritiqueOptions((o) => ({ ...o, sketches: e.target.checked }))
                    }
                  />
                  Sketch rewrites for the fixes
                </label>
                <p className="hint">
                  The editor first proposes a brief (reader, purpose, what to protect) for you to
                  confirm. Anything typed below goes with it.
                </p>
              </>
            )}
            <div className="form-actions">
              <button
                type="button"
                className="primary-btn"
                disabled={busy !== null || degraded}
                onClick={() =>
                  void critique(
                    settings.critique_brief ? input : critiqueMessage(critiqueOptions, input)
                  )
                }
              >
                {settings.critique_brief ? 'Run critique' : 'Ask for a brief'}
              </button>
              <button
                type="button"
                className="ghost-btn"
                disabled={busy !== null}
                onClick={() =>
                  settings.critique_brief ? void cancelBrief() : setCritiqueOpen(false)
                }
              >
                Cancel
              </button>
            </div>
          </div>
        )}
        {activeSelection && (
          <div className="partner-selection-chip">
            <span>
              Selected: “{activeSelection.quote.slice(0, 60).replace(/\s+/g, ' ')}
              {activeSelection.quote.length > 60 ? '…' : ''}”
            </span>
            <button
              type="button"
              className="icon-btn"
              onClick={() => setDismissedSelKey(selKey)}
              aria-label="Clear selection context"
              title="Don't focus on selection"
            >
              ✕
            </button>
          </div>
        )}
        {openCommentCount > 0 && !input.trim() && !busy && !settings.pending_revision && (
          <div className="partner-cues">
            <button
              type="button"
              className="ghost-btn"
              onClick={() => {
                setInput(noteId, 'Address the open margin comments on this note.');
                inputRef.current?.focus();
              }}
            >
              Address {openCommentCount} open comment{openCommentCount === 1 ? '' : 's'}
            </button>
          </div>
        )}
        {/* Grows with what is typed, up to four lines, then scrolls. @ brings
            in a note or source by title. */}
        <GrowingTextarea
          ref={inputRef}
          maxLines={4}
          value={input}
          onValueChange={(v) => setInput(noteId, v)}
          onSubmit={() => void send()}
          placeholder={
            settings.critique_brief
              ? 'Corrections to the brief, or press Run critique…'
              : critiqueOpen
                ? 'Anything else for the editor (optional)…'
                : activeSelection
                  ? 'Ask about the selected passage, or choose Revise to change it…'
                  : 'Talk through your plan… @ brings in a note'
          }
          aria-label="Message the writing partner"
          disabled={busy !== null || degraded}
        />
        <div className="form-actions">
          <div className="split-btn">
            <SendButton busy={busy !== null} onStop={stop} disabled={degraded || !input.trim()} />
            <button
              ref={menuAnchorRef}
              type="button"
              className="primary-btn split-btn-toggle"
              aria-haspopup="menu"
              aria-expanded={menuOpen}
              aria-label="More: write, revise, save as a new note, critique"
              title="Write, revise, save as a new note, critique"
              disabled={busy !== null || degraded}
              onClick={() => setMenuOpen((v) => !v)}
            >
              ▾
            </button>
          </div>
          {menuOpen && (
            <SendMenu
              anchorRef={menuAnchorRef}
              menuRef={menuRef}
              onClose={() => setMenuOpen(false)}
              items={[
                {
                  label: hasText ? 'Revise the note' : 'Write the note',
                  hint: hasText
                    ? 'Its changes are marked in the note for you to accept or reject'
                    : 'The draft goes into this note',
                  disabled: messages.length === 0 && !input.trim(),
                  run: () => void write(false),
                },
                ...(hasText
                  ? [
                      {
                        label: 'Save as new note',
                        hint: 'Writes the piece as a separate note; this one is not changed',
                        disabled: messages.length === 0 && !input.trim(),
                        run: () => void write(true),
                      },
                      settings.critique_brief
                        ? {
                            label: 'Run critique',
                            hint: 'The memo comes back here; findings are marked as comments',
                            run: () => void critique(),
                          }
                        : {
                            label: 'Critique…',
                            hint: 'Read the note as an editor: choose the kind of writing and stage first',
                            run: () => setCritiqueOpen(true),
                          },
                    ]
                  : []),
              ]}
            />
          )}
        </div>
      </form>
      {resetting && (
        <ConfirmDialog
          title="Start a new partner chat?"
          message="The plan and its conversation are deleted. The note's text is not changed. This cannot be undone."
          confirmLabel="New chat"
          danger
          onConfirm={() => void reset()}
          onClose={() => setResetting(false)}
        />
      )}
    </div>
  );
}

interface SendMenuItem {
  label: string;
  hint: string;
  disabled?: boolean;
  run: () => void;
}

/** The menu beside Send: what else the partner can do with the message.
    ↑/↓ move, Enter chooses, Escape closes. */
function SendMenu({
  anchorRef,
  menuRef,
  items,
  onClose,
}: {
  anchorRef: RefObject<HTMLButtonElement>;
  menuRef: RefObject<HTMLDivElement>;
  items: SendMenuItem[];
  onClose: () => void;
}) {
  const [active, setActive] = useState(() =>
    Math.max(
      0,
      items.findIndex((i) => !i.disabled)
    )
  );
  const itemRefs = useRef<(HTMLButtonElement | null)[]>([]);

  useEffect(() => {
    itemRefs.current[active]?.focus();
  }, [active]);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      const t = e.target as Node;
      if (menuRef.current?.contains(t) || anchorRef.current?.contains(t)) return;
      onClose();
    };
    window.addEventListener('mousedown', onDown);
    return () => window.removeEventListener('mousedown', onDown);
  }, [anchorRef, menuRef, onClose]);

  const move = (step: number) => {
    const n = items.length;
    for (let k = 1; k <= n; k += 1) {
      const next = (active + step * k + n * k) % n;
      if (!items[next].disabled) {
        setActive(next);
        return;
      }
    }
  };

  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      move(1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      move(-1);
    } else if (e.key === 'Escape' || e.key === 'Tab') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      anchorRef.current?.focus();
    }
  };

  return (
    <FloatingPanel
      anchorRef={anchorRef}
      panelRef={menuRef}
      className="send-menu"
      role="menu"
      ariaLabel="More ways to send"
    >
      <div onKeyDown={onKey}>
        {items.map((item, i) => (
          <button
            key={item.label}
            ref={(el) => {
              itemRefs.current[i] = el;
            }}
            type="button"
            role="menuitem"
            className="send-menu-item"
            disabled={item.disabled}
            tabIndex={i === active ? 0 : -1}
            onMouseEnter={() => !item.disabled && setActive(i)}
            onClick={() => {
              onClose();
              item.run();
            }}
          >
            <span className="send-menu-label">{item.label}</span>
            <span className="send-menu-hint">{item.hint}</span>
          </button>
        ))}
      </div>
    </FloatingPanel>
  );
}
