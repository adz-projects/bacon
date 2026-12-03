import { useEffect, useRef, type RefObject } from 'react';
import FloatingPanel from './editor/FloatingPanel';
import type { ItemClassification, ItemSubjectView } from '@/lib/types';

function formatSetBy(setBy: string): string {
  if (setBy === 'user') return 'Set by you';
  if (setBy === 'import') return 'From imported metadata';
  if (setBy === 'migration') return 'Migrated from tag';
  if (setBy === 'model:mcp') return 'Suggested via MCP';
  return setBy.startsWith('model:') ? `Set by ${setBy.slice(6)}` : `Set by ${setBy}`;
}

export default function WhyPopover({
  anchorRef,
  onClose,
  kind,
  classification,
  subject,
  onConfirm,
  onChangeGenre,
  onMakePrimary,
  onRemove,
}: {
  anchorRef: RefObject<HTMLElement>;
  onClose: () => void;
  kind: 'genre' | 'subject';
  classification?: ItemClassification | null;
  subject?: ItemSubjectView | null;
  onConfirm: () => Promise<void>;
  onChangeGenre?: () => void;
  onMakePrimary?: () => Promise<void>;
  onRemove?: () => Promise<void>;
}) {
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };
    const onClick = (e: MouseEvent) => {
      const target = e.target as Node;
      if (!anchorRef.current?.contains(target) && !panelRef.current?.contains(target)) {
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener('mousedown', onClick);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('mousedown', onClick);
    };
  }, [anchorRef, onClose]);

  const setBy = kind === 'genre' ? classification?.set_by : subject?.set_by;
  const confirmedAt = kind === 'genre' ? classification?.confirmed_at : subject?.confirmed_at;
  const confidence = kind === 'genre' ? classification?.confidence : subject?.confidence;
  const reason = kind === 'genre' ? classification?.reason : subject?.reason;
  const date = kind === 'genre' ? classification?.updated_at : subject?.assigned_at;
  const canConfirm = !!setBy && setBy !== 'user' && !confirmedAt;

  return (
    <FloatingPanel
      anchorRef={anchorRef}
      panelRef={panelRef}
      below
      className="why-popover"
      role="dialog"
      ariaLabel={kind === 'genre' ? 'Why this genre' : 'Why this subject'}
    >
      <div className="why-title">
        <strong>{kind === 'genre' ? classification?.genre_name : subject?.name}</strong>
        {kind === 'genre' && classification && (
          <span className="genre-schema-badge">
            {classification.schema_type}
            {classification.main_entity_type ? ` · ${classification.main_entity_type}` : ''}
          </span>
        )}
      </div>
      {kind === 'subject' && subject?.description && (
        <p className="why-desc">{subject.description}</p>
      )}
      <div className="why-meta">
        <span>{setBy ? formatSetBy(setBy) : 'Unassigned'}</span>
        {confidence !== undefined && setBy !== 'user' && (
          <span> · {Math.round(confidence * 100)}%</span>
        )}
        {date && <span> · {new Date(date).toLocaleDateString()}</span>}
      </div>
      {reason && <p className="why-reason">“{reason}”</p>}
      <div className="why-actions">
        {canConfirm && (
          <button
            type="button"
            className="primary-btn"
            onClick={() => void onConfirm().then(onClose)}
          >
            Confirm
          </button>
        )}
        {kind === 'subject' && subject && !subject.is_primary && onMakePrimary && (
          <button
            type="button"
            className="ghost-btn"
            onClick={() => void onMakePrimary().then(onClose)}
          >
            ★ Make primary
          </button>
        )}
        {kind === 'genre' && onChangeGenre && (
          <button
            type="button"
            className="ghost-btn"
            onClick={() => {
              onClose();
              onChangeGenre();
            }}
          >
            Change…
          </button>
        )}
        {kind === 'subject' && onRemove && (
          <button
            type="button"
            className="ghost-btn danger-text"
            onClick={() => void onRemove().then(onClose)}
          >
            Remove
          </button>
        )}
      </div>
    </FloatingPanel>
  );
}
