import { useCallback, useEffect, useRef, useState } from 'react';
import { initialStatus } from '@/lib/chatStatus';
import { ipc } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import { displayModelName } from '@/lib/models';
import type {
  AskContext,
  AskFocus,
  FolderGatherApplied,
  FolderGatherPreview,
  SearchHit,
} from '@/lib/types';
import { useAskStore } from '@/stores/askStore';
import { useChatStore } from '@/stores/chatStore';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';
import ChatTranscript from '@/components/chat/ChatTranscript';
import ConversationHistory from '@/components/chat/ConversationHistory';
import { useConversations } from '@/components/chat/useConversations';
import GrowingTextarea from '@/components/shared/GrowingTextarea';
import NotePickerDialog from '@/components/shared/NotePickerDialog';
import SendButton from '@/components/shared/SendButton';

interface AskBoxProps {
  onClose: () => void;
}

const SEARCH_DELAY_MS = 300;
const VAULT = 'vault';

/** What a conversation is called until its first question names it. */
const UNNAMED = 'Ask everything';

/** Ask everything: a NotebookLM-style chat over the whole library, docked
    beside whatever is open. Each question is answered from retrieved
    passages plus a map of what the library holds — the note open beside it
    first, and the text selected in it when that is attached; answers cite
    the passages they came from, and a citation opens beside the panel. The
    conversation persists (the engine keeps the transcript), so follow-ups
    work, and earlier conversations are a click away. */
export default function AskBox({ onClose }: AskBoxProps) {
  const [context, setContext] = useState<AskContext | null>(null);
  const [question, setQuestion] = useState('');
  const { id: conversationId, chat, conversations, open, ensure } = useConversations(null, UNNAMED);
  const { messages } = chat;
  const [historyOpen, setHistoryOpen] = useState(false);
  // Between pressing Ask and the question being on its way.
  const [sending, setSending] = useState(false);
  const busy = chat.busy || sending;
  const [error, setError] = useState<string | null>(null);
  const [hits, setHits] = useState<SearchHit[] | null>(null);
  const [adding, setAdding] = useState<string | null>(null);
  // The open note goes with each question unless the user takes it off;
  // it comes back when another note is opened.
  const [noteDismissed, setNoteDismissed] = useState<string | null>(null);
  const [selectionDismissed, setSelectionDismissed] = useState<string | null>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const rootRef = useRef<HTMLElement>(null);
  // The latest degraded-mode search; older answers are dropped.
  const searchSeq = useRef(0);
  const searchTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const openNote = useNotesStore((s) => s.openNote);
  const openSource = useNotesStore((s) => s.openSource);
  const currentNote = useNotesStore((s) => s.currentNote);
  const selection = useAskStore((s) => s.selection);
  const goto = useRouteStore((s) => s.goto);

  const openHere =
    currentNote && currentNote.folder_id !== VAULT && noteDismissed !== currentNote.id
      ? currentNote
      : null;
  const selectionKey = selection ? `${selection.noteId}:${selection.text}` : '';
  const attachedSelection =
    selection &&
    openHere &&
    selection.noteId === openHere.id &&
    selection.text.trim() &&
    selectionDismissed !== selectionKey
      ? selection.text
      : null;

  const undoChanges = async (index: number) => {
    if (!conversationId) return;
    try {
      await useChatStore.getState().undo(conversationId, index);
    } catch (e) {
      setError(String(e));
    }
  };

  // What went wrong belongs to the conversation it went wrong in.
  useEffect(() => setError(null), [conversationId]);

  useEffect(() => {
    inputRef.current?.focus();
    void ipc
      .askContext()
      .then(setContext)
      .catch(() => setContext(null));
  }, []);

  // Escape closes the panel when the focus is in it (and no dialog is up).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      if (document.querySelector('.dialog-backdrop')) return;
      if (!rootRef.current?.contains(document.activeElement)) return;
      onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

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
    setSending(true);
    setHits(null);
    setQuestion('');
    const focus: AskFocus | null = openHere
      ? { note_id: openHere.id, selection: attachedSelection }
      : null;
    // A question that was not taken goes back in the box, unless there is a
    // new one in it by now.
    const giveBack = () => setQuestion((now) => now || (text === undefined ? q : ''));
    try {
      // The open note's latest typing is what the model should read.
      if (openHere) await useNotesStore.getState().flushEditor();
      const id = await ensure();
      const taken = await useChatStore
        .getState()
        .ask(id, q, 'Getting context from your library…', focus);
      if (!taken) giveBack();
    } catch (e) {
      giveBack();
      setError(String(e));
    } finally {
      setSending(false);
    }
  };

  const stop = () => {
    if (conversationId) useChatStore.getState().stop(conversationId);
  };

  const newChat = () => {
    setHits(null);
    setHistoryOpen(false);
    open(null);
    inputRef.current?.focus();
  };

  // A citation opens in the notes view beside the panel, which stays open.
  const cite = async (citation: Parameters<typeof openCitation>[0]) => {
    await openCitation(citation);
  };

  const openHit = async (hit: SearchHit) => {
    if (hit.note_id) {
      await openNote(hit.note_id);
    } else if (hit.source_id) {
      await openSource(hit.source_id);
    }
    goto('notes');
  };

  const genres = useNotesStore((s) => s.genres);
  const subjects = useNotesStore((s) => s.subjects);
  const refreshLists = useNotesStore((s) => s.refreshLists);

  const [gatherOpen, setGatherOpen] = useState(false);
  const [gatherFolder, setGatherFolder] = useState('');
  const [gatherGenreId, setGatherGenreId] = useState('');
  const [gatherSubjectId, setGatherSubjectId] = useState('');
  const [gatherPreview, setGatherPreview] = useState<FolderGatherPreview | null>(null);
  const [gatherChecked, setGatherChecked] = useState<Set<string>>(new Set());
  const [gatherMakeRule, setGatherMakeRule] = useState(false);
  const [gatherApplied, setGatherApplied] = useState<FolderGatherApplied | null>(null);
  const [gatherBusy, setGatherBusy] = useState(false);

  const runGatherPreview = async () => {
    if (!gatherFolder.trim()) {
      useToastStore.getState().show('Enter a folder name first', 'warn');
      return;
    }
    setGatherBusy(true);
    setGatherApplied(null);
    try {
      const prev = await ipc.previewFolderGather(gatherFolder.trim(), {
        genre_id: gatherGenreId || null,
        schema_type: null,
        subject_ids: gatherSubjectId ? [gatherSubjectId] : [],
        folder_id: null,
        needs_look: false,
      });
      setGatherPreview(prev);
      setGatherChecked(new Set(prev.items.map((it) => `${it.item_kind}:${it.item_id}`)));
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    } finally {
      setGatherBusy(false);
    }
  };

  const confirmGather = async () => {
    if (!gatherPreview) return;
    const selected = gatherPreview.items
      .filter((it) => gatherChecked.has(`${it.item_kind}:${it.item_id}`))
      .map((it) => ({ item_kind: it.item_kind, item_id: it.item_id }));
    if (selected.length === 0) {
      useToastStore.getState().show('Select at least one item to gather', 'warn');
      return;
    }
    setGatherBusy(true);
    try {
      const hasRuleCriteria = !!(
        gatherPreview.filter.genre_id || gatherPreview.filter.subject_ids.length > 0
      );
      const res = await ipc.applyFolderGather(
        gatherPreview.target_folder_name,
        gatherPreview.target_folder_id,
        selected,
        gatherMakeRule && hasRuleCriteria ? gatherPreview.filter : null
      );
      setGatherApplied(res);
      setGatherPreview(null);
      await refreshLists();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    } finally {
      setGatherBusy(false);
    }
  };

  const undoGather = async () => {
    if (!gatherApplied) return;
    setGatherBusy(true);
    try {
      await ipc.undoSortingEntry(gatherApplied.log_entry_id);
      setGatherApplied(null);
      await refreshLists();
      useToastStore.getState().show('Folder gather undone', 'info');
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    } finally {
      setGatherBusy(false);
    }
  };

  const saveAsNote = async (text: string, asked: string) => {
    try {
      const note = await ipc.saveAnswer(asked.trim() || 'Saved answer', text, null);
      await useNotesStore.getState().refreshLists();
      await openNote(note.id);
      goto('notes');
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const addToNote = async (noteId: string, title: string) => {
    const text = adding;
    setAdding(null);
    if (!text) return;
    try {
      const notes = useNotesStore.getState();
      // Typing still waiting to be saved goes in first.
      if (notes.currentNote?.id === noteId) await notes.flushEditor();
      const note = await ipc.appendAnswer(noteId, text);
      if (useNotesStore.getState().currentNote?.id === noteId) {
        useNotesStore.getState().adoptNote(note);
      }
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

  const starters = [
    ...(openHere ? [`What else in my library relates to “${openHere.title || 'this note'}”?`] : []),
    ...(context?.starters ?? []),
  ].slice(0, 4);

  return (
    <aside className="ask-panel" aria-label="Ask your library" ref={rootRef}>
      <div className="ask-header">
        <span className="ask-title">
          Ask<span className="ask-title-rest"> your library</span>
        </span>
        <button
          className="ghost-btn"
          aria-expanded={gatherOpen}
          onClick={() => {
            setGatherOpen((v) => !v);
            setGatherApplied(null);
          }}
          title="Gather matching notes and sources into a folder (preview before moving)"
        >
          Gather…
        </button>
        {conversations.length > 0 && (
          <button
            className="ghost-btn"
            aria-expanded={historyOpen}
            onClick={() => setHistoryOpen((v) => !v)}
            title="Earlier conversations"
          >
            History
          </button>
        )}
        {messages.length > 0 && (
          <button className="ghost-btn" onClick={newChat} disabled={sending}>
            New chat
          </button>
        )}
        <button className="icon-btn" onClick={onClose} aria-label="Close Ask">
          ✕
        </button>
      </div>

      {context?.model_name && !degraded && (
        <p
          className="hint ask-model"
          title={`${context.provider_name ?? context.model_name} — your question and the retrieved passages are sent to this model`}
        >
          Answered by {displayModelName(context.model_name)}
        </p>
      )}

      {gatherOpen && (
        <div className="gather-card">
          <div className="card-row" style={{ justifyContent: 'space-between' }}>
            <strong>Gather items into a folder</strong>
            <button
              type="button"
              className="icon-btn"
              aria-label="Close Gather"
              onClick={() => setGatherOpen(false)}
            >
              ✕
            </button>
          </div>
          <div className="gather-controls">
            <input
              value={gatherFolder}
              onChange={(e) => setGatherFolder(e.target.value)}
              placeholder="Target folder name…"
              aria-label="Target folder name"
            />
            <select
              className="filter-select"
              value={gatherGenreId}
              aria-label="Gather genre filter"
              onChange={(e) => setGatherGenreId(e.target.value)}
            >
              <option value="">Any genre</option>
              {genres.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name}
                </option>
              ))}
            </select>
            <select
              className="filter-select"
              value={gatherSubjectId}
              aria-label="Gather subject filter"
              onChange={(e) => setGatherSubjectId(e.target.value)}
            >
              <option value="">Any subject</option>
              {subjects.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="ghost-btn"
              disabled={gatherBusy || !gatherFolder.trim()}
              onClick={() => void runGatherPreview()}
            >
              {gatherBusy ? 'Checking…' : 'Preview'}
            </button>
          </div>

          {gatherPreview && (
            <div className="gather-preview">
              <p className="hint" style={{ margin: '0.25rem 0' }}>
                {gatherPreview.items.length === 0
                  ? `No items outside “${gatherPreview.target_folder_name}” match.`
                  : `${gatherPreview.items.length} matching items → ${
                      gatherPreview.target_folder_id ? 'existing' : 'new'
                    } folder “${gatherPreview.target_folder_name}”:`}
              </p>
              {gatherPreview.items.length > 0 && (
                <>
                  <ul className="gather-list">
                    {gatherPreview.items.map((it) => {
                      const k = `${it.item_kind}:${it.item_id}`;
                      return (
                        <li key={k} className="gather-row">
                          <label className="field-row" style={{ gap: '0.45rem', flex: 1 }}>
                            <input
                              type="checkbox"
                              checked={gatherChecked.has(k)}
                              onChange={(e) => {
                                setGatherChecked((prev) => {
                                  const next = new Set(prev);
                                  if (e.target.checked) next.add(k);
                                  else next.delete(k);
                                  return next;
                                });
                              }}
                            />
                            <div>
                              <div>{it.title || 'Untitled'}</div>
                              <div className="hint" style={{ fontSize: '0.72rem' }}>
                                In {it.current_folder_name} · {it.reason}
                              </div>
                            </div>
                          </label>
                        </li>
                      );
                    })}
                  </ul>
                  {(gatherPreview.filter.genre_id ||
                    gatherPreview.filter.subject_ids.length > 0) && (
                    <label className="field-row" style={{ fontSize: '0.78rem', gap: '0.4rem' }}>
                      <input
                        type="checkbox"
                        checked={gatherMakeRule}
                        onChange={(e) => setGatherMakeRule(e.target.checked)}
                      />
                      <span>Keep updated automatically (opt-in folder rule)</span>
                    </label>
                  )}
                  <div className="form-actions" style={{ marginTop: '0.45rem' }}>
                    <button
                      type="button"
                      className="primary-btn"
                      disabled={gatherBusy || gatherChecked.size === 0}
                      onClick={() => void confirmGather()}
                    >
                      Gather {gatherChecked.size} items
                    </button>
                  </div>
                </>
              )}
            </div>
          )}

          {gatherApplied && (
            <div
              className="card-row"
              style={{ justifyContent: 'space-between', marginTop: '0.4rem' }}
            >
              <span className="hint">
                Moved {gatherApplied.moved_count} items into “{gatherApplied.folder_name}”.
                {gatherApplied.rule_id ? ' Rule active.' : ''}
              </span>
              <button
                type="button"
                className="ghost-btn"
                disabled={gatherBusy}
                onClick={() => void undoGather()}
              >
                Undo
              </button>
            </div>
          )}
        </div>
      )}

      {historyOpen && (
        <ConversationHistory
          conversations={conversations}
          currentId={conversationId}
          unnamed={UNNAMED}
          onOpen={(id) => {
            setHistoryOpen(false);
            open(id);
          }}
        />
      )}

      {degraded && (
        <p className="hint" style={{ fontSize: '0.8rem', margin: '0.4rem 0' }}>
          {!context?.engine_up
            ? 'The engine is down — showing ranked search results instead.'
            : 'No provider is set — showing ranked search results instead.'}
        </p>
      )}

      {messages.length === 0 && !busy && !degraded && !chat.loadError && (
        <div className="ask-empty">
          <p className="hint">
            Ask anything about your notes and imported files. Answers come only from your library
            and cite where each part came from — rest on a citation to read the passage.
          </p>
          <div className="ask-starters">
            {starters.map((s) => (
              <button key={s} className="ghost-btn" onClick={() => void submit(s)}>
                {s}
              </button>
            ))}
          </div>
        </div>
      )}

      {chat.loadError && !busy && !degraded && (
        <p className="form-error">
          The earlier messages could not be shown. {chat.loadError}{' '}
          <button
            className="link-btn"
            onClick={() => conversationId && void useChatStore.getState().load(conversationId)}
          >
            Try again
          </button>
        </p>
      )}

      {(messages.length > 0 || busy) && !degraded && (
        <ChatTranscript
          className="ask-transcript"
          messages={messages}
          streaming={chat.streaming}
          busy={busy}
          tracker={chat.busy ? chat.tracker : initialStatus('Getting context from your library…')}
          onCite={(c) => void cite(c)}
          onSave={(text, asked) => void saveAsNote(text, asked)}
          onAddToNote={(text) => setAdding(text)}
          afterAnswer={(i) => {
            const set = chat.changes[i];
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
      {(error ?? chat.error) && <p className="form-error">{error ?? chat.error}</p>}
      {!degraded && (openHere || attachedSelection) && (
        <div className="ask-focus" aria-label="Sent with your question">
          {openHere && (
            <span className="ask-chip" title="This note's passages come first in the answer">
              <span className="ask-chip-text">This note: {openHere.title || 'Untitled'}</span>
              <button
                className="icon-btn"
                aria-label="Don't send the open note with the question"
                onClick={() => setNoteDismissed(openHere.id)}
              >
                ✕
              </button>
            </span>
          )}
          {attachedSelection && (
            <span className="ask-chip" title={attachedSelection.slice(0, 400)}>
              <span className="ask-chip-text">
                Selected: “{attachedSelection.replace(/\s+/g, ' ').slice(0, 50)}
                {attachedSelection.length > 50 ? '…' : ''}”
              </span>
              <button
                className="icon-btn"
                aria-label="Don't send the selection with the question"
                onClick={() => setSelectionDismissed(selectionKey)}
              >
                ✕
              </button>
            </span>
          )}
        </div>
      )}
      {!degraded && currentNote && noteDismissed === currentNote.id && (
        <button
          className="link-btn ask-focus-restore"
          onClick={() => setNoteDismissed(null)}
          title="Send the open note with your questions again"
        >
          + Ask about this note
        </button>
      )}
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
          placeholder={
            attachedSelection
              ? 'Ask about the selected text…'
              : messages.length > 0
                ? 'Ask a follow-up…'
                : 'Ask over the whole library… @ brings in a note'
          }
          aria-label="Question"
          style={{ flex: 1, fontSize: '1rem' }}
          disabled={busy}
        />
        {!degraded && (
          <SendButton busy={busy} onStop={stop} disabled={!question.trim()} label="Ask" />
        )}
      </form>
      {adding !== null && (
        <NotePickerDialog
          title="Add the answer to a note"
          hint="The answer goes at the end of the note you choose; its text before is kept in History."
          confirmLabel="Add to note"
          preferred={currentNote && currentNote.folder_id !== VAULT ? currentNote : null}
          onPick={(id, title) => void addToNote(id, title)}
          onClose={() => setAdding(null)}
        />
      )}
    </aside>
  );
}
