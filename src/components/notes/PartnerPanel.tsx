import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ipc } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import { splitDrafts } from '@/lib/draft';
import { groupByProvider, modelKey, modelLabel, parseModelKey, sameModel } from '@/lib/models';
import type { AskContext, HistoryMessage, ModelInfo, PartnerSettings } from '@/lib/types';
import { useConfigStore } from '@/stores/configStore';
import { usePartnerStore } from '@/stores/partnerStore';
import { useStackStore } from '@/stores/stackStore';
import { useToastStore } from '@/stores/toastStore';
import AnswerText from '@/components/shared/AnswerText';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import { fitToLines } from '@/components/shared/GrowingTextarea';

const DEFAULT_SETTINGS: PartnerSettings = { model: null, effort: null };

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

/** The text of a reply as it streams, without the note body it is writing:
    that goes into the note, not the chat. */
function withoutDraft(text: string): string {
  const at = text.search(/^ {0,3}`{3,}(draft|newnote)\b/im);
  return at === -1 ? text : text.slice(0, at);
}

/** Partner mode: plan a piece of writing in conversation. Send talks; Write
    (Revise once the note has text) sends what was typed with the instruction
    to write the note, and the partner's text goes straight into the note
    after a version snapshot. */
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
  const [settings, setSettings] = useState<PartnerSettings>(DEFAULT_SETTINGS);
  // The switched-on models of every provider (refetched when they change).
  const providersKey = useConfigStore((s) =>
    JSON.stringify(s.config?.providers.map((p) => [p.id, p.name, p.models, p.disabled_models]))
  );
  const [models, setModels] = useState<ModelInfo[]>([]);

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
  // Where a partner chat starts: the Writing partner model in Settings → AI models.
  const partnerDefault = useConfigStore((s) => s.config?.ai_defaults?.partner.model ?? null);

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

  /** Write / Revise: what was typed (if anything) plus the instruction to
      write the note. */
  const write = async (asNewNote = false) => {
    const target = noteId;
    if (busy || degraded) return;
    const message = input.trim();
    setError(target, null);
    setBusy(target, 'write');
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
      await ipc.writeWithPartner(target, message || null, asNewNote);
    } catch (e) {
      setBusy(target, null);
      setError(target, String(e));
      if (message && !usePartnerStore.getState().input[target]) setInput(target, message);
      if (noteRef.current === target) {
        setMessages((prev) => (prev[prev.length - 1] === optimistic ? prev.slice(0, -1) : prev));
      }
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
          <p key={j} className="hint partner-written">
            {seg.kind === 'newnote'
              ? 'Saved as a new note.'
              : 'Written into the note. The previous text is in History.'}
          </p>
        )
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
        {streaming && withoutDraft(streaming).trim() !== '' && (
          <div className="thread-msg assistant">
            <AnswerText text={withoutDraft(streaming)} citations={[]} onCite={() => {}} />▍
          </div>
        )}
        {busy && (busy === 'write' || !streaming) && (
          <div className="thread-msg assistant hint">
            {busy === 'write'
              ? hasText
                ? 'Revising your note…'
                : 'Writing your note…'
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
          <button
            type="button"
            className="ghost-btn"
            disabled={busy !== null || degraded || (messages.length === 0 && !input.trim())}
            onClick={() => void write(false)}
            title={
              hasText
                ? 'Send this and have the partner revise the note itself; the current text is kept in History'
                : 'Send this and have the partner write the note'
            }
          >
            {hasText ? 'Revise' : 'Write'}
          </button>
          {hasText && (
            // The piece as a separate note; this note stays as it is.
            <button
              type="button"
              className="ghost-btn"
              disabled={busy !== null || degraded || (messages.length === 0 && !input.trim())}
              onClick={() => void write(true)}
              title="Send this and have the partner write the piece as a new note beside this one; this note is not changed"
            >
              Save as new note
            </button>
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
