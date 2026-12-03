import { useCallback, useEffect, useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import { ipc } from '@/lib/ipc';
import type { ReviewBatchItem } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import GenrePickerDialog from './GenrePickerDialog';
import SubjectPickerDialog from './SubjectPickerDialog';

export default function ReviewDrawer({ onClose }: { onClose: () => void }) {
  const openNote = useNotesStore((s) => s.openNote);
  const openSource = useNotesStore((s) => s.openSource);
  const refreshLists = useNotesStore((s) => s.refreshLists);
  const refreshCurrentTaxonomy = useNotesStore((s) => s.refreshCurrentTaxonomy);
  const warn = (e: unknown) => useToastStore.getState().show(String(e), 'warn');

  const [items, setItems] = useState<ReviewBatchItem[]>([]);
  const [index, setIndex] = useState(0);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [genreOpen, setGenreOpen] = useState(false);
  const [subjectOpen, setSubjectOpen] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const list = await ipc.listReviewBatch(50);
      setItems(list);
      setIndex((i) => Math.min(i, Math.max(0, list.length - 1)));
    } catch (e) {
      warn(e);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const current = items[index] ?? null;

  const confirmCurrent = useCallback(async () => {
    if (!current || busy) return;
    setBusy(true);
    try {
      await ipc.confirmItemTaxonomy(current.item_kind, current.item_id, null);
      await Promise.all([load(), refreshLists(), refreshCurrentTaxonomy()]);
    } catch (e) {
      warn(e);
    } finally {
      setBusy(false);
    }
  }, [current, busy, load, refreshLists, refreshCurrentTaxonomy]);

  const resortCurrent = useCallback(async () => {
    if (!current || busy) return;
    setBusy(true);
    try {
      await ipc.resortItem(current.item_kind, current.item_id);
      await Promise.all([load(), refreshLists(), refreshCurrentTaxonomy()]);
    } catch (e) {
      warn(e);
    } finally {
      setBusy(false);
    }
  }, [current, busy, load, refreshLists, refreshCurrentTaxonomy]);

  useEffect(() => {
    if (genreOpen || subjectOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'j' || e.key === 'ArrowRight') {
        setIndex((i) => Math.min(items.length - 1, i + 1));
      } else if (e.key === 'k' || e.key === 'ArrowLeft') {
        setIndex((i) => Math.max(0, i - 1));
      } else if (e.key === 'Enter' && current) {
        e.preventDefault();
        void confirmCurrent();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [genreOpen, subjectOpen, items.length, current, confirmCurrent]);

  return (
    <Dialog title="Review items that need a look" onClose={onClose}>
      <div className="review-drawer">
        {loading && <p className="hint">Loading items…</p>}
        {!loading && items.length === 0 && (
          <div className="empty-state">
            All caught up — nothing currently needs a look.
            <div className="form-actions" style={{ marginTop: '0.75rem' }}>
              <button type="button" className="primary-btn" onClick={onClose}>
                Done
              </button>
            </div>
          </div>
        )}
        {!loading && current && (
          <>
            <div className="review-meta-row">
              <span>
                Item {index + 1} of {items.length} · In {current.folder_name}
              </span>
              {current.classification.needs_look_reason && (
                <span className="badge">
                  {current.classification.needs_look_reason === 'unsure_genre'
                    ? 'Low genre confidence'
                    : current.classification.needs_look_reason === 'no_subject'
                      ? 'No subjects yet'
                      : 'Genre & subject check'}
                </span>
              )}
            </div>
            <h3 style={{ margin: '0.35rem 0' }}>{current.title || 'Untitled'}</h3>
            {current.snippet && <p className="review-snippet">{current.snippet}</p>}

            <div className="review-chips">
              <button
                type="button"
                className="taxonomy-chip genre-chip"
                onClick={() => setGenreOpen(true)}
                title="Change genre"
              >
                {current.classification.genre_name} ({current.classification.schema_type}) ✎
              </button>
              {current.subjects.map((sub) => (
                <button
                  key={sub.subject_id}
                  type="button"
                  className={`taxonomy-chip subject-chip${sub.is_primary ? ' primary' : ''}`}
                  onClick={() => setSubjectOpen(true)}
                >
                  {sub.is_primary ? '★ ' : ''}
                  {sub.name}
                </button>
              ))}
              {current.subjects.length < 4 && (
                <button
                  type="button"
                  className="taxonomy-add-btn"
                  onClick={() => setSubjectOpen(true)}
                >
                  + Subject
                </button>
              )}
            </div>
            {current.classification.reason && (
              <p className="hint" style={{ fontSize: '0.8rem' }}>
                Why: {current.classification.reason}
              </p>
            )}

            <div className="form-actions" style={{ justifyContent: 'space-between' }}>
              <div style={{ display: 'flex', gap: '0.4rem' }}>
                <button
                  type="button"
                  className="ghost-btn"
                  disabled={index === 0}
                  onClick={() => setIndex((i) => Math.max(0, i - 1))}
                  title="Previous (k)"
                >
                  ← Prev
                </button>
                <button
                  type="button"
                  className="ghost-btn"
                  disabled={index >= items.length - 1}
                  onClick={() => setIndex((i) => Math.min(items.length - 1, i + 1))}
                  title="Next (j)"
                >
                  Next →
                </button>
                <button
                  type="button"
                  className="ghost-btn"
                  onClick={() => {
                    onClose();
                    if (current.item_kind === 'note') void openNote(current.item_id);
                    else void openSource(current.item_id);
                  }}
                >
                  Open
                </button>
              </div>
              <div style={{ display: 'flex', gap: '0.4rem' }}>
                <button
                  type="button"
                  className="ghost-btn"
                  disabled={busy}
                  onClick={() => void resortCurrent()}
                >
                  Re-sort
                </button>
                <button
                  type="button"
                  className="primary-btn"
                  disabled={busy}
                  onClick={() => void confirmCurrent()}
                  title="Confirm classification (Enter)"
                >
                  {busy ? 'Saving…' : 'Confirm'}
                </button>
              </div>
            </div>
          </>
        )}
      </div>

      {genreOpen && current && (
        <GenrePickerDialog
          currentGenreId={current.classification.genre_id}
          onPick={async (gid, st) => {
            await ipc.setItemGenre(current.item_kind, current.item_id, gid, st);
            await Promise.all([load(), refreshLists(), refreshCurrentTaxonomy()]);
          }}
          onClose={() => setGenreOpen(false)}
        />
      )}

      {subjectOpen && current && (
        <SubjectPickerDialog
          assignedIds={current.subjects.map((s) => s.subject_id)}
          onAdd={async (sid) => {
            await ipc.addItemSubject(current.item_kind, current.item_id, sid);
            await Promise.all([load(), refreshLists(), refreshCurrentTaxonomy()]);
          }}
          onRemove={async (sid) => {
            await ipc.removeItemSubject(current.item_kind, current.item_id, sid);
            await Promise.all([load(), refreshLists(), refreshCurrentTaxonomy()]);
          }}
          onClose={() => setSubjectOpen(false)}
        />
      )}
    </Dialog>
  );
}
