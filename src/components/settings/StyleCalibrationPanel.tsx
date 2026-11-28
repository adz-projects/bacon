import { useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { NoteSummary } from '@/lib/types';
import { useConfigStore } from '@/stores/configStore';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useConfigDraft } from './useConfigDraft';

/** Style calibration: the tag that marks the notes calibrating the writing
    partner, Critique and Comments to the author (`author_context.rs`), and
    the notes it marks now. */
export default function StyleCalibrationPanel() {
  const { draft, set, save, saving, error } = useConfigDraft();
  const savedTag = useConfigStore((s) => s.config?.author_context_tag ?? '');
  const [notes, setNotes] = useState<NoteSummary[]>([]);

  useEffect(() => {
    let live = true;
    void ipc
      .listAuthorContextNotes()
      .then((list) => {
        if (live) setNotes(list);
      })
      .catch(() => {
        if (live) setNotes([]);
      });
    return () => {
      live = false;
    };
  }, [savedTag]);

  if (!draft) return null;

  const openNote = (id: string) => {
    void useNotesStore
      .getState()
      .openNote(id)
      .then(() => useRouteStore.getState().goto('notes'));
  };

  return (
    <>
      <h2>Style Calibration</h2>
      <p className="hint" style={{ maxWidth: '640px' }}>
        Notes tagged with this name calibrate the Writing partner, Critique and Comments to you.
        Reflections on your priorities are followed directly; writing samples are read strictly for
        style and intellectual or ideological orientation, never copied for topic content. Leave the
        tag blank to switch calibration off.
      </p>
      <div className="field">
        <label htmlFor="author-context-tag">Calibration tag</label>
        <input
          id="author-context-tag"
          type="text"
          value={draft.author_context_tag}
          placeholder="author-context"
          onChange={(e) => set('author_context_tag', e.target.value)}
          style={{ maxWidth: '18rem' }}
        />
      </div>
      {savedTag.trim() !== '' && (
        <div className="field" style={{ marginTop: '0.5rem' }}>
          <span className="hint">
            {notes.length === 0
              ? `No notes are tagged #${savedTag.trim()} yet. Tag a note from its header Tags button.`
              : `Notes calibrating the assistant (${notes.length}):`}
          </span>
          {notes.length > 0 && (
            <div className="author-context-list">
              {notes.map((n) => (
                <button
                  key={n.id}
                  type="button"
                  className="ghost-btn"
                  onClick={() => openNote(n.id)}
                >
                  {n.title || 'Untitled'}
                </button>
              ))}
            </div>
          )}
        </div>
      )}
      {error && <p className="form-error">{error}</p>}
      <div className="form-actions">
        <button className="primary-btn" onClick={() => void save()} disabled={saving}>
          {saving ? 'Saving…' : 'Save'}
        </button>
      </div>
    </>
  );
}
