import { useEffect, useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import { ipc, onMigrationProgress } from '@/lib/ipc';
import type { MigrationPreview, MigrationProgressEvent, MigrationSummary } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';

interface MigrationDialogProps {
  onClose: () => void;
  onOpenReview?: () => void;
}

export default function MigrationDialog({ onClose, onOpenReview }: MigrationDialogProps) {
  const refreshLists = useNotesStore((s) => s.refreshLists);
  const refreshCurrentTaxonomy = useNotesStore((s) => s.refreshCurrentTaxonomy);
  const warn = (e: unknown) => useToastStore.getState().show(String(e), 'warn');

  const [stage, setStage] = useState<'preview' | 'running' | 'done'>('preview');
  const [preview, setPreview] = useState<MigrationPreview | null>(null);
  const [loadingPreview, setLoadingPreview] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const [convertTags, setConvertTags] = useState(true);
  const [approvedMerges, setApprovedMerges] = useState<Set<string>>(new Set());
  const [useFolderHints, setUseFolderHints] = useState(false);
  const [runAiSort, setRunAiSort] = useState(true);

  const [progress, setProgress] = useState<MigrationProgressEvent | null>(null);
  const [summary, setSummary] = useState<MigrationSummary | null>(null);
  const [undoing, setUndoing] = useState(false);

  useEffect(() => {
    void ipc
      .migrationPreview()
      .then((p) => {
        setPreview(p);
        setApprovedMerges(new Set(p.duplicate_tag_merges.map((m) => m.from_tag_id)));
      })
      .catch((e) => setError(String(e)))
      .finally(() => setLoadingPreview(false));
  }, []);

  useEffect(() => {
    if (stage !== 'running') return;
    let active = true;
    const unlistenPromise = onMigrationProgress((evt) => {
      if (active) setProgress(evt);
    });
    return () => {
      active = false;
      void unlistenPromise.then((u) => u());
    };
  }, [stage]);

  const start = async () => {
    if (!preview) return;
    setError(null);
    setStage('running');
    try {
      const merges: [string, string][] = preview.duplicate_tag_merges
        .filter((m) => approvedMerges.has(m.from_tag_id))
        .map((m) => [m.from_tag_id, m.into_tag_id]);
      const res = await ipc.startLibraryMigration({
        convert_tags: convertTags,
        approved_tag_merges: merges,
        use_folder_hints: useFolderHints,
        run_ai_sort: runAiSort,
      });
      setSummary(res);
      setStage('done');
      await Promise.all([refreshLists(), refreshCurrentTaxonomy()]);
    } catch (e) {
      setError(String(e));
      setStage('preview');
    }
  };

  const undoMigration = async () => {
    if (!summary) return;
    setUndoing(true);
    try {
      await ipc.undoSortingBatch(summary.batch_id);
      await Promise.all([refreshLists(), refreshCurrentTaxonomy()]);
      useToastStore.getState().show('Migration reverted.', 'info');
      onClose();
    } catch (e) {
      warn(e);
    } finally {
      setUndoing(false);
    }
  };

  const toggleMerge = (fromId: string) => {
    setApprovedMerges((prev) => {
      const next = new Set(prev);
      if (next.has(fromId)) next.delete(fromId);
      else next.add(fromId);
      return next;
    });
  };

  return (
    <Dialog title="Sort existing library" onClose={onClose}>
      {stage === 'preview' && (
        <div className="migration-dialog">
          {loadingPreview && <p className="hint">Scanning library…</p>}
          {error && <p className="form-error">{error}</p>}
          {preview && (
            <>
              <p className="hint">
                Found{' '}
                <strong>
                  {preview.unclassified_notes} notes and {preview.unclassified_sources} sources
                </strong>{' '}
                without Genres &amp; Subjects ({preview.total_unclassified_eligible} are 50+ words).
                Vault notes are never read or touched.
              </p>

              {preview.legacy_tags.length > 0 && (
                <label className="migration-check">
                  <input
                    type="checkbox"
                    checked={convertTags}
                    onChange={(e) => setConvertTags(e.target.checked)}
                  />
                  <span>
                    Convert <strong>{preview.legacy_tags.length} existing tags</strong> into
                    subjects (existing tags stay intact)
                    {preview.author_context_tag && (
                      <span className="hint" style={{ display: 'block' }}>
                        Style Calibration tag “{preview.author_context_tag}” is excluded and kept
                        for writing style samples.
                      </span>
                    )}
                  </span>
                </label>
              )}

              {convertTags && preview.duplicate_tag_merges.length > 0 && (
                <div className="migration-subsection">
                  <p className="hint">Near-duplicate tags to fold as aliases:</p>
                  {preview.duplicate_tag_merges.map((m) => (
                    <label key={m.from_tag_id} className="migration-check">
                      <input
                        type="checkbox"
                        checked={approvedMerges.has(m.from_tag_id)}
                        onChange={() => toggleMerge(m.from_tag_id)}
                      />
                      <span>
                        “{m.from_name}” → “{m.into_name}”
                      </span>
                    </label>
                  ))}
                </div>
              )}

              {preview.folder_hints.length > 0 && (
                <label className="migration-check">
                  <input
                    type="checkbox"
                    checked={useFolderHints}
                    onChange={(e) => setUseFolderHints(e.target.checked)}
                  />
                  <span>
                    Use folder names as Genre hints ({preview.folder_hints.length} folders match
                    genres)
                  </span>
                </label>
              )}

              <label className="migration-check">
                <input
                  type="checkbox"
                  checked={runAiSort}
                  onChange={(e) => setRunAiSort(e.target.checked)}
                />
                <span>
                  Run AI sorting over {preview.total_unclassified_eligible} eligible items (50+
                  words)
                </span>
              </label>

              <div className="form-actions" style={{ marginTop: '1rem' }}>
                <button type="button" className="ghost-btn" onClick={onClose}>
                  Cancel
                </button>
                <button type="button" className="primary-btn" onClick={() => void start()}>
                  Start sorting
                </button>
              </div>
            </>
          )}
        </div>
      )}

      {stage === 'running' && (
        <div className="migration-dialog">
          <p className="hint">{progress?.message ?? 'Sorting your library…'}</p>
          {progress && progress.total > 0 && (
            <progress
              value={progress.done}
              max={progress.total}
              style={{ width: '100%', marginBottom: '0.75rem' }}
            />
          )}
          <div className="form-actions">
            <button
              type="button"
              className="ghost-btn"
              onClick={() => void ipc.cancelLibraryMigration()}
            >
              Stop
            </button>
          </div>
        </div>
      )}

      {stage === 'done' && summary && (
        <div className="migration-dialog">
          <p>
            {summary.cancelled ? 'Migration paused cleanly.' : 'Library migration complete.'}{' '}
            Converted <strong>{summary.tags_converted}</strong> tags, applied{' '}
            <strong>{summary.folder_hints_applied}</strong> folder hints, and sorted{' '}
            <strong>{summary.items_sorted}</strong> items.
          </p>
          {summary.needs_look > 0 && (
            <p className="hint">{summary.needs_look} items could use a quick look.</p>
          )}
          <div className="form-actions" style={{ marginTop: '1rem' }}>
            <button
              type="button"
              className="ghost-btn"
              disabled={undoing}
              onClick={() => void undoMigration()}
            >
              {undoing ? 'Undoing…' : 'Undo all changes'}
            </button>
            {summary.needs_look > 0 && onOpenReview && (
              <button
                type="button"
                className="ghost-btn"
                onClick={() => {
                  onClose();
                  onOpenReview();
                }}
              >
                Review items ({summary.needs_look})
              </button>
            )}
            <button type="button" className="primary-btn" onClick={onClose}>
              Done
            </button>
          </div>
        </div>
      )}
    </Dialog>
  );
}
