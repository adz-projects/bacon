import { useCallback, useEffect, useRef, useState } from 'react';
import {
  applyDeltaEvent,
  applyStatusEvent,
  initialStatus,
  type StatusTracker,
} from '@/lib/chatStatus';
import { ipc, onAskDelta, onAskDone, onAskStatus } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import type { Conversation, HistoryMessage } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import Dialog from '@/components/shared/Dialog';
import ChatTranscript from './ChatTranscript';
import GrowingTextarea from '@/components/shared/GrowingTextarea';
import NotePickerDialog from '@/components/shared/NotePickerDialog';
import SendButton from '@/components/shared/SendButton';
import { useToastStore } from '@/stores/toastStore';

export default function FolderChatView() {
  const folderId = useRouteStore((s) => s.chatFolderId);
  const folders = useNotesStore((s) => s.folders);
  const notes = useNotesStore((s) => s.notes);
  const sources = useNotesStore((s) => s.sources);
  const goto = useRouteStore((s) => s.goto);
  const openNote = useNotesStore((s) => s.openNote);

  const [conversation, setConversation] = useState<Conversation | null>(null);
  const [messages, setMessages] = useState<HistoryMessage[]>([]);
  const [question, setQuestion] = useState('');
  const [streaming, setStreaming] = useState('');
  const [busy, setBusy] = useState(false);
  const [statusTracker, setStatusTracker] = useState<StatusTracker | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [compiling, setCompiling] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [adding, setAdding] = useState<string | null>(null);
  const convRef = useRef<string | null>(null);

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
      // The engine holds the transcript; re-fetching it brings the citations
      // with it, so they are still there after a reload.
      if (convRef.current) {
        void ipc.conversationHistory(convRef.current).then(setMessages);
      }
    });
    return () => {
      void un1.then((f) => f());
      void un2.then((f) => f());
      void un3.then((f) => f());
    };
  }, []);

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
    setStreaming('');
    setStatusTracker(initialStatus(`Getting context from ${folder.name}…`));
    setQuestion('');
    setMessages((prev) => [...prev, { role: 'user', text: q, citations: [] }]);
    try {
      await ipc.askSend(conversation.id, q);
    } catch (e) {
      setBusy(false);
      setStatusTracker(undefined);
      setError(String(e));
    }
  };

  const startCompile = async () => {
    if (selected.size === 0 || !conversation) return;
    setCompiling(false);
    setBusy(true);
    setError(null);
    setStreaming('');
    setStatusTracker(
      initialStatus(
        selected.size === 1 ? 'Reading selected item…' : `Reading ${selected.size} selected items…`
      )
    );
    try {
      await ipc.compileSend(conversation.id, [...selected]);
    } catch (e) {
      setBusy(false);
      setStatusTracker(undefined);
      setError(String(e));
    }
  };

  const saveAnswer = async (text: string, asked: string) => {
    try {
      const title = asked.trim() ? asked.trim() : `Compiled: ${folder.name}`;
      const note = await ipc.saveAnswer(title, text, folderId);
      await useNotesStore.getState().refreshLists();
      await openNote(note.id);
      goto('notes');
    } catch (e) {
      setError(String(e));
    }
  };

  const addToNote = async (noteId: string, title: string) => {
    const text = adding;
    setAdding(null);
    if (!text) return;
    try {
      await ipc.appendAnswer(noteId, text);
      void useNotesStore.getState().refreshLists();
      useToastStore.getState().show(`Added to “${title || 'Untitled'}”.`, 'info', {
        label: 'Open',
        run: () => {
          void openNote(noteId).then(() => goto('notes'));
        },
      });
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const stop = () => {
    if (conversation) void ipc.stopTurn('ask', conversation.id).catch(() => {});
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
      <ChatTranscript
        messages={messages}
        streaming={streaming}
        busy={busy}
        tracker={statusTracker}
        fallbackStatus={`Getting context from ${folder.name}…`}
        onCite={(c) => void openCitation(c)}
        onSave={(text, asked) => void saveAnswer(text, asked)}
        saveLabel={`Save as note in ${folder.name}`}
        onAddToNote={(text) => setAdding(text)}
      />
      {error && (
        <p className="form-error" style={{ padding: '0 1rem' }}>
          {error}
        </p>
      )}
      <form
        className="chat-input"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <GrowingTextarea
          value={question}
          onValueChange={setQuestion}
          onSubmit={() => void send()}
          placeholder={`Ask about ${folder.name} and its subfolders…`}
          aria-label="Folder chat question"
          style={{ flex: 1 }}
          disabled={busy}
        />
        <SendButton busy={busy} onStop={stop} disabled={!question.trim()} />
      </form>
      {adding !== null && (
        <NotePickerDialog
          title="Add the answer to a note"
          hint="The answer goes at the end of the note you choose; its text before is kept in History."
          confirmLabel="Add to note"
          onPick={(id, title) => void addToNote(id, title)}
          onClose={() => setAdding(null)}
        />
      )}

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
