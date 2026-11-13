import { useCallback, useEffect, useRef, useState } from 'react';
import { ipc, onAskDelta, onAskDone } from '@/lib/ipc';
import type { Citation, Conversation, HistoryMessage } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';
import AnswerText from '@/components/shared/AnswerText';
import Dialog from '@/components/shared/Dialog';

export default function FolderChatView() {
  const folderId = useRouteStore((s) => s.chatFolderId);
  const folders = useNotesStore((s) => s.folders);
  const notes = useNotesStore((s) => s.notes);
  const sources = useNotesStore((s) => s.sources);
  const goto = useRouteStore((s) => s.goto);
  const openNote = useNotesStore((s) => s.openNote);
  const openNoteAtPassage = useNotesStore((s) => s.openNoteAtPassage);
  const openSource = useNotesStore((s) => s.openSource);

  const [conversation, setConversation] = useState<Conversation | null>(null);
  const [messages, setMessages] = useState<HistoryMessage[]>([]);
  const [question, setQuestion] = useState('');
  const [streaming, setStreaming] = useState('');
  const [answer, setAnswer] = useState<{ text: string; citations: Citation[] } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [compiling, setCompiling] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const convRef = useRef<string | null>(null);
  const bottomRef = useRef<HTMLDivElement>(null);

  const folder = folders.find((f) => f.id === folderId);

  const loadConversation = useCallback(async () => {
    if (!folderId) return;
    const existing = await ipc.listConversations(folderId);
    const conv = existing[0] ?? (await ipc.startConversation(folderId, folder?.name ?? 'Chat'));
    setConversation(conv);
    convRef.current = conv.id;
    setMessages(await ipc.conversationHistory(conv.id));
  }, [folderId, folder?.name]);

  useEffect(() => {
    void loadConversation();
  }, [loadConversation]);

  useEffect(() => {
    const un1 = onAskDelta((p) => {
      if (p.conversation_id === convRef.current) setStreaming((prev) => prev + p.text);
    });
    const un2 = onAskDone((p) => {
      if (p.conversation_id !== convRef.current) return;
      setBusy(false);
      setStreaming('');
      setAnswer({ text: p.text, citations: p.citations });
      if (p.error) setError(p.error);
      if (convRef.current) {
        void ipc.conversationHistory(convRef.current).then(setMessages);
      }
    });
    return () => {
      void un1.then((f) => f());
      void un2.then((f) => f());
    };
  }, []);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [messages, streaming, answer]);

  if (!folderId || !folder) {
    return (
      <div className="content">
        <div className="empty-state">No folder selected for chat.</div>
      </div>
    );
  }

  const send = async () => {
    const q = question.trim();
    if (!q || busy || !conversation) return;
    setBusy(true);
    setError(null);
    setAnswer(null);
    setStreaming('');
    setQuestion('');
    setMessages((prev) => [...prev, { role: 'user', text: q }]);
    try {
      await ipc.askSend(conversation.id, q);
    } catch (e) {
      setBusy(false);
      setError(String(e));
    }
  };

  const startCompile = async () => {
    if (selected.size === 0 || !conversation) return;
    setCompiling(false);
    setBusy(true);
    setError(null);
    setAnswer(null);
    setStreaming('');
    try {
      await ipc.compileSend(conversation.id, [...selected]);
    } catch (e) {
      setBusy(false);
      setError(String(e));
    }
  };

  const saveCompiled = async () => {
    if (!answer) return;
    try {
      const note = await ipc.saveAnswer(`Compiled: ${folder.name}`, answer.text, folderId);
      await useNotesStore.getState().refreshLists();
      await openNote(note.id);
      goto('notes');
    } catch (e) {
      setError(String(e));
    }
  };

  const openCitation = async (citation: Citation) => {
    try {
      if (citation.note_id) {
        const text = await ipc.chunkText(citation.chunk_id).catch(() => '');
        if (text) await openNoteAtPassage(citation.note_id, text);
        else await openNote(citation.note_id);
        goto('notes');
      } else if (citation.source_id) {
        await openSource(citation.source_id);
        goto('notes');
      }
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const toggleSelected = (id: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  return (
    <div className="content chat-view">
      <div className="list-header">
        <h2>Chat: {folder.name}</h2>
        <button className="ghost-btn" onClick={() => setCompiling(true)}>
          Compile into note
        </button>
        <button className="icon-btn" onClick={() => goto('notes')} aria-label="Back to notes">
          ✕
        </button>
      </div>
      <div className="chat-messages">
        {messages.map((m, i) => (
          <div key={i} className={`thread-msg ${m.role}`}>
            {m.role === 'assistant' ? (
              <AnswerText text={m.text} citations={[]} onCite={() => {}} />
            ) : (
              m.text
            )}
          </div>
        ))}
        {streaming && (
          <div className="thread-msg assistant">
            <AnswerText text={streaming} citations={[]} onCite={() => {}} />▍
          </div>
        )}
        {busy && !streaming && <div className="thread-msg assistant hint">Thinking…</div>}
        {answer && !busy && (
          <div className="thread-msg assistant">
            <AnswerText
              text={answer.text}
              citations={answer.citations}
              onCite={(c) => void openCitation(c)}
            />
            <div className="form-actions" style={{ marginTop: '0.5rem' }}>
              <button className="ghost-btn" onClick={() => void saveCompiled()}>
                Save as note in {folder.name}
              </button>
            </div>
          </div>
        )}
        {error && <p className="form-error">{error}</p>}
        <div ref={bottomRef} />
      </div>
      <form
        className="chat-input"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <input
          value={question}
          onChange={(e) => setQuestion(e.target.value)}
          placeholder={`Ask about ${folder.name} and its subfolders…`}
          aria-label="Folder chat question"
          style={{ flex: 1 }}
          disabled={busy}
        />
        <button type="submit" className="primary-btn" disabled={busy}>
          Send
        </button>
      </form>

      {compiling && (
        <Dialog title="Compile into a new note" onClose={() => setCompiling(false)}>
          <p style={{ fontSize: '0.85rem', marginTop: 0 }}>
            Select the notes and sources to compile. The result is saved as a new note in this
            folder, placed by you.
          </p>
          <div style={{ maxHeight: '40vh', overflowY: 'auto' }}>
            {notes.map((n) => (
              <label
                key={n.id}
                className="field-row"
                style={{ fontSize: '0.85rem', padding: '0.2rem 0' }}
              >
                <input
                  type="checkbox"
                  checked={selected.has(n.id)}
                  onChange={() => toggleSelected(n.id)}
                />
                {n.title || 'Untitled'} <span className="badge">note</span>
              </label>
            ))}
            {sources.map((s) => (
              <label
                key={s.id}
                className="field-row"
                style={{ fontSize: '0.85rem', padding: '0.2rem 0' }}
              >
                <input
                  type="checkbox"
                  checked={selected.has(s.id)}
                  onChange={() => toggleSelected(s.id)}
                />
                {s.title} <span className="badge">{s.kind}</span>
              </label>
            ))}
          </div>
          <div className="form-actions">
            <button
              className="primary-btn"
              disabled={selected.size === 0 || busy}
              onClick={() => void startCompile()}
            >
              Compile {selected.size > 0 ? `(${selected.size})` : ''}
            </button>
            <button className="ghost-btn" data-close onClick={() => setCompiling(false)}>
              Cancel
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
