import { useCallback, useEffect, useState } from 'react';
import { ipc, onDbChanged } from '@/lib/ipc';
import type { FolderRule, GenreInfo, SubjectSummary } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

function describeFilter(rule: FolderRule, genres: GenreInfo[], subjects: SubjectSummary[]): string {
  const parts: string[] = [];
  if (rule.filter.genre_id) {
    const g = genres.find((x) => x.id === rule.filter.genre_id);
    parts.push(`Genre: ${g?.name ?? rule.filter.genre_id}`);
  }
  if (rule.filter.schema_type) {
    parts.push(`Type: ${rule.filter.schema_type}`);
  }
  if (rule.filter.subject_ids.length > 0) {
    const names = rule.filter.subject_ids.map(
      (id) => subjects.find((s) => s.id === id)?.name ?? id
    );
    parts.push(`Subjects: ${names.join(', ')}`);
  }
  return parts.join(' · ') || 'Custom criteria';
}

export default function FolderRulesSection() {
  const genres = useNotesStore((s) => s.genres);
  const subjects = useNotesStore((s) => s.subjects);
  const warn = (e: unknown) => useToastStore.getState().show(String(e), 'warn');

  const [rules, setRules] = useState<FolderRule[]>([]);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    try {
      const list = await ipc.listFolderRules();
      setRules(list);
    } catch (e) {
      warn(e);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
    let unlisten: (() => void) | undefined;
    void onDbChanged(() => void load()).then((u) => {
      unlisten = u;
    });
    return () => unlisten?.();
  }, [load]);

  const toggle = async (rule: FolderRule) => {
    try {
      await ipc.toggleFolderRule(rule.id, !rule.enabled);
      await load();
    } catch (e) {
      warn(e);
    }
  };

  const remove = async (id: string) => {
    try {
      await ipc.deleteFolderRule(id);
      await load();
    } catch (e) {
      warn(e);
    }
  };

  return (
    <div className="card" style={{ marginBottom: '1rem' }}>
      <h3 style={{ marginTop: 0, marginBottom: '0.35rem' }}>Opt-in folder rules</h3>
      <p className="hint" style={{ marginTop: 0 }}>
        Bacon never creates folder rules automatically. Rules you opt into when gathering items in
        Ask run after sorting and can always be paused, deleted, or undone. Vault notes are never
        touched.
      </p>

      {loading && <p className="hint">Loading rules…</p>}
      {!loading && rules.length === 0 && (
        <p className="hint">
          No folder rules yet. Use “Gather…” in Ask when organizing notes into a folder to create
          one if you want it kept up to date.
        </p>
      )}
      {!loading && rules.length > 0 && (
        <ul className="sorting-log-list">
          {rules.map((r) => (
            <li key={r.id} className="sorting-log-row">
              <label className="field-row" style={{ gap: '0.5rem', flex: 1, minWidth: 0 }}>
                <input type="checkbox" checked={r.enabled} onChange={() => void toggle(r)} />
                <div className="sorting-log-main">
                  <div className="sorting-log-summary">
                    {r.name} → <strong>{r.folder_name}</strong>
                  </div>
                  <div className="hint" style={{ fontSize: '0.76rem' }}>
                    {describeFilter(r, genres, subjects)}
                  </div>
                </div>
              </label>
              <button type="button" className="ghost-btn" onClick={() => void remove(r.id)}>
                Delete
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
