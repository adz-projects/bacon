import { useCallback, useEffect, useState } from 'react';
import { ipc, onFilingChanged } from '@/lib/ipc';
import type { FilingEntry, FilingSuggestion } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

export default function FilingPanel() {
  const [suggestions, setSuggestions] = useState<FilingSuggestion[]>([]);
  const [log, setLog] = useState<FilingEntry[]>([]);
  const folders = useNotesStore((s) => s.folders);
  const refreshLists = useNotesStore((s) => s.refreshLists);

  const refresh = useCallback(async () => {
    try {
      const [s, l] = await Promise.all([ipc.listFilingSuggestions(null), ipc.listFilingLog(null)]);
      setSuggestions(s);
      setLog(l);
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  }, []);

  useEffect(() => {
    void refresh();
    const un = onFilingChanged(() => void refresh());
    return () => {
      void un.then((f) => f());
    };
  }, [refresh]);

  const folderName = (id: string) => folders.find((f) => f.id === id)?.name ?? id;

  const approve = async (id: string) => {
    try {
      await ipc.approveFilingSuggestion(id);
      await refresh();
      await refreshLists();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const dismiss = async (id: string) => {
    try {
      await ipc.dismissFilingSuggestion(id);
      await refresh();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const undo = async (id: string) => {
    try {
      await ipc.undoFiling(id);
      await refresh();
      await refreshLists();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  return (
    <>
      <h2>Auto-filing</h2>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        After a note is closed or idle, the model proposes a folder and tags. Only notes still in To
        Be Filed that you have not placed yourself are ever moved. Every action is logged and
        undoable. Threshold and tag cap are in Advanced.
      </p>

      <h3>Pending suggestions</h3>
      {suggestions.length === 0 && (
        <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)' }}>Nothing waiting.</p>
      )}
      {suggestions.map((s) => (
        <div className="card" key={s.id}>
          <div className="card-row">
            <div className="grow">
              <div className="card-title">
                {s.kind === 'new_folder'
                  ? `New folder “${s.payload.name}”`
                  : `Move to “${s.payload.folder_name}”`}
              </div>
              <div className="card-sub">
                confidence {((s.payload.confidence ?? 0) * 100).toFixed(0)}%
                {s.payload.tags && s.payload.tags.length > 0
                  ? ` · tags: ${s.payload.tags.join(', ')}`
                  : ''}
              </div>
            </div>
            <button className="primary-btn" onClick={() => void approve(s.id)}>
              Approve
            </button>
            <button className="ghost-btn" onClick={() => void dismiss(s.id)}>
              Dismiss
            </button>
          </div>
        </div>
      ))}

      <h3>Filing log</h3>
      {log.length === 0 && (
        <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)' }}>No filing actions yet.</p>
      )}
      {log.slice(0, 30).map((entry) => (
        <div className="card" key={entry.id}>
          <div className="card-row">
            <div className="grow">
              <div className="card-sub">
                {folderName(entry.from_folder)} → {folderName(entry.to_folder)} ·{' '}
                {new Date(entry.at).toLocaleString()}
                {entry.undone ? ' · undone' : ''}
              </div>
            </div>
            {!entry.undone && (
              <button className="ghost-btn" onClick={() => void undo(entry.id)}>
                Undo
              </button>
            )}
          </div>
        </div>
      ))}
    </>
  );
}
