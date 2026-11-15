import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ipc } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import { splitDrafts } from '@/lib/draft';
import type { AskContext, HistoryMessage } from '@/lib/types';
import { useConfigStore } from '@/stores/configStore';
import { useNotesStore } from '@/stores/notesStore';
import { usePartnerStore } from '@/stores/partnerStore';
import { useStackStore } from '@/stores/stackStore';
import { useToastStore } from '@/stores/toastStore';
import AnswerText from '@/components/shared/AnswerText';
import CollapsibleReply from './CollapsibleReply';
import ConfirmDialog from '@/components/shared/ConfirmDialog';

/** Size a textarea to its content, at most `maxLines` lines tall. */
function fitToLines(el: HTMLTextAreaElement, maxLines: number) {
  const style = getComputedStyle(el);
  const line = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.4;
  const extra =
    parseFloat(style.paddingTop) +
    parseFloat(style.paddingBottom) +
    parseFloat(style.borderTopWidth) +
    parseFloat(style.borderBottomWidth);
  el.style.height = 'auto';
  const max = line * maxLines + extra;
  const wanted =
    el.scrollHeight + parseFloat(style.borderTopWidth) + parseFloat(style.borderBottomWidth);
  el.style.height = `${Math.min(wanted, max)}px`;
  el.style.overflowY = wanted > max ? 'auto' : 'hidden';
}

interface PartnerPanelProps {
  noteId: string;
  /** The live note body in the editor (may lead the saved store by 600ms). */
  noteBody: string;
  /** Bumped by the Partner shortcut so pressing it focuses the composer. */
  focusTick?: number;
  /** Saves the note before a send or an apply, so the model reads the latest text. */
  onBeforeSend?: () => Promise<void>;
  /** Reload the comment list (an apply re-anchors the threads). */
  onChanged: () => Promise<void>;
}

/** Partner mode: plan a piece of writing in conversation, then have the
    partner draft it. A draft in chat is applied with an explicit click; on a
    note that already has text, Apply runs a revision turn that writes the
    note itself. Either way a version is snapshotted first. */
export default function PartnerPanel({
  noteId,
  noteBody,
  focusTick = 0,
  onBeforeSend,
  onChanged,
}: PartnerPanelProps) {
  const [context, setContext] = useState<AskContext | null>(null);
  const [messages, setMessages] = useState<HistoryMessage[]>([]);
  const [resetting, setResetting] = useState(false);
  const [pendingDraft, setPendingDraft] = useState<string | null>(null);

  const streaming = usePartnerStore((s) => s.streaming[noteId] ?? '');
  const busy = usePartnerStore((s) => s.busy[noteId] ?? null);
  const error = usePartnerStore((s) => s.error[noteId] ?? null);
  const input = usePartnerStore((s) => s.input[noteId] ?? '');
  const doneSeq = usePartnerStore((s) => s.doneSeq[noteId] ?? 0);
  const setVisibleNote = usePartnerStore((s) => s.setVisibleNote);
  const setBusy = usePartnerStore((s) => s.setBusy);
  const setError = usePartnerStore((s) => s.setError);
  const setInput = usePartnerStore((s) => s.setInput);
  const clearNote = usePartnerStore((s) => s.clearNote);

  const stackStatus = useStackStore((s) => s.status);
  const activeProviderId = useConfigStore((s) => s.config?.active_provider_id);

  const scrollRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const noteRef = useRef(noteId);
  noteRef.current = noteId;
  const onChangedRef = useRef(onChanged);
  onChangedRef.current = onChanged;

  const hasText = noteBody.trim().length > 0;
  const degraded = context !== null && (!context.engine_up || !context.provider_name);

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
    void loadHistory(noteId, true);
  }, [noteId, loadHistory]);

  useEffect(() => {
    if (doneSeq === 0) return;
    void loadHistory(noteId, false);
    // A revision turn may have rewritten the note and re-anchored its threads.
    void onChangedRef.current().catch(() => {});
  }, [noteId, doneSeq, loadHistory]);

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

  // The composer grows with what is typed, up to four lines, then scrolls.
  useLayoutEffect(() => {
    const el = inputRef.current;
    if (el) fitToLines(el, 4);
  }, [input]);

  // The transcript scrolls inside the sticky margin column, never the note itself.
  useEffect(() => {
    const el = scrollRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [messages, streaming, busy]);

  const send = async () => {
    const target = noteId;
    const message = input.trim();
    if (!message || busy || degraded) return;
    setError(target, null);
    setBusy(target, 'chat');
    setInput(target, '');
    const optimistic: HistoryMessage = { role: 'user', text: message, citations: [] };
    setMessages((prev) => [...prev, optimistic]);
    try {
      await onBeforeSend?.();
      await ipc.sendPartner(target, message);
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

  const revise = async () => {
    const target = noteId;
    if (busy || degraded) return;
    setError(target, null);
    setBusy(target, 'revision');
    try {
      await onBeforeSend?.();
      await ipc.reviseWithPartner(target);
    } catch (e) {
      setBusy(target, null);
      setError(target, String(e));
    }
  };

  const doApply = async (text: string) => {
    const target = noteId;
    setPendingDraft(null);
    try {
      await onBeforeSend?.();
      const note = await ipc.applyPartnerDraft(target, text);
      if (useNotesStore.getState().currentNote?.id === target) {
        useNotesStore.setState({ currentNote: note, dirty: false });
        await onChanged();
      }
      useToastStore.getState().show('Draft applied. The previous text is in History.', 'info');
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const applyDraft = (text: string) => {
    if (noteBody.trim().length > 0 && text !== noteBody) {
      setPendingDraft(text);
      return;
    }
    void doApply(text);
  };

  const reset = async () => {
    const target = noteId;
    setResetting(false);
    try {
      await ipc.resetPartner(target);
      clearNote(target);
      setInput(target, '');
      if (noteRef.current === target) {
        setMessages([]);
        inputRef.current?.focus();
      }
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const renderAssistant = (m: HistoryMessage, i: number) => (
    <div key={i} className="thread-msg assistant">
      {splitDrafts(m.text).map((seg, j) =>
        seg.kind === 'prose' ? (
          <AnswerText
            key={j}
            text={seg.text}
            citations={m.citations ?? []}
            onCite={(c) => void openCitation(c)}
          />
        ) : (
          <div key={j} className="card partner-draft">
            <div className="card-sub">Draft</div>
            <CollapsibleReply
              contentKey={seg.text}
              initiallyExpanded={i === messages.length - 1 && !hasText}
            >
              <AnswerText text={seg.text} citations={[]} onCite={() => {}} />
            </CollapsibleReply>
            <div className="form-actions" style={{ marginTop: '0.4rem' }}>
              <button
                className="primary-btn"
                disabled={busy !== null || seg.text === noteBody}
                onClick={() => applyDraft(seg.text)}
              >
                Apply to note
              </button>
            </div>
          </div>
        )
      )}
    </div>
  );

  return (
    <div className="partner-panel">
      <div className="partner-meta">
        {context?.provider_name && !degraded && (
          <span
            className="badge"
            title="Your messages, the note and the retrieved passages are sent to this provider"
          >
            {context.provider_name}
          </span>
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
      {degraded && (
        <p className="hint partner-hint">
          {!context?.engine_up
            ? 'The engine is down — the partner cannot answer until it is back.'
            : 'No provider is set — add one in Settings to talk to the partner.'}
        </p>
      )}
      <div
        className="partner-messages"
        ref={scrollRef}
        role="log"
        aria-live="polite"
        aria-label="Partner conversation"
      >
        {messages.length === 0 && !busy && !degraded && (
          <p className="hint partner-hint">
            Talk through what you want to write — its purpose, its audience, the claim you want to
            make. When the plan is ready, ask for a draft.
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
        {streaming && (
          <div className="thread-msg assistant">
            <AnswerText text={streaming} citations={[]} onCite={() => {}} />▍
          </div>
        )}
        {busy && !streaming && (
          <div className="thread-msg assistant hint">
            {busy === 'revision'
              ? 'Writing the revision into your note…'
              : 'Thinking with your note and library…'}
          </div>
        )}
      </div>
      {error && <p className="form-error">{error}</p>}
      <form
        className="partner-input"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <textarea
          ref={inputRef}
          rows={1}
          value={input}
          onChange={(e) => setInput(noteId, e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault();
              void send();
            }
          }}
          placeholder="Talk through your plan…"
          aria-label="Message the writing partner"
          disabled={busy !== null || degraded}
        />
        <div className="form-actions">
          <button
            type="submit"
            className="primary-btn"
            disabled={busy !== null || degraded || !input.trim()}
          >
            Send
          </button>
          {hasText && (
            <button
              type="button"
              className="ghost-btn"
              disabled={busy !== null || degraded || messages.length === 0}
              onClick={() => void revise()}
              title="The partner writes the changes you agreed into the note; the current text is kept in History"
            >
              Apply changes to the note
            </button>
          )}
        </div>
      </form>
      {resetting && (
        <ConfirmDialog
          title="Start a new partner conversation?"
          message="The plan and its conversation are deleted. The note's text is not changed. This cannot be undone."
          confirmLabel="New conversation"
          danger
          onConfirm={() => void reset()}
          onClose={() => setResetting(false)}
        />
      )}
      {pendingDraft !== null && (
        <ConfirmDialog
          title="Replace the note's text?"
          message="The draft replaces the note's current text. The current text is kept in History."
          confirmLabel="Replace"
          onConfirm={() => void doApply(pendingDraft)}
          onClose={() => setPendingDraft(null)}
        />
      )}
    </div>
  );
}
