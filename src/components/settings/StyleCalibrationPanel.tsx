import { useEffect, useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { Note, NoteSummary } from '@/lib/types';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import { useConfigStore } from '@/stores/configStore';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';
import { useConfigDraft } from './useConfigDraft';

/** Style calibration: the tag that marks the notes calibrating the writing
    partner, Critique and Comments to the author (`author_context.rs`), the
    notes it marks now, and the style sheet a model distils from them
    (`commands/style.rs`) - a note the user owns and can edit. */
export default function StyleCalibrationPanel() {
  const { draft, set, save, saving, error } = useConfigDraft();
  const savedTag = useConfigStore((s) => s.config?.author_context_tag ?? '');
  const [notes, setNotes] = useState<NoteSummary[]>([]);
  const [notesOpen, setNotesOpen] = useState(false);
  const sheetId = useConfigStore((s) => s.config?.style_sheet_note_id ?? null);
  const [sheet, setSheet] = useState<Note | null>(null);
  const [building, setBuilding] = useState(false);
  const [buildError, setBuildError] = useState<string | null>(null);
  const [confirmRebuild, setConfirmRebuild] = useState(false);
  // Edits (accepted, edited, rejected suggestions) recorded since the last
  // build: what a Rebuild would fold in.
  const [newEdits, setNewEdits] = useState(0);
  const builtAt = useConfigStore((s) => s.config?.style_sheet_built_at ?? null);
  useEffect(() => {
    let live = true;
    void ipc
      .styleEvidenceStatus()
      .then((n) => live && setNewEdits(n))
      .catch(() => live && setNewEdits(0));
    return () => {
      live = false;
    };
  }, [builtAt, sheetId, building]);
  const canBuild = !building && savedTag.trim() !== '' && (notes.length > 0 || newEdits > 0);

  // The style sheet note, if it still exists.
  useEffect(() => {
    let live = true;
    if (!sheetId) {
      setSheet(null);
      return;
    }
    void ipc
      .getNote(sheetId)
      .then((n) => live && setSheet(n))
      .catch(() => live && setSheet(null));
    return () => {
      live = false;
    };
  }, [sheetId, building]);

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

  const build = async () => {
    setConfirmRebuild(false);
    setBuilding(true);
    setBuildError(null);
    try {
      const made = await ipc.buildStyleSheet();
      setSheet(made);
      if (useNotesStore.getState().currentNote?.id === made.id) {
        useNotesStore.setState({ currentNote: made, dirty: false });
      }
      void useNotesStore.getState().refreshLists();
      useToastStore
        .getState()
        .show(
          sheet
            ? 'Rebuilt your style sheet. The text before is in its History.'
            : 'Built your style sheet.',
          'info',
          { label: 'Open', run: () => openNote(made.id) }
        );
    } catch (e) {
      setBuildError(String(e));
    } finally {
      setBuilding(false);
    }
  };

  const stopUsing = async () => {
    try {
      await ipc.patchConfig({ style_sheet_note_id: null });
    } catch (e) {
      useToastStore.getState().show(String(e), 'warn');
    }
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
          {notes.length === 0 ? (
            <span className="hint">
              No notes are tagged #{savedTag.trim()} yet. Tag a note from its header Tags button.
            </span>
          ) : (
            // Folded by default: the list can be long.
            <button
              type="button"
              className="disclosure-toggle"
              aria-expanded={notesOpen}
              aria-controls="calibration-notes"
              onClick={() => setNotesOpen((v) => !v)}
            >
              {notesOpen ? '▾' : '▸'} Notes calibrating the assistant ({notes.length})
            </button>
          )}
          {notes.length > 0 && notesOpen && (
            <div className="author-context-list" id="calibration-notes">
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

      <h3>Style sheet</h3>
      <p className="hint" style={{ maxWidth: '640px' }}>
        A short guide to how you write and how you want to be edited, distilled from the notes above
        and from how you answer the assistant&apos;s proposed edits (what you accept, change or
        reject). It is an ordinary note: correct anything it gets wrong and your edits are what the
        assistant follows; a rebuild keeps your corrections. With a style sheet, comments and the
        partner read it every turn and read the notes themselves only when writing or critiquing.
      </p>
      {newEdits > 0 && (
        <p className="hint" role="status">
          {newEdits} edit{newEdits === 1 ? '' : 's'} recorded{' '}
          {sheet ? 'since your style sheet was built — Rebuild to fold them in.' : 'so far.'}
        </p>
      )}
      {sheet ? (
        <div className="form-actions">
          <button type="button" className="ghost-btn" onClick={() => openNote(sheet.id)}>
            Open “{sheet.title || 'Style sheet'}”
          </button>
          <button
            type="button"
            className="ghost-btn"
            disabled={!canBuild}
            onClick={() => setConfirmRebuild(true)}
          >
            {building ? 'Rebuilding…' : 'Rebuild'}
          </button>
          <button
            type="button"
            className="ghost-btn"
            disabled={building}
            onClick={() => void stopUsing()}
            title="The note is kept; the assistant goes back to reading the tagged notes"
          >
            Stop using it
          </button>
        </div>
      ) : (
        <div className="form-actions">
          <button
            type="button"
            className="primary-btn"
            disabled={!canBuild}
            onClick={() => void build()}
          >
            {building ? 'Reading your notes…' : 'Build my style sheet'}
          </button>
          {notes.length === 0 && newEdits === 0 && (
            <span className="hint">Tag at least one note first.</span>
          )}
        </div>
      )}
      {buildError && <p className="form-error">{buildError}</p>}
      {confirmRebuild && sheet && (
        <ConfirmDialog
          title="Rebuild your style sheet?"
          message="The model writes it again from your tagged notes and the edits recorded since, keeping the corrections you made to it unless your notes or edits clearly contradict them. The current text is kept in the note's History."
          confirmLabel="Rebuild"
          onConfirm={() => void build()}
          onClose={() => setConfirmRebuild(false)}
        />
      )}
    </>
  );
}
