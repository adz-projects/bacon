import { useCallback, useEffect, useState } from 'react';
import { ipc, onFilingChanged } from '@/lib/ipc';
import type { FilingDecision } from '@/lib/types';
import { useConfigStore } from '@/stores/configStore';
import { useNotesStore, TO_BE_FILED } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';

const SOURCE_LABEL: Record<FilingDecision['source'], string> = {
  decision_model: 'decision model',
  provider: 'provider model',
};

function percent(p: number): string {
  return `${Math.round(p * 100)}%`;
}

/** What Bacon did with each new note, and the means to change a wrong call. */
export default function FilingPanel() {
  const [decisions, setDecisions] = useState<FilingDecision[]>([]);
  const folders = useNotesStore((s) => s.folders);
  const refreshLists = useNotesStore((s) => s.refreshLists);
  const openNote = useNotesStore((s) => s.openNote);
  const goto = useRouteStore((s) => s.goto);
  const decisionModel = useConfigStore((s) => s.config?.decision_model);

  const refresh = useCallback(async () => {
    try {
      setDecisions(await ipc.listFilingDecisions(100));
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

  const run = async (action: () => Promise<unknown>) => {
    try {
      await action();
      await refresh();
      await refreshLists();
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  const usingDecisionModel = !!decisionModel?.enabled && !!decisionModel.url.trim();

  return (
    <>
      <h2>Auto-filing</h2>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        New notes are filed on their own after you close them or stop typing. Nothing is ever asked:
        the most likely folder is used, or the note stays in To Be Filed when none is a good enough
        match. Only notes still in To Be Filed that you have not placed yourself are moved. Every
        decision is listed below, and you can change any of them. The confidence threshold and tag
        cap are in Advanced.
      </p>
      <p style={{ fontSize: '0.85rem' }}>
        Deciding with:{' '}
        <strong>{usingDecisionModel ? 'the decision model' : 'your provider model'}</strong>
        {usingDecisionModel
          ? ' (falling back to the provider model if it cannot be reached).'
          : '. A decision model can be set up under Helper models.'}
      </p>

      <h3>Decisions</h3>
      {decisions.length === 0 && (
        <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)' }}>
          No notes have been filed yet.
        </p>
      )}
      {decisions.map((d) => {
        const moved = d.current_folder_id !== (d.corrected_to ?? d.folder_id ?? TO_BE_FILED);
        const runnersUp = d.alternatives.filter((a) => a.folder_id !== d.folder_id).slice(0, 2);
        return (
          <div className="card" key={d.id}>
            <div className="card-row">
              <div className="grow">
                <button
                  className="card-title"
                  style={{ textAlign: 'left', padding: 0 }}
                  onClick={() => {
                    void openNote(d.note_id).then(() => goto('notes'));
                  }}
                  title="Open this note"
                >
                  {d.note_title || 'Untitled'}
                </button>
                <div className="card-sub">
                  {d.folder_name ? (
                    <>
                      Filed in <strong>{d.folder_name}</strong>
                    </>
                  ) : (
                    'Left in To Be Filed — no folder was confident enough'
                  )}
                  {' · '}
                  {percent(d.confidence)} · {SOURCE_LABEL[d.source]} ·{' '}
                  {new Date(d.at).toLocaleString()}
                </div>
                {runnersUp.length > 0 && (
                  <div className="card-sub">
                    Next best:{' '}
                    {runnersUp.map((a) => `${a.folder_name} ${percent(a.score)}`).join(', ')}
                  </div>
                )}
                {d.corrected_name && (
                  <div className="card-sub">You moved it to {d.corrected_name}.</div>
                )}
                {!d.corrected_name && moved && (
                  <div className="card-sub">Now in {d.current_folder_name}.</div>
                )}
              </div>
              <label className="sr-only" htmlFor={`move-${d.id}`}>
                Move “{d.note_title || 'Untitled'}” to a different folder
              </label>
              <select
                id={`move-${d.id}`}
                value=""
                onChange={(e) => {
                  const folderId = e.target.value;
                  if (folderId) void run(() => ipc.correctFilingDecision(d.id, folderId));
                }}
              >
                <option value="">Change folder…</option>
                {folders
                  .filter((f) => f.id !== d.current_folder_id)
                  .map((f) => (
                    <option key={f.id} value={f.id}>
                      {f.name}
                    </option>
                  ))}
              </select>
              {d.undoable_entry_id && (
                <button
                  className="ghost-btn"
                  onClick={() => void run(() => ipc.undoFiling(d.undoable_entry_id!))}
                  title="Put the note back in To Be Filed"
                >
                  Undo
                </button>
              )}
              {d.current_folder_id === TO_BE_FILED && (
                <button
                  className="ghost-btn"
                  onClick={() => void run(() => ipc.refileNote(d.note_id))}
                  title="Decide again about this note"
                >
                  Try again
                </button>
              )}
            </div>
          </div>
        );
      })}
    </>
  );
}
