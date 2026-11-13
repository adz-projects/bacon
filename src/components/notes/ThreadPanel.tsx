import { useCallback, useEffect, useRef, useState } from 'react';
import { ipc, onCommentDelta, onCommentDone } from '@/lib/ipc';
import { openCitation } from '@/lib/citations';
import type { HistoryMessage, ThreadView } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import AnswerText from '@/components/shared/AnswerText';

interface ThreadPanelProps {
  threads: ThreadView[];
  activeThreadId: string | null;
  /** Select a thread and scroll the note to its passage. */
  onFocusThread: (threadId: string) => void;
  /** Reload the thread list (after a reply, an accepted suggestion…). */
  onChanged: () => Promise<void>;
  onClose: () => void;
}

export default function ThreadPanel({
  threads,
  activeThreadId,
  onFocusThread,
  onChanged,
  onClose,
}: ThreadPanelProps) {
  const [histories, setHistories] = useState<Record<string, HistoryMessage[]>>({});
  const [streaming, setStreaming] = useState<Record<string, string>>({});
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const currentNote = useNotesStore((s) => s.currentNote);
  const cardRefs = useRef<Record<string, HTMLDivElement | null>>({});

  // Histories live in the engine; re-fetch them when the set of threads
  // changes (not on every anchor update).
  const threadKey = threads.map((t) => t.id).join(',');
  const loadHistories = useCallback(async () => {
    const entries = await Promise.all(
      threads.map(async (t) => [t.id, await ipc.threadHistory(t.id).catch(() => [])] as const)
    );
    setHistories(Object.fromEntries(entries));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [threadKey]);

  useEffect(() => {
    void loadHistories();
  }, [loadHistories]);

  useEffect(() => {
    const un1 = onCommentDelta((p) => {
      setStreaming((prev) => ({ ...prev, [p.thread_id]: (prev[p.thread_id] ?? '') + p.text }));
    });
    const un2 = onCommentDone((p) => {
      setStreaming((prev) => {
        const next = { ...prev };
        delete next[p.thread_id];
        return next;
      });
      setBusy((cur) => (cur === p.thread_id ? null : cur));
      if (p.error) {
        useToastStore.getState().show(p.error, 'warn');
      }
      void loadHistories();
      void onChanged();
    });
    return () => {
      void un1.then((f) => f());
      void un2.then((f) => f());
    };
  }, [loadHistories, onChanged]);

  // Bring the focused thread's card into view when its text is clicked.
  useEffect(() => {
    if (activeThreadId) {
      cardRefs.current[activeThreadId]?.scrollIntoView?.({ block: 'nearest' });
    }
  }, [activeThreadId]);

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
      await onChanged();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const reject = async (suggestionId: string) => {
    try {
      await ipc.rejectSuggestion(suggestionId);
      await onChanged();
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
            Select text in the note and press Comment to start a thread. The commented passage stays
            highlighted and moves with the text as you edit.
          </p>
        )}
        {threads.map((thread) => (
          <div
            className={`card thread-card${thread.id === activeThreadId ? ' active' : ''}`}
            key={thread.id}
            ref={(el) => {
              cardRefs.current[thread.id] = el;
            }}
            style={{ margin: '0.5rem' }}
          >
            <button
              className="card-sub"
              style={{ whiteSpace: 'normal', textAlign: 'left', width: '100%' }}
              onClick={() => onFocusThread(thread.id)}
              title="Show this passage in the note"
            >
              “{thread.anchor_quote.slice(0, 120)}
              {thread.anchor_quote.length > 120 ? '…' : ''}”
              {thread.status === 'detached' && (
                <span
                  className="badge badge-warn"
                  style={{ marginLeft: '0.4rem' }}
                  title="The commented text was deleted from the note"
                >
                  detached
                </span>
              )}
            </button>
            {(histories[thread.id] ?? []).map((m, i) => (
              <div key={i} className={`thread-msg ${m.role}`}>
                {m.role === 'assistant' ? (
                  <AnswerText
                    text={m.text}
                    citations={m.citations ?? []}
                    onCite={(c) => void openCitation(c)}
                  />
                ) : (
                  m.text
                )}
              </div>
            ))}
            {streaming[thread.id] !== undefined && (
              <div className="thread-msg assistant">
                <AnswerText text={streaming[thread.id]} citations={[]} onCite={() => {}} />▍
              </div>
            )}
            {busy === thread.id && streaming[thread.id] === undefined && (
              <div className="thread-msg assistant hint">Checking your library…</div>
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
                  void send(thread.id);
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
