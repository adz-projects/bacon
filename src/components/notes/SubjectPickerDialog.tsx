import { useMemo, useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import { useNotesStore } from '@/stores/notesStore';

export default function SubjectPickerDialog({
  title = 'Subjects',
  assignedIds,
  maxAllowed = 4,
  onAdd,
  onRemove,
  onClose,
}: {
  title?: string;
  assignedIds: string[];
  maxAllowed?: number;
  onAdd: (subjectId: string) => Promise<void>;
  onRemove?: (subjectId: string) => Promise<void>;
  onClose: () => void;
}) {
  const subjects = useNotesStore((s) => s.subjects);
  const createSubject = useNotesStore((s) => s.createSubject);
  const [query, setQuery] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const assigned = useMemo(() => new Set(assignedIds), [assignedIds]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return subjects;
    return subjects.filter(
      (s) =>
        s.name.toLowerCase().includes(q) ||
        s.description.toLowerCase().includes(q) ||
        s.aliases.some((a) => a.toLowerCase().includes(q))
    );
  }, [subjects, query]);

  const exactMatch = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return true;
    return subjects.some(
      (s) => s.name.toLowerCase() === q || s.aliases.some((a) => a.toLowerCase() === q)
    );
  }, [subjects, query]);

  const toggle = async (subjectId: string) => {
    setBusy(true);
    setError(null);
    try {
      if (assigned.has(subjectId)) {
        if (onRemove) await onRemove(subjectId);
      } else {
        if (assignedIds.length >= maxAllowed) {
          setError(`An item can carry at most ${maxAllowed} subjects.`);
          setBusy(false);
          return;
        }
        await onAdd(subjectId);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const createAndAdd = async () => {
    const name = query.trim();
    if (!name) return;
    if (assignedIds.length >= maxAllowed) {
      setError(`An item can carry at most ${maxAllowed} subjects.`);
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const created = await createSubject(name);
      await onAdd(created.id);
      setQuery('');
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog title={title} onClose={onClose}>
      <p className="hint" style={{ marginTop: 0 }}>
        Choose up to {maxAllowed} subjects. Topics you add are locked against automatic changes.
      </p>
      <div className="field-row" style={{ marginBottom: '0.6rem' }}>
        <input
          data-autofocus
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search or create a subject…"
          aria-label="Search or create a subject"
          onKeyDown={(e) => {
            if (e.key === 'Enter' && query.trim() && !exactMatch) {
              e.preventDefault();
              void createAndAdd();
            }
          }}
        />
        {query.trim() && !exactMatch && (
          <button
            type="button"
            className="primary-btn"
            disabled={busy}
            onClick={() => void createAndAdd()}
          >
            Create “{query.trim()}”
          </button>
        )}
      </div>
      <div className="subject-picker-list">
        {filtered.map((s) => {
          const isOn = assigned.has(s.id);
          return (
            <button
              key={s.id}
              type="button"
              disabled={busy || (!isOn && assignedIds.length >= maxAllowed)}
              className={`subject-option${isOn ? ' selected' : ''}`}
              onClick={() => void toggle(s.id)}
              aria-pressed={isOn}
            >
              <div className="subject-option-top">
                <span>
                  {isOn ? '✓ ' : ''}
                  <strong>{s.name}</strong>
                </span>
                <span className="hint">{s.item_count}</span>
              </div>
              {s.description && <div className="subject-option-desc">{s.description}</div>}
            </button>
          );
        })}
        {filtered.length === 0 && (
          <p className="hint">
            {query.trim() ? 'No matching subjects — press Create above.' : 'No subjects yet.'}
          </p>
        )}
      </div>
      {error && <p className="form-error">{error}</p>}
      <div className="form-actions">
        <button type="button" className="primary-btn" data-close onClick={onClose}>
          Done
        </button>
      </div>
    </Dialog>
  );
}
