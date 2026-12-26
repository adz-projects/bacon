import { useEffect, useState } from 'react';
import { initialStatus } from '@/lib/chatStatus';
import { ipc } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import { isCompileRequest } from '@/lib/conversations';
import { useChatStore } from '@/stores/chatStore';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useStackStore } from '@/stores/stackStore';
import { useToastStore } from '@/stores/toastStore';
import Dialog from '@/components/shared/Dialog';
import GrowingTextarea from '@/components/shared/GrowingTextarea';
import NotePickerDialog from '@/components/shared/NotePickerDialog';
import SendButton from '@/components/shared/SendButton';
import type { Folder } from '@/lib/types';
import ChatTranscript from './ChatTranscript';
import ConversationHistory from './ConversationHistory';
import { useConversations } from './useConversations';

export default function FolderChatView() {
  const folderId = useRouteStore((s) => s.chatFolderId);
  const folder = useNotesStore((s) => s.folders.find((f) => f.id === folderId));

  if (!folder) {
    return (
      <div className="content">
        <div className="empty-state">No folder selected for chat.</div>
      </div>
    );
  }
  return <FolderChat key={folder.id} folder={folder} />;
}

function FolderChat({ folder }: { folder: Folder }) {
  const notes = useNotesStore((s) => s.notes);
  const sources = useNotesStore((s) => s.sources);
  const goto = useRouteStore((s) => s.goto);
  const openNote = useNotesStore((s) => s.openNote);
  const stack = useStackStore((s) => s.status);

  const {
    id: conversationId,
    chat,
    conversations,
    open,
    ensure,
  } = useConversations(folder.id, folder.name);
  const [question, setQuestion] = useState('');
  // Between pressing Send and the question being on its way.
  const [sending, setSending] = useState(false);
  const busy = chat.busy || sending;
  const [error, setError] = useState<string | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [compiling, setCompiling] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [adding, setAdding] = useState<string | null>(null);
  const preparing = `Getting context from ${folder.name}…`;
  const engineUp = stack === 'ok';

  // What went wrong belongs to the conversation it went wrong in.
  useEffect(() => setError(null), [conversationId]);

  /** Run a turn on the conversation on screen; false when it was not taken. */
  const start = async (run: (id: string) => Promise<boolean>) => {
    setSending(true);
    setError(null);
    try {
      return await run(await ensure());
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setSending(false);
    }
  };

  const send = async () => {
    const q = question.trim();
    if (!q || busy || !engineUp) return;
    setQuestion('');
    const taken = await start((id) => useChatStore.getState().ask(id, q, preparing));
    // A question that was not taken goes back in the box.
    if (!taken) setQuestion((now) => now || q);
  };

  const startCompile = async () => {
    if (selected.size === 0 || busy) return;
    setCompiling(false);
    const items = [...selected];
    const label =
      items.length === 1 ? 'Reading selected item…' : `Reading ${items.length} selected items…`;
    await start((id) => useChatStore.getState().compile(id, items, label));
  };

  const saveAnswer = async (text: string, asked: string) => {
    try {
      // A compiled note is titled by its own heading; this is for one without.
      const title =
        !asked.trim() || isCompileRequest(asked) ? `Compiled: ${folder.name}` : asked.trim();
      const note = await ipc.saveAnswer(title, text, folder.id);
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

  const toggleSelected = (id: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const saveLabel = `Save as note in ${folder.name}`;

  return (
    <div className="content chat-view">
      <div className="list-header">
        <h2>Chat: {folder.name}</h2>
        {conversations.length > 0 && (
          <button
            className="ghost-btn"
            aria-expanded={historyOpen}
            onClick={() => setHistoryOpen((v) => !v)}
            title="Earlier conversations about this folder"
          >
            History
          </button>
        )}
        {(chat.messages.length > 0 || chat.busy) && (
          <button
            className="ghost-btn"
            disabled={sending}
            onClick={() => {
              setHistoryOpen(false);
              open(null);
            }}
            title="Start again with an empty chat; this one stays in History"
          >
            New chat
          </button>
        )}
        <button
          className="ghost-btn"
          onClick={() => setCompiling(true)}
          disabled={busy || !engineUp}
        >
          Compile into note
        </button>
        <button className="icon-btn" onClick={() => goto('notes')} aria-label="Back to notes">
          ✕
        </button>
      </div>
      {historyOpen && (
        <div className="chat-history">
          <ConversationHistory
            conversations={conversations}
            currentId={conversationId}
            unnamed={folder.name}
            onOpen={(id) => {
              setHistoryOpen(false);
              open(id);
            }}
          />
        </div>
      )}
      {!engineUp && (
        <p className="chat-notice" role="status">
          {stack === 'starting'
            ? 'The engine is still starting. This chat opens as soon as it is ready.'
            : 'The engine is not running, so this chat cannot show its messages or answer. Your notes and files are not affected. The chat opens again when the engine is back.'}
        </p>
      )}
      {engineUp && chat.loadError && !busy && (
        <p className="chat-notice" role="status">
          The earlier messages could not be shown. {chat.loadError}{' '}
          <button
            className="link-btn"
            onClick={() => conversationId && void useChatStore.getState().load(conversationId)}
          >
            Try again
          </button>
        </p>
      )}
      {engineUp && !chat.loadError && chat.messages.length === 0 && !busy && (
        <p className="chat-notice">
          Ask anything about the notes and files in {folder.name} and its subfolders. Answers come
          only from there and cite where each part came from.
        </p>
      )}
      <ChatTranscript
        messages={chat.messages}
        streaming={chat.streaming}
        busy={busy}
        tracker={chat.busy ? chat.tracker : initialStatus(preparing)}
        fallbackStatus={preparing}
        onCite={(c) => void openCitation(c)}
        onSave={(text, asked) => void saveAnswer(text, asked)}
        saveLabel={saveLabel}
        onAddToNote={(text) => setAdding(text)}
      />
      {(error ?? chat.error) && (
        <p className="form-error" style={{ padding: '0 1rem' }}>
          {error ?? chat.error}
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
        <SendButton
          busy={busy}
          onStop={() => conversationId && useChatStore.getState().stop(conversationId)}
          disabled={!question.trim() || !engineUp}
        />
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
            Tick the notes and sources to write one note from. It appears in this chat as an answer;
            to keep it, choose “{saveLabel}” under it. The items you tick share about 5,000 words of
            room, each read from its start, and the chat says what did not fit.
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
