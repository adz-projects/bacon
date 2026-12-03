import { useCallback, useEffect, useRef, useState } from 'react';
import {
  applyDeltaEvent,
  applyStatusEvent,
  initialStatus,
  type StatusTracker,
} from '@/lib/chatStatus';
import { ipc, onAskDelta, onAskDone, onAskStatus } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import { displayModelName } from '@/lib/models';
import type {
  AppliedChanges,
  AskContext,
  AskFocus,
  Conversation,
  FolderGatherApplied,
  FolderGatherPreview,
  HistoryMessage,
  SearchHit,
} from '@/lib/types';
import { useAskStore } from '@/stores/askStore';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';
import ChatTranscript from '@/components/chat/ChatTranscript';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import GrowingTextarea from '@/components/shared/GrowingTextarea';
import NotePickerDialog from '@/components/shared/NotePickerDialog';
import SendButton from '@/components/shared/SendButton';

interface AskBoxProps {
  onClose: () => void;
}

const SEARCH_DELAY_MS = 300;
const VAULT = 'vault';

/** How a conversation is listed: its title (its first question) and day. */
function conversationLabel(c: Conversation): string {
  const title = c.title.trim() && c.title !== 'Ask everything' ? c.title : 'New chat';
  return title;
}

function shortDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime())
    ? ''
    : d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
}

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
  const [conversation, setConversation] = useState<Conversation | null>(null);
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [deleting, setDeleting] = useState<Conversation | null>(null);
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
  const [adding, setAdding] = useState<string | null>(null);
  // The open note goes with each question unless the user takes it off;
  // it comes back when another note is opened.
  const [noteDismissed, setNoteDismissed] = useState<string | null>(null);
  const [selectionDismissed, setSelectionDismissed] = useState<string | null>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const rootRef = useRef<HTMLElement>(null);
  const convRef = useRef<string | null>(null);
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

  const refreshConversations = useCallback(async () => {
    const all = await ipc.listConversations(null).catch(() => [] as Conversation[]);
    setConversations(all);
    return all;
  }, []);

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
    setStreaming('');
    setBusy(false);
    setError(null);
    setMessages([]);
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
    void refreshConversations().then((all) =>
      all[0] && convRef.current === null ? adopt(all[0]) : undefined
    );
  }, [adopt, refreshConversations]);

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
      void refreshConversations();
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
  }, [refreshConversations]);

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
    const focus: AskFocus | null = openHere
      ? { note_id: openHere.id, selection: attachedSelection }
      : null;
    try {
      // The open note's latest typing is what the model should read.
      if (openHere) await useNotesStore.getState().flushEditor();
      let conv = conversation;
      if (!conv) {
        conv = await ipc.startConversation(null, 'Ask everything');
        setConversation(conv);
        convRef.current = conv.id;
      }
      setMessages((prev) => [...prev, { role: 'user', text: q, citations: [] }]);
      await ipc.askSend(conv.id, q, focus);
    } catch (e) {
      setBusy(false);
      setStatusTracker(undefined);
      setError(String(e));
    }
  };

  const stop = () => {
    if (conversation) void ipc.stopTurn('ask', conversation.id).catch(() => {});
  };

  const newChat = async () => {
    if (busy) return;
    try {
      const conv = await ipc.startConversation(null, 'Ask everything');
      setHits(null);
      setHistoryOpen(false);
      await adopt(conv);
      void refreshConversations();
      inputRef.current?.focus();
    } catch (e) {
      setError(String(e));
    }
  };

  const removeConversation = async (conv: Conversation) => {
    setDeleting(null);
    try {
      await ipc.deleteConversation(conv.id);
      const rest = await refreshConversations();
      if (conversation?.id === conv.id) {
        if (rest[0]) await adopt(rest[0]);
        else {
          setConversation(null);
          convRef.current = null;
          setMessages([]);
        }
      }
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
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
        useNotesStore.setState({ currentNote: note, dirty: false });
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
        <span className="ask-title">Ask your library</span>
        <span style={{ flex: 1 }} />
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
          <button className="ghost-btn" onClick={() => void newChat()} disabled={busy}>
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
        <ul className="ask-history" aria-label="Earlier conversations">
          {conversations.map((c) => (
            <li key={c.id} className={c.id === conversation?.id ? 'current' : ''}>
              <button
                className="ask-history-open"
                disabled={busy}
                onClick={() => {
                  setHistoryOpen(false);
                  void adopt(c);
                }}
                aria-current={c.id === conversation?.id ? 'true' : undefined}
              >
                <span className="ask-history-title">{conversationLabel(c)}</span>
                <span className="hint">{shortDate(c.created_at)}</span>
              </button>
              <button
                className="icon-btn"
                aria-label={`Delete conversation ${conversationLabel(c)}`}
                title="Delete this conversation"
                disabled={busy}
                onClick={() => setDeleting(c)}
              >
                ✕
              </button>
            </li>
          ))}
        </ul>
      )}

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

      {(messages.length > 0 || busy || streaming) && !degraded && (
        <ChatTranscript
          className="ask-transcript"
          messages={messages}
          streaming={streaming}
          busy={busy}
          tracker={statusTracker}
          onCite={(c) => void cite(c)}
          onSave={(text, asked) => void saveAsNote(text, asked)}
          onAddToNote={(text) => setAdding(text)}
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
      {deleting && (
        <ConfirmDialog
          title="Delete this conversation?"
          message={`“${conversationLabel(deleting)}” and its answers are deleted. Notes saved from it stay. This cannot be undone.`}
          confirmLabel="Delete"
          danger
          onConfirm={() => void removeConversation(deleting)}
          onClose={() => setDeleting(null)}
        />
      )}
    </aside>
  );
}
