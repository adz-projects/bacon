import { useCallback, useEffect, useRef, useState } from 'react';
import { ipc, onAskDelta, onAskDone } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import type { AskContext, Conversation, HistoryMessage, SearchHit } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';
import ChatTranscript from '@/components/chat/ChatTranscript';

interface AskBoxProps {
  onClose: () => void;
}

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
  const [streaming, setStreaming] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const convRef = useRef<string | null>(null);

  const openNote = useNotesStore((s) => s.openNote);
  const openSource = useNotesStore((s) => s.openSource);
  const goto = useRouteStore((s) => s.goto);

  const adopt = useCallback(async (conv: Conversation) => {
    setConversation(conv);
    convRef.current = conv.id;
    setMessages(await ipc.conversationHistory(conv.id).catch(() => []));
  }, []);

  useEffect(() => {
    inputRef.current?.focus();
    void ipc
      .askContext()
      .then(setContext)
      .catch(() => setContext(null));
    // Pick the conversation up where it was left.
    void ipc
      .listConversations(null)
      .then((all) => (all[0] ? adopt(all[0]) : undefined))
      .catch(() => {});
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose, adopt]);

  useEffect(() => {
    const un1 = onAskDelta((p) => {
      if (p.conversation_id === convRef.current) setStreaming((prev) => prev + p.text);
    });
    const un2 = onAskDone((p) => {
      if (p.conversation_id !== convRef.current) return;
      setBusy(false);
      setStreaming('');
      if (p.error) setError(p.error);
      void ipc.conversationHistory(p.conversation_id).then(setMessages);
    });
    return () => {
      void un1.then((f) => f());
      void un2.then((f) => f());
    };
  }, []);

  const fallbackSearch = useCallback(async (q: string) => {
    if (q.trim().length < 2) {
      setHits(null);
      return;
    }
    try {
      const resp = await ipc.search(q.trim(), null, 15);
      setHits(resp.hits);
    } catch (e) {
      setError(String(e));
    }
  }, []);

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
      setError(String(e));
    }
  };

  const newChat = async () => {
    if (busy) return;
    try {
      const conv = await ipc.startConversation(null, 'Ask everything');
      setError(null);
      setStreaming('');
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
          <span style={{ flex: 1, fontWeight: 700 }}>Ask your library</span>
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
            onCite={(c) => void cite(c)}
            onSave={(text, asked) => void saveAsNote(text, asked)}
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
          <input
            ref={inputRef}
            value={question}
            onChange={(e) => {
              setQuestion(e.target.value);
              if (degraded) void fallbackSearch(e.target.value);
            }}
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
