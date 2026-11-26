import { useEffect, useMemo, useRef, useState } from 'react';
import { diffLines } from 'diff';
import { ipc } from '@/lib/ipc';
import type { Version, VersionMeta } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import ConfirmDialog from '@/components/shared/ConfirmDialog';
import Dialog from '@/components/shared/Dialog';
import { useContextMenu } from '@/components/shared/ContextMenu';

const CAUSE_LABEL: Record<string, string> = {
  edit: 'Edited',
  suggestion: 'Before suggestion',
  tool: 'Before tool write',
  restore: 'Restore',
  milestone: 'Milestone',
};

interface HistoryViewProps {
  onShowDiff?: (versionId: string) => void;
}

/** What the name dialog is for: a new milestone (versionId null) or naming
    an existing version. */
interface Naming {
  versionId: string | null;
  label: string;
}

export default function HistoryView({ onShowDiff }: HistoryViewProps) {
  const note = useNotesStore((s) => s.currentNote);
  const setHistoryOpen = useNotesStore((s) => s.setHistoryOpen);
  const [versions, setVersions] = useState<VersionMeta[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [compareId, setCompareId] = useState<string>('current');
  const [selected, setSelected] = useState<Version | null>(null);
  const [compare, setCompare] = useState<Version | null>(null);
  const [restoringId, setRestoringId] = useState<string | null>(null);
  const [naming, setNaming] = useState<Naming | null>(null);
  const [nameDraft, setNameDraft] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const noteId = note?.id;

  const refresh = async (keepSelection = true) => {
    if (!noteId) return;
    const list = await ipc.listVersions(noteId);
    setVersions(list);
    setSelectedId((cur) =>
      keepSelection && cur && list.some((v) => v.id === cur) ? cur : (list[0]?.id ?? null)
    );
  };

  // Right-click on a version: compare, restore, name or pin it.
  const listRef = useRef<HTMLUListElement>(null);
  useContextMenu(listRef, (ctx) => {
    const id = ctx.target.closest<HTMLElement>('[data-version-id]')?.dataset.versionId;
    if (!id) return null;
    setSelectedId(id);
    const v = versions.find((x) => x.id === id);
    return {
      groups: [
        [
          ...(onShowDiff
            ? [{ kind: 'item' as const, label: 'Show diff', run: () => onShowDiff(id) }]
            : []),
          { kind: 'item', label: 'Restore this version…', run: () => setRestoringId(id) },
          {
            kind: 'item',
            label: v?.label ? 'Rename…' : 'Name…',
            run: () => {
              setNameDraft(v?.label ?? '');
              setNaming({ versionId: id, label: v?.label ?? '' });
            },
          },
          {
            kind: 'item',
            label: v?.pinned ? 'Unpin' : 'Pin (never thin)',
            run: () => {
              void ipc
                .pinVersion(id, !v?.pinned)
                .then(() => refresh())
                .catch((e) => setError(String(e)));
            },
          },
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
    if (!restoringId) return;
    try {
      // Unsaved typing is part of "the current state" the restore preserves.
      await useNotesStore.getState().flushEditor();
      await ipc.restoreVersion(note.id, restoringId);
      const fresh = await ipc.getNote(note.id);
      useNotesStore.setState({ currentNote: fresh, dirty: false });
      await refresh(false);
      setRestoringId(null);
    } catch (e) {
      setError(String(e));
      setRestoringId(null);
    }
  };

  const selectedMeta = selected ? (versions.find((v) => v.id === selected.id) ?? selected) : null;
  const canSaveName = naming ? Boolean(naming.versionId || nameDraft.trim()) : false;

  const saveName = async () => {
    if (!naming) return;
    setBusy(true);
    setError(null);
    try {
      if (naming.versionId) {
        await ipc.labelVersion(naming.versionId, nameDraft.trim() || null);
      } else {
        // Unsaved typing belongs in the milestone.
        await useNotesStore.getState().flushEditor();
        const meta = await ipc.saveMilestone(note.id, nameDraft);
        await refresh();
        setSelectedId(meta.id);
      }
      if (naming.versionId) await refresh();
      setNaming(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const versionName = (v: VersionMeta) =>
    `${v.label ? `${v.label} — ` : ''}${new Date(v.created_at).toLocaleString()}`;

  return (
    <div className="history-panel">
      <div className="history-header">
        <span style={{ flex: 1 }}>Version history</span>
        <button
          className="ghost-btn"
          onClick={() => {
            setNameDraft('');
            setNaming({ versionId: null, label: '' });
          }}
          title="Save the current note as a named, pinned version"
        >
          Save milestone…
        </button>
        {selectedMeta && (
          <>
            <button
              className="ghost-btn"
              onClick={() => {
                setNameDraft(selectedMeta.label ?? '');
                setNaming({ versionId: selectedMeta.id, label: selectedMeta.label ?? '' });
              }}
            >
              {selectedMeta.label ? 'Rename…' : 'Name…'}
            </button>
            <button
              className="ghost-btn"
              aria-pressed={selectedMeta.pinned}
              onClick={() => {
                void ipc
                  .pinVersion(selectedMeta.id, !selectedMeta.pinned)
                  .then(() => refresh())
                  .catch((e) => setError(String(e)));
              }}
            >
              {selectedMeta.pinned ? 'Unpin' : 'Pin'}
            </button>
          </>
        )}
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
          <button className="ghost-btn" onClick={() => setRestoringId(selected.id)}>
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
                <span className="version-top">
                  <span>{new Date(v.created_at).toLocaleString()}</span>
                  {v.pinned && (
                    <span
                      className="version-pin"
                      title="Pinned — never thinned"
                      aria-label="Pinned"
                    >
                      📌
                    </span>
                  )}
                </span>
                {v.label && <span className="version-label">{v.label}</span>}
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
                  {versionName(v)}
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
      {restoringId && (
        <ConfirmDialog
          title="Restore this version?"
          message="The current note is saved as a version first, so this restore can itself be undone."
          confirmLabel="Restore"
          onConfirm={() => void restore()}
          onClose={() => setRestoringId(null)}
        />
      )}
      {naming && (
        <Dialog
          title={naming.versionId ? 'Name this version' : 'Save a milestone'}
          onClose={() => setNaming(null)}
        >
          <p className="hint" style={{ marginTop: 0 }}>
            {naming.versionId
              ? 'A named version is a milestone: it is never thinned. Leave the name empty to clear it.'
              : 'The current note is saved as a named, pinned version. It is never thinned.'}
          </p>
          <div className="field">
            <label htmlFor="milestone-name">Name</label>
            <input
              id="milestone-name"
              data-autofocus
              value={nameDraft}
              onChange={(e) => setNameDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && canSaveName) void saveName();
              }}
              placeholder="First complete draft"
            />
          </div>
          <div className="form-actions">
            <button
              className="primary-btn"
              disabled={busy || !canSaveName}
              onClick={() => void saveName()}
            >
              {busy
                ? 'Saving…'
                : naming.versionId
                  ? nameDraft.trim() || !naming.label
                    ? 'Save name'
                    : 'Clear name'
                  : 'Save milestone'}
            </button>
            <button className="ghost-btn" data-close onClick={() => setNaming(null)}>
              Cancel
            </button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
