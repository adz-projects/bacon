import { useCallback, useEffect, useState } from 'react';
import { ipc, onCommentDelta, onCommentDone } from '@/lib/ipc';
import type { HistoryMessage, ThreadView } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

interface ThreadPanelProps {
  noteId: string;
  onClose: () => void;
}

export default function ThreadPanel({ noteId, onClose }: ThreadPanelProps) {
  const [threads, setThreads] = useState<ThreadView[]>([]);
  const [histories, setHistories] = useState<Record<string, HistoryMessage[]>>({});
  const [streaming, setStreaming] = useState<Record<string, string>>({});
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const currentNote = useNotesStore((s) => s.currentNote);

  const refresh = useCallback(async () => {
    const list = await ipc.listThreads(noteId);
    setThreads(list);
    const entries = await Promise.all(
      list.map(async (t) => [t.id, await ipc.threadHistory(t.id)] as const)
    );
    setHistories(Object.fromEntries(entries));
  }, [noteId]);

  useEffect(() => {
    void refresh();
    const un1 = onCommentDelta((p) => {
      setStreaming((prev) => ({ ...prev, [p.thread_id]: (prev[p.thread_id] ?? '') + p.text }));
    });
    const un2 = onCommentDone((p) => {
      setStreaming((prev) => {
        const next = { ...prev };
        delete next[p.thread_id];
        return next;
      });
      if (p.error) {
        useToastStore.getState().show(p.error, 'warn');
      }
      void refresh();
    });
    return () => {
      void un1.then((f) => f());
      void un2.then((f) => f());
    };
  }, [refresh]);

  const send = async (threadId: string) => {
    const message = (drafts[threadId] ?? '').trim();
    if (!message) return;
    setBusy(threadId);
    setDrafts((prev) => ({ ...prev, [threadId]: '' }));
    try {
      await ipc.sendComment(threadId, message);
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
      setBusy(null);
    }
  };

  const accept = async (suggestionId: string) => {
    try {
      const note = await ipc.acceptSuggestion(suggestionId);
      useNotesStore.setState({ currentNote: note, dirty: false });
      await refresh();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const reject = async (suggestionId: string) => {
    try {
      await ipc.rejectSuggestion(suggestionId);
      await refresh();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  return (
    <div className="thread-panel" aria-label="Comment threads">
      <div className="history-header">
        <span style={{ flex: 1 }}>Comments</span>
        <button className="icon-btn" onClick={onClose} aria-label="Close comments">
          ✕
        </button>
      </div>
      <div className="thread-list">
        {threads.length === 0 && (
          <p className="hint" style={{ padding: '0.75rem', fontSize: '0.82rem' }}>
            Select text in the note and press Comment to start a thread.
          </p>
        )}
        {threads.map((thread) => (
          <div className="card" key={thread.id} style={{ margin: '0.5rem' }}>
            <div className="card-sub" style={{ whiteSpace: 'normal' }}>
              “{thread.anchor_quote.slice(0, 120)}
              {thread.anchor_quote.length > 120 ? '…' : ''}”
              {thread.status === 'detached' && (
                <span className="badge badge-warn" style={{ marginLeft: '0.4rem' }}>
                  detached
                </span>
              )}
            </div>
            {(histories[thread.id] ?? []).map((m, i) => (
              <div key={i} className={`thread-msg ${m.role}`}>
                {m.text}
              </div>
            ))}
            {streaming[thread.id] !== undefined && (
              <div className="thread-msg assistant">{streaming[thread.id]}▍</div>
            )}
            {busy === thread.id && streaming[thread.id] === undefined && (
              <div className="thread-msg assistant hint">Thinking…</div>
            )}
            {thread.suggestions
              .filter((s) => s.status === 'pending')
              .map((s) => (
                <div key={s.id} className="suggestion-card">
                  <div className="card-sub">Proposed edit</div>
                  <pre className="suggestion-preview">{s.replacement}</pre>
                  <div className="form-actions" style={{ marginTop: '0.4rem' }}>
                    <button className="primary-btn" onClick={() => void accept(s.id)}>
                      Accept
                    </button>
                    <button className="ghost-btn" onClick={() => void reject(s.id)}>
                      Reject
                    </button>
                  </div>
                </div>
              ))}
            {thread.status === 'open' && (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void send(thread.id).finally(() => setBusy(null));
                }}
                className="field-row"
                style={{ marginTop: '0.5rem' }}
              >
                <input
                  value={drafts[thread.id] ?? ''}
                  onChange={(e) => setDrafts((prev) => ({ ...prev, [thread.id]: e.target.value }))}
                  placeholder={currentNote ? 'Comment…' : ''}
                  aria-label="Comment on the selected passage"
                  style={{ flex: 1, fontSize: '0.82rem' }}
                  disabled={busy === thread.id}
                />
                <button type="submit" className="ghost-btn" disabled={busy === thread.id}>
                  Send
                </button>
              </form>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
