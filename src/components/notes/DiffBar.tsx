import { useEffect, useMemo, useRef, useState } from 'react';
import { ipc } from '@/lib/ipc';
import { computeNoteDiff, computeTitleDiff } from '@/lib/noteDiff';
import type { Note, Version, VersionMeta } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useToastStore } from '@/stores/toastStore';
import ConfirmDialog from '@/components/shared/ConfirmDialog';

const CAUSE_LABEL: Record<string, string> = {
  edit: 'Edited',
  suggestion: 'Before suggestion',
  tool: 'Before tool write',
  restore: 'Restore',
  milestone: 'Milestone',
};

interface DiffBarProps {
  noteId: string;
  encrypted: boolean;
  currentTitle: string;
  currentBody: string;
  requestedVersionId: string | null;
  refreshKey: string;
  onVersionLoaded: (version: Version | null) => void;
  onClose: () => void;
}

/** In-note diff mode header: picks which previous revision to compare the live
    note against, shows word-change totals (and a title diff if the title
    changed), and lets the user restore that revision. */
export default function DiffBar({
  noteId,
  encrypted,
  currentTitle,
  currentBody,
  requestedVersionId,
  refreshKey,
  onVersionLoaded,
  onClose,
}: DiffBarProps) {
  const [versions, setVersions] = useState<VersionMeta[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(requestedVersionId);
  const [version, setVersion] = useState<Version | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [restoring, setRestoring] = useState(false);

  const selectedRef = useRef(selectedId);
  selectedRef.current = selectedId;
  const latestNoteRef = useRef({ title: currentTitle, body: currentBody });
  latestNoteRef.current = { title: currentTitle, body: currentBody };

  useEffect(() => {
    if (requestedVersionId) setSelectedId(requestedVersionId);
  }, [requestedVersionId]);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const list = await ipc.listVersions(noteId);
        if (cancelled) return;
        setVersions(list);
        setLoaded(true);

        const existing = selectedRef.current;
        if (existing && list.some((v) => v.id === existing)) return;

        if (list.length === 0) {
          setSelectedId(null);
          setVersion(null);
          return;
        }
        // If the newest saved snapshot matches the live note (e.g. saved on
        // close or 30s idle), start on the revision before it so the diff
        // actually shows the last round of edits.
        const first = await ipc.getVersion(list[0].id);
        if (cancelled) return;
        const { title, body } = latestNoteRef.current;
        const firstMatches =
          first.title === title &&
          first.body_md.replace(/\r\n?/g, '\n') === body.replace(/\r\n?/g, '\n');
        if (firstMatches && list.length > 1) {
          setSelectedId(list[1].id);
        } else {
          setSelectedId(list[0].id);
          setVersion(first);
        }
      } catch {
        if (!cancelled) setLoaded(true);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [noteId, refreshKey]);

  useEffect(() => {
    if (!selectedId) {
      setVersion(null);
      return;
    }
    let cancelled = false;
    void ipc
      .getVersion(selectedId)
      .then((v) => {
        if (!cancelled) setVersion(v);
      })
      .catch(() => {
        if (!cancelled) setVersion(null);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedId]);

  useEffect(() => {
    onVersionLoaded(version);
  }, [version, onVersionLoaded]);

  useEffect(() => () => onVersionLoaded(null), [onVersionLoaded]);

  const diffSummary = useMemo(
    () => (version ? computeNoteDiff(version.body_md, currentBody) : null),
    [version, currentBody]
  );
  const titleDiff = useMemo(
    () => (version ? computeTitleDiff(version.title, currentTitle) : []),
    [version, currentTitle]
  );

  const hasChanges = Boolean((diffSummary && diffSummary.ops.length > 0) || titleDiff.length > 0);

  const restore = async () => {
    if (!version) return;
    try {
      await useNotesStore.getState().flushEditor();
      const restored: Note = await ipc.restoreVersion(noteId, version.id);
      useNotesStore.setState({ currentNote: restored, dirty: false });
      setRestoring(false);
    } catch (e) {
      setRestoring(false);
      useToastStore.getState().show(String(e), 'warn');
    }
  };

  return (
    <div className="diff-bar" role="region" aria-label="Diff mode">
      <div className="diff-bar-main">
        {!loaded ? (
          <span className="hint" style={{ flex: 1 }}>
            Loading revisions…
          </span>
        ) : versions.length === 0 ? (
          <span className="hint" style={{ flex: 1 }}>
            {encrypted
              ? 'Encrypted vault notes do not keep version history.'
              : 'No previous revisions yet. Versions are saved when you close a note, pause after editing, or before a suggestion.'}
          </span>
        ) : (
          <>
            <label htmlFor="diff-version-select">Compare current to</label>
            <select
              id="diff-version-select"
              value={selectedId ?? ''}
              onChange={(e) => setSelectedId(e.target.value)}
            >
              {versions.map((v) => (
                <option key={v.id} value={v.id}>
                  {v.label ? `${v.label} — ` : ''}
                  {new Date(v.created_at).toLocaleString()} · {CAUSE_LABEL[v.cause] ?? v.cause}
                </option>
              ))}
            </select>
            {diffSummary && !hasChanges && (
              <span className="hint">No differences from this revision.</span>
            )}
            {diffSummary && hasChanges && (
              <span className="diff-stats" aria-label="Change summary">
                {diffSummary.addedWords > 0 && (
                  <span className="diff-stat-add">+{diffSummary.addedWords} added</span>
                )}
                {diffSummary.removedWords > 0 && (
                  <span className="diff-stat-del">−{diffSummary.removedWords} removed</span>
                )}
                {diffSummary.addedWords === 0 && diffSummary.removedWords === 0 && (
                  <span className="hint">Spacing or formatting changed</span>
                )}
              </span>
            )}
            <span style={{ flex: 1 }} />
            {version && hasChanges && (
              <button className="ghost-btn" onClick={() => setRestoring(true)}>
                Restore this version
              </button>
            )}
          </>
        )}
        <button
          className="icon-btn"
          onClick={onClose}
          aria-label="Exit diff mode"
          title="Exit diff mode"
        >
          ✕
        </button>
      </div>
      {titleDiff.length > 0 && (
        <div className="diff-title-row" aria-label="Title changes">
          <span className="diff-title-label">Title:</span>
          <span className="diff-title-parts">
            {titleDiff.map((part, i) =>
              part.added ? (
                <ins key={i} className="diff-add-inline">
                  {part.text}
                </ins>
              ) : part.removed ? (
                <del key={i} className="diff-del-inline">
                  {part.text}
                </del>
              ) : (
                <span key={i}>{part.text}</span>
              )
            )}
          </span>
        </div>
      )}
      {restoring && version && (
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
