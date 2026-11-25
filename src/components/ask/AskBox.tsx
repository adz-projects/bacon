import { useCallback, useEffect, useRef, useState } from 'react';
import {
  applyDeltaEvent,
  applyStatusEvent,
  initialStatus,
  type StatusTracker,
} from '@/lib/chatStatus';
import { ipc, onAskDelta, onAskDone, onAskStatus } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import type {
  AppliedChanges,
  AskContext,
  Conversation,
  HistoryMessage,
  SearchHit,
} from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';
import ChatTranscript from '@/components/chat/ChatTranscript';
import GrowingTextarea from '@/components/shared/GrowingTextarea';

interface AskBoxProps {
  onClose: () => void;
}

const SEARCH_DELAY_MS = 300;

const STARTERS = [
  'What is in my library?',
  'What did I write most recently?',
  'Summarise my newest notes',
];

/** Ask everything: a NotebookLM-style chat over the whole library. Each
    question is answered from retrieved passages plus a map of what the
    library holds; answers cite the passages they came from. The conversation
    persists (the engine keeps the transcript), so follow-ups work. */
export default function AskBox({ onClose }: AskBoxProps) {
  const [context, setContext] = useState<AskContext | null>(null);
  const [question, setQuestion] = useState('');
  const [conversation, setConversation] = useState<Conversation | null>(null);
  const [messages, setMessages] = useState<HistoryMessage[]>([]);
  // Library changes made by answers in this conversation, by message index.
  const [changeSets, setChangeSets] = useState<
    Record<number, AppliedChanges & { undone: boolean }>
  >({});
  const [streaming, setStreaming] = useState('');
  const [busy, setBusy] = useState(false);
  const [statusTracker, setStatusTracker] = useState<StatusTracker | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const convRef = useRef<string | null>(null);
  // The latest degraded-mode search; older answers are dropped.
  const searchSeq = useRef(0);
  const searchTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const openNote = useNotesStore((s) => s.openNote);
  const openSource = useNotesStore((s) => s.openSource);
  const goto = useRouteStore((s) => s.goto);

  const undoChanges = async (index: number) => {
    const set = changeSets[index];
    if (!set?.batch_id) return;
    try {
      await ipc.undoChanges(set.batch_id);
      setChangeSets((prev) => ({ ...prev, [index]: { ...set, undone: true } }));
    } catch (e) {
      setError(String(e));
    }
  };

  const adopt = useCallback(async (conv: Conversation) => {
    setConversation(conv);
    convRef.current = conv.id;
    setChangeSets({});
    setStatusTracker(undefined);
    const history = await ipc.conversationHistory(conv.id).catch(() => []);
    // Only if it is still the conversation on screen.
    if (convRef.current === conv.id) setMessages(history);
  }, []);

  useEffect(() => {
    inputRef.current?.focus();
    void ipc
      .askContext()
      .then(setContext)
      .catch(() => setContext(null));
    // Pick the conversation up where it was left — unless a chat was started
    // (or picked) while the list was loading.
    void ipc
      .listConversations(null)
      .then((all) => (all[0] && convRef.current === null ? adopt(all[0]) : undefined))
      .catch(() => {});
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose, adopt]);

  useEffect(() => {
    const un1 = onAskDelta((p) => {
      if (p.conversation_id === convRef.current) {
        setStreaming((prev) => prev + p.text);
        setStatusTracker((prev) => applyDeltaEvent(prev));
      }
    });
    const un2 = onAskStatus((p) => {
      if (p.conversation_id !== convRef.current) return;
      setStatusTracker((prev) => applyStatusEvent(prev, p.status, p.phase));
    });
    const un3 = onAskDone((p) => {
      if (p.conversation_id !== convRef.current) return;
      setBusy(false);
      setStreaming('');
      setStatusTracker(undefined);
      if (p.error) setError(p.error);
      void ipc.conversationHistory(p.conversation_id).then((history) => {
        if (convRef.current !== p.conversation_id) return;
        setMessages(history);
        // The library changes this answer made sit under it, with Undo.
        const changes = p.changes;
        if (changes && changes.lines.length > 0) {
          const at = history.length - 1;
          setChangeSets((prev) => ({ ...prev, [at]: { ...changes, undone: false } }));
        }
      });
    });
    return () => {
      void un1.then((f) => f());
      void un2.then((f) => f());
      void un3.then((f) => f());
    };
  }, []);

  const fallbackSearch = useCallback(async (q: string) => {
    if (searchTimer.current) clearTimeout(searchTimer.current);
    const seq = ++searchSeq.current;
    if (q.trim().length < 2) {
      setHits(null);
      return;
    }
    try {
      const resp = await ipc.search(q.trim(), null, 15);
      if (seq === searchSeq.current) setHits(resp.hits);
    } catch (e) {
      if (seq === searchSeq.current) setError(String(e));
    }
  }, []);

  // While typing in degraded mode: search once the typing pauses.
  const searchSoon = useCallback(
    (q: string) => {
      if (searchTimer.current) clearTimeout(searchTimer.current);
      searchTimer.current = setTimeout(() => void fallbackSearch(q), SEARCH_DELAY_MS);
    },
    [fallbackSearch]
  );

  useEffect(
    () => () => {
      if (searchTimer.current) clearTimeout(searchTimer.current);
      searchSeq.current += 1;
    },
    []
  );

  const degraded = context !== null && (!context.engine_up || !context.provider_name);

  const submit = async (text?: string) => {
    const q = (text ?? question).trim();
    if (!q || busy) return;
    setError(null);
    if (!context?.engine_up || !context.provider_name) {
      await fallbackSearch(q);
      return;
    }
    setBusy(true);
    setStreaming('');
    setStatusTracker(initialStatus('Getting context from your library…'));
    setHits(null);
    setQuestion('');
    try {
      let conv = conversation;
      if (!conv) {
        conv = await ipc.startConversation(null, 'Ask everything');
        setConversation(conv);
        convRef.current = conv.id;
      }
      setMessages((prev) => [...prev, { role: 'user', text: q, citations: [] }]);
      await ipc.askSend(conv.id, q);
    } catch (e) {
      setBusy(false);
      setStatusTracker(undefined);
      setError(String(e));
    }
  };

  const newChat = async () => {
    if (busy) return;
    try {
      const conv = await ipc.startConversation(null, 'Ask everything');
      setError(null);
      setStreaming('');
      setStatusTracker(undefined);
      setHits(null);
      await adopt(conv);
      inputRef.current?.focus();
    } catch (e) {
      setError(String(e));
    }
  };

  const cite = async (citation: Parameters<typeof openCitation>[0]) => {
    if (await openCitation(citation)) onClose();
  };

  const openHit = async (hit: SearchHit) => {
    if (hit.note_id) {
      await openNote(hit.note_id);
    } else if (hit.source_id) {
      await openSource(hit.source_id);
    }
    goto('notes');
    onClose();
  };

  const saveAsNote = async (text: string, asked: string) => {
    try {
      const note = await ipc.saveAnswer(asked.trim() || 'Saved answer', text, null);
      await useNotesStore.getState().refreshLists();
      await openNote(note.id);
      goto('notes');
      onClose();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  return (
    <div className="dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="ask-box" role="dialog" aria-modal="true" aria-label="Ask everything">
        <div className="ask-header">
          <span style={{ flex: 1, fontFamily: 'var(--font-serif)', fontSize: '1.25rem' }}>
            Ask your library
          </span>
          {context?.provider_name && !degraded && (
            <span
              className="badge"
              title="Your question and the retrieved passages are sent to this provider"
            >
              {context.provider_name}
            </span>
          )}
          {messages.length > 0 && (
            <button className="ghost-btn" onClick={() => void newChat()} disabled={busy}>
              New chat
            </button>
          )}
          <button className="icon-btn" onClick={onClose} aria-label="Close">
            ✕
          </button>
        </div>
        {degraded && (
          <p className="hint" style={{ fontSize: '0.8rem', margin: '0.4rem 0' }}>
            {!context?.engine_up
              ? 'The engine is down — showing ranked search results instead.'
              : 'No provider is set — showing ranked search results instead.'}
          </p>
        )}

        {messages.length === 0 && !busy && !degraded && (
          <div className="ask-empty">
            <p className="hint">
              Ask anything about your notes and imported files. Answers come only from your library
              and cite where each part came from.
            </p>
            <div className="ask-starters">
              {STARTERS.map((s) => (
                <button key={s} className="ghost-btn" onClick={() => void submit(s)}>
                  {s}
                </button>
              ))}
            </div>
          </div>
        )}

        {(messages.length > 0 || busy || streaming) && !degraded && (
          <ChatTranscript
            className="ask-transcript"
            messages={messages}
            streaming={streaming}
            busy={busy}
            tracker={statusTracker}
            onCite={(c) => void cite(c)}
            onSave={(text, asked) => void saveAsNote(text, asked)}
            afterAnswer={(i) => {
              const set = changeSets[i];
              if (!set) return null;
              return (
                <div className="ask-changes" role="group" aria-label="Changes made to your library">
                  <ul>
                    {set.lines.map((line, k) => (
                      <li key={k} className={line.applied ? '' : 'refused'}>
                        {line.applied ? (set.undone ? '↶ ' : '✓ ') : '✕ '}
                        {line.text}
                      </li>
                    ))}
                  </ul>
                  {set.batch_id && (
                    <button
                      className="ghost-btn"
                      disabled={set.undone}
                      onClick={() => void undoChanges(i)}
                    >
                      {set.undone ? 'Undone' : 'Undo these changes'}
                    </button>
                  )}
                </div>
              );
            }}
          />
        )}

        {hits && (
          <ul className="note-list" style={{ padding: 0, flex: 1, overflowY: 'auto' }}>
            {hits.length === 0 && <li className="empty-state">Nothing matches.</li>}
            {hits.map((hit) => (
              <li key={hit.chunk_id}>
                <button className="note-row" onClick={() => void openHit(hit)}>
                  <span className="note-title">{hit.title || 'Untitled'}</span>
                  <span className="note-time">
                    {hit.source_id ? 'source' : 'note'}
                    {hit.page != null ? ` · p.${hit.page}` : ''}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
        {error && <p className="form-error">{error}</p>}
        <form
          className="ask-input"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <GrowingTextarea
            ref={inputRef}
            value={question}
            onValueChange={(v) => {
              setQuestion(v);
              if (degraded) searchSoon(v);
            }}
            onSubmit={() => void submit()}
            placeholder={messages.length > 0 ? 'Ask a follow-up…' : 'Ask over the whole library…'}
            aria-label="Question"
            style={{ flex: 1, fontSize: '1rem' }}
            disabled={busy}
          />
          {!degraded && (
            <button type="submit" className="primary-btn" disabled={busy || !question.trim()}>
              Ask
            </button>
          )}
        </form>
      </div>
    </div>
  );
}
