import { useEffect, useMemo, useRef, useState } from 'react';
import { diffLines } from 'diff';
import { ipc } from '@/lib/ipc';
import type { Version, VersionMeta } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import { useContextMenu } from '@/components/shared/ContextMenu';

const CAUSE_LABEL: Record<string, string> = {
  edit: 'Edited',
  suggestion: 'Before suggestion',
  tool: 'Before tool write',
  restore: 'Restore',
};

interface HistoryViewProps {
  onShowDiff?: (versionId: string) => void;
}

export default function HistoryView({ onShowDiff }: HistoryViewProps) {
  const note = useNotesStore((s) => s.currentNote);
  const setHistoryOpen = useNotesStore((s) => s.setHistoryOpen);
  const [versions, setVersions] = useState<VersionMeta[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [compareId, setCompareId] = useState<string>('current');
  const [selected, setSelected] = useState<Version | null>(null);
  const [compare, setCompare] = useState<Version | null>(null);
  const [restoring, setRestoring] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const noteId = note?.id;

  // Right-click on a version: compare it with the note, or restore it.
  const listRef = useRef<HTMLUListElement>(null);
  useContextMenu(listRef, (ctx) => {
    const id = ctx.target.closest<HTMLElement>('[data-version-id]')?.dataset.versionId;
    if (!id) return null;
    setSelectedId(id);
    return {
      groups: [
        [
          ...(onShowDiff
            ? [{ kind: 'item' as const, label: 'Show diff', run: () => onShowDiff(id) }]
            : []),
          { kind: 'item', label: 'Restore this version…', run: () => setRestoring(true) },
        ],
      ],
      clipboard: false,
      selectAll: false,
    };
  });

  useEffect(() => {
    if (!noteId) return;
    void ipc.listVersions(noteId).then((list) => {
      setVersions(list);
      setSelectedId(list[0]?.id ?? null);
    });
  }, [noteId]);

  useEffect(() => {
    if (!selectedId) {
      setSelected(null);
      return;
    }
    void ipc
      .getVersion(selectedId)
      .then(setSelected)
      .catch(() => setSelected(null));
  }, [selectedId]);

  useEffect(() => {
    if (compareId === 'current') {
      setCompare(null);
      return;
    }
    void ipc
      .getVersion(compareId)
      .then(setCompare)
      .catch(() => setCompare(null));
  }, [compareId]);

  const diff = useMemo(() => {
    if (!note || !selected) return [];
    if (compareId === 'current') return diffLines(selected.body_md, note.body_md);
    if (!compare) return [];
    return diffLines(compare.body_md, selected.body_md);
  }, [note, selected, compare, compareId]);

  if (!note) return null;

  const restore = async () => {
    if (!selected) return;
    try {
      // Unsaved typing is part of "the current state" the restore preserves.
      await useNotesStore.getState().flushEditor();
      await ipc.restoreVersion(note.id, selected.id);
      const fresh = await ipc.getNote(note.id);
      useNotesStore.setState({ currentNote: fresh, dirty: false });
      const list = await ipc.listVersions(note.id);
      setVersions(list);
      setSelectedId(list[0]?.id ?? null);
      setRestoring(false);
    } catch (e) {
      setError(String(e));
      setRestoring(false);
    }
  };

  return (
    <div className="history-panel">
      <div className="history-header">
        <span style={{ flex: 1 }}>Version history</span>
        {selected && onShowDiff && (
          <button
            className="ghost-btn"
            onClick={() => onShowDiff(selected.id)}
            title="Compare the current note to this version in the note page"
          >
            Show in diff mode
          </button>
        )}
        {selected && (
          <button className="ghost-btn" onClick={() => setRestoring(true)}>
            Restore this version
          </button>
        )}
        <button
          className="icon-btn"
          aria-label="Close history"
          onClick={() => setHistoryOpen(false)}
        >
          ✕
        </button>
      </div>
      {error && (
        <p className="form-error" style={{ padding: '0 1rem' }}>
          {error}
        </p>
      )}
      <div className="history-body">
        <ul className="history-list" ref={listRef}>
          {versions.length === 0 && (
            <li style={{ padding: '0.6rem', fontSize: '0.8rem', color: 'var(--text-muted)' }}>
              No versions yet. Versions are saved when a note is closed or idle.
            </li>
          )}
          {versions.map((v) => (
            <li key={v.id}>
              <button
                className={v.id === selectedId ? 'selected' : ''}
                data-version-id={v.id}
                onClick={() => setSelectedId(v.id)}
              >
                <span>{new Date(v.created_at).toLocaleString()}</span>
                <span className="cause">{CAUSE_LABEL[v.cause] ?? v.cause}</span>
              </button>
            </li>
          ))}
        </ul>
        <div style={{ flex: 1, display: 'flex', flexDirection: 'column', minWidth: 0 }}>
          <div className="field-row" style={{ padding: '0.4rem 0.75rem', fontSize: '0.8rem' }}>
            <label htmlFor="compare-select">Compare against</label>
            <select
              id="compare-select"
              value={compareId}
              onChange={(e) => setCompareId(e.target.value)}
            >
              <option value="current">Current note</option>
              {versions.map((v) => (
                <option key={v.id} value={v.id}>
                  {new Date(v.created_at).toLocaleString()}
                </option>
              ))}
            </select>
          </div>
          <div className="history-diff" aria-label="Version diff">
            {diff.map((part, i) => (
              <span
                key={i}
                className={part.added ? 'diff-add' : part.removed ? 'diff-del' : undefined}
              >
                {part.value}
              </span>
            ))}
          </div>
        </div>
      </div>
      {restoring && selected && (
        <ConfirmDialog
          title="Restore this version?"
          message="The current note is saved as a version first, so this restore can itself be undone."
          confirmLabel="Restore"
          onConfirm={() => void restore()}
          onClose={() => setRestoring(false)}
        />
      )}
    </div>
  );
}
