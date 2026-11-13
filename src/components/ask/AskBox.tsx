import { useCallback, useEffect, useRef, useState } from 'react';
import { ipc, onAskDelta, onAskDone } from '@/lib/ipc';
import type { AskContext, Citation, SearchHit } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';
import AnswerText from '@/components/shared/AnswerText';

interface AskBoxProps {
  onClose: () => void;
}

export default function AskBox({ onClose }: AskBoxProps) {
  const [context, setContext] = useState<AskContext | null>(null);
  const [question, setQuestion] = useState('');
  const [conversationId, setConversationId] = useState<string | null>(null);
  const [answer, setAnswer] = useState('');
  const [citations, setCitations] = useState<Citation[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const convRef = useRef<string | null>(null);

  const openNote = useNotesStore((s) => s.openNote);
  const openNoteAtPassage = useNotesStore((s) => s.openNoteAtPassage);
  const openSource = useNotesStore((s) => s.openSource);
  const goto = useRouteStore((s) => s.goto);

  useEffect(() => {
    inputRef.current?.focus();
    void ipc
      .askContext()
      .then(setContext)
      .catch(() => setContext(null));
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  useEffect(() => {
    const un1 = onAskDelta((p) => {
      if (p.conversation_id === convRef.current) {
        setAnswer((prev) => prev + p.text);
      }
    });
    const un2 = onAskDone((p) => {
      if (p.conversation_id !== convRef.current) return;
      setBusy(false);
      setAnswer(p.text);
      setCitations(p.citations);
      if (p.error) setError(p.error);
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

  const submit = async () => {
    const q = question.trim();
    if (!q || busy) return;
    setError(null);
    if (!context?.engine_up || !context.provider_name) {
      await fallbackSearch(q);
      return;
    }
    setBusy(true);
    setAnswer('');
    setCitations([]);
    setHits(null);
    try {
      let conv = conversationId;
      if (!conv) {
        const created = await ipc.startConversation(null, q.slice(0, 60));
        conv = created.id;
        setConversationId(conv);
      }
      convRef.current = conv;
      await ipc.askSend(conv, q);
    } catch (e) {
      setBusy(false);
      setError(String(e));
    }
  };

  const openCitation = async (citation: Citation) => {
    try {
      if (citation.note_id) {
        const text = await ipc.chunkText(citation.chunk_id).catch(() => '');
        if (text) {
          await openNoteAtPassage(citation.note_id, text);
        } else {
          await openNote(citation.note_id);
        }
        goto('notes');
        onClose();
      } else if (citation.source_id) {
        await openSource(citation.source_id);
        goto('notes');
        onClose();
      }
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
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

  const saveAsNote = async () => {
    try {
      const note = await ipc.saveAnswer(question.trim(), answer, null);
      await useNotesStore.getState().refreshLists();
      await openNote(note.id);
      goto('notes');
      onClose();
    } catch (e) {
      setError(String(e));
    }
  };

  const degraded = context !== null && (!context.engine_up || !context.provider_name);

  return (
    <div className="dialog-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="ask-box" role="dialog" aria-modal="true" aria-label="Ask everything">
        <div className="ask-header">
          <span style={{ flex: 1, fontWeight: 700 }}>Ask everything</span>
          {context?.provider_name && !degraded && (
            <span
              className="badge"
              title="Your question and the retrieved passages are sent to this provider"
            >
              {context.provider_name}
            </span>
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
        <form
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
            placeholder="Ask over the whole library…"
            aria-label="Question"
            style={{ width: '100%', fontSize: '1rem' }}
          />
        </form>
        {error && <p className="form-error">{error}</p>}
        {busy && answer === '' && <p className="hint">Searching the library…</p>}
        {answer !== '' && (
          <div className="ask-answer">
            <AnswerText text={answer} citations={citations} onCite={(c) => void openCitation(c)} />
            {!busy && (
              <div className="form-actions">
                <button className="ghost-btn" onClick={() => void saveAsNote()}>
                  Save as note
                </button>
              </div>
            )}
          </div>
        )}
        {hits && (
          <ul className="note-list" style={{ padding: 0, maxHeight: '40vh', overflowY: 'auto' }}>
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
      </div>
    </div>
  );
}
