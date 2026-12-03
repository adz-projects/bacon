import { useCallback, useEffect, useState } from 'react';
import { ipc, onDbChanged } from '@/lib/ipc';
import type { Config, SortingLogEntry, SortingMetricsSummary } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import MigrationDialog from '@/components/notes/MigrationDialog';
import ReviewDrawer from '@/components/notes/ReviewDrawer';
import FolderRulesSection from './FolderRulesSection';

function formatWhen(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  });
}

export default function SortingLogPanel() {
  const refreshLists = useNotesStore((s) => s.refreshLists);
  const refreshCurrentTaxonomy = useNotesStore((s) => s.refreshCurrentTaxonomy);
  const warn = (e: unknown) => useToastStore.getState().show(String(e), 'warn');

  const [config, setConfig] = useState<Config | null>(null);
  const [metrics, setMetrics] = useState<SortingMetricsSummary | null>(null);
  const [entries, setEntries] = useState<SortingLogEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [busyUpkeep, setBusyUpkeep] = useState(false);
  const [busyUndoToday, setBusyUndoToday] = useState(false);
  const [migrationOpen, setMigrationOpen] = useState(false);
  const [reviewOpen, setReviewOpen] = useState(false);

  const load = useCallback(async () => {
    try {
      const [cfg, m, log] = await Promise.all([
        ipc.getConfig(),
        ipc.getSortingMetrics(),
        ipc.listSortingLog(100),
      ]);
      setConfig(cfg);
      setMetrics(m);
      setEntries(log);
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

  const toggleAutoSort = async (enabled: boolean) => {
    if (!config) return;
    try {
      const next = await ipc.patchConfig({
        filing: { ...config.filing, auto_sort: enabled },
      });
      setConfig(next);
    } catch (e) {
      warn(e);
    }
  };

  const runUpkeep = async () => {
    setBusyUpkeep(true);
    try {
      const res = await ipc.runSubjectUpkeep();
      useToastStore
        .getState()
        .show(
          `Upkeep finished: ${res.merges_applied} merged, ${res.splits_applied} split.`,
          'info'
        );
      await Promise.all([load(), refreshLists(), refreshCurrentTaxonomy()]);
    } catch (e) {
      warn(e);
    } finally {
      setBusyUpkeep(false);
    }
  };

  const undoEntry = async (id: string) => {
    try {
      await ipc.undoSortingEntry(id);
      await Promise.all([load(), refreshLists(), refreshCurrentTaxonomy()]);
    } catch (e) {
      warn(e);
    }
  };

  const undoToday = async () => {
    setBusyUndoToday(true);
    try {
      const n = await ipc.undoSortingToday();
      useToastStore
        .getState()
        .show(n === 0 ? 'Nothing from today to undo.' : `Undid ${n} actions from today.`, 'info');
      await Promise.all([load(), refreshLists(), refreshCurrentTaxonomy()]);
    } catch (e) {
      warn(e);
    } finally {
      setBusyUndoToday(false);
    }
  };

  const autoSortOn = config?.filing.auto_sort ?? true;

  return (
    <div className="sorting-log-panel">
      <h2>Sorting</h2>
      <p className="subtitle">
        Bacon assigns each note and source a Genre and up to 4 Subjects after you close or pause on
        it (50+ words). Vault notes are never read or sorted. Everything recorded below can be
        undone for 7 days (or the most recent action at any time).
      </p>

      <div className="card" style={{ marginBottom: '1rem' }}>
        <label className="field-row" style={{ gap: '0.6rem' }}>
          <input
            type="checkbox"
            checked={autoSortOn}
            onChange={(e) => void toggleAutoSort(e.target.checked)}
          />
          <span>Sort new and substantially edited notes automatically</span>
        </label>
        <div
          className="form-actions"
          style={{ marginTop: '0.75rem', justifyContent: 'flex-start' }}
        >
          <button type="button" className="primary-btn" onClick={() => setMigrationOpen(true)}>
            Sort existing library…
          </button>
          <button
            type="button"
            className="ghost-btn"
            disabled={busyUpkeep}
            onClick={() => void runUpkeep()}
          >
            {busyUpkeep ? 'Checking subjects…' : 'Run subject upkeep'}
          </button>
          {metrics && metrics.needs_look_count > 0 && (
            <button type="button" className="ghost-btn" onClick={() => setReviewOpen(true)}>
              Review items ({metrics.needs_look_count})
            </button>
          )}
        </div>
      </div>

      {metrics && (
        <div className="card" style={{ marginBottom: '1rem' }}>
          <h3 style={{ marginTop: 0, marginBottom: '0.5rem' }}>Sorting health</h3>
          <div className="sorting-health-grid">
            <div className="sorting-stat">
              <strong>{metrics.total_sorted}</strong>
              <span>Sorted items</span>
            </div>
            <div className="sorting-stat">
              <strong>{metrics.needs_look_count}</strong>
              <span>Needs a look</span>
            </div>
            <div className="sorting-stat">
              <strong>{metrics.total_subjects}</strong>
              <span>Subjects</span>
            </div>
            <div className="sorting-stat">
              <strong>{metrics.sorts_30d}</strong>
              <span>Sorts (30d)</span>
            </div>
            <div className="sorting-stat">
              <strong>{metrics.corrections_30d}</strong>
              <span>Your edits (30d)</span>
            </div>
            <div className="sorting-stat">
              <strong>
                {metrics.merges_applied} / {metrics.splits_applied}
              </strong>
              <span>Auto merges / splits</span>
            </div>
          </div>
        </div>
      )}

      <FolderRulesSection />

      <div className="card">
        <div
          className="card-row"
          style={{ justifyContent: 'space-between', marginBottom: '0.6rem' }}
        >
          <h3 style={{ margin: 0 }}>Recent sorting log</h3>
          <button
            type="button"
            className="ghost-btn"
            disabled={busyUndoToday || entries.every((e) => e.undone_at || !e.is_undoable)}
            onClick={() => void undoToday()}
          >
            {busyUndoToday ? 'Undoing…' : 'Undo today'}
          </button>
        </div>

        {loading && <p className="hint">Loading log…</p>}
        {!loading && entries.length === 0 && (
          <p className="hint">No automatic sorting or subject upkeep actions yet.</p>
        )}
        {!loading && entries.length > 0 && (
          <ul className="sorting-log-list">
            {entries.map((entry) => (
              <li key={entry.id} className="sorting-log-row">
                <div className="sorting-log-main">
                  <div className="sorting-log-summary">{entry.summary}</div>
                  <div className="hint" style={{ fontSize: '0.76rem' }}>
                    {formatWhen(entry.created_at)} · {entry.kind.replace(/_/g, ' ')}
                    {entry.undone_at ? ' · Undone' : ''}
                  </div>
                </div>
                {entry.undone_at ? (
                  <span className="badge">Undone</span>
                ) : (
                  entry.is_undoable && (
                    <button
                      type="button"
                      className="ghost-btn"
                      onClick={() => void undoEntry(entry.id)}
                    >
                      Undo
                    </button>
                  )
                )}
              </li>
            ))}
          </ul>
        )}
      </div>

      {migrationOpen && (
        <MigrationDialog
          onClose={() => {
            setMigrationOpen(false);
            void load();
          }}
          onOpenReview={() => setReviewOpen(true)}
        />
      )}
      {reviewOpen && (
        <ReviewDrawer
          onClose={() => {
            setReviewOpen(false);
            void load();
          }}
        />
      )}
    </div>
  );
}
