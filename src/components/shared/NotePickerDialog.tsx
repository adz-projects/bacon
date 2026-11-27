import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { ipc } from '@/lib/ipc';
import type { MentionCandidate } from '@/lib/types';
import Dialog from './Dialog';

interface NotePickerDialogProps {
  title: string;
  /** What choosing does, for the hint under the field. */
  hint: string;
  confirmLabel: string;
  /** Shown first when nothing is typed (the note open beside the panel). */
  preferred?: { id: string; title: string } | null;
  onPick: (noteId: string, title: string) => void;
  onClose: () => void;
}

const SEARCH_DELAY_MS = 150;

/** Choose an existing note by title (newest first; never the vault). */
export default function NotePickerDialog({
  title,
  hint,
  confirmLabel,
  preferred = null,
  onPick,
  onClose,
}: NotePickerDialogProps) {
  const [query, setQuery] = useState('');
  const [found, setFound] = useState<MentionCandidate[]>([]);
  const [active, setActive] = useState(0);
  const seq = useRef(0);

  useEffect(() => {
    const mine = ++seq.current;
    const timer = setTimeout(() => {
      void ipc
        .mentionCandidates(query.trim())
        .then((all) => {
          if (mine !== seq.current) return;
          let notes = all.filter((c) => c.kind === 'note');
          if (!query.trim() && preferred) {
            notes = [
              { id: preferred.id, title: preferred.title, kind: 'note', folder: 'open now' },
              ...notes.filter((n) => n.id !== preferred.id),
            ];
          }
          setFound(notes);
          setActive(0);
        })
        .catch(() => mine === seq.current && setFound([]));
    }, SEARCH_DELAY_MS);
    return () => clearTimeout(timer);
  }, [query, preferred]);

  const choose = (c: MentionCandidate | undefined) => {
    if (c) onPick(c.id, c.title);
  };

  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive((i) => Math.min(i + 1, found.length - 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive((i) => Math.max(i - 1, 0));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      choose(found[active]);
    }
  };

  return (
    <Dialog title={title} onClose={onClose}>
      <input
        data-autofocus
        className="note-picker-input"
        value={query}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={onKey}
        placeholder="Find a note by title…"
        aria-label="Note title"
        aria-controls="note-picker-list"
        aria-activedescendant={found[active] ? `note-pick-${found[active].id}` : undefined}
      />
      <p className="hint" style={{ margin: '0.35rem 0' }}>
        {hint}
      </p>
      <ul className="note-picker-list" id="note-picker-list" role="listbox" aria-label="Notes">
        {found.length === 0 && <li className="empty-state">No note matches.</li>}
        {found.map((c, i) => (
          <li
            key={c.id}
            id={`note-pick-${c.id}`}
            role="option"
            aria-selected={i === active}
            className={i === active ? 'active' : ''}
            onMouseEnter={() => setActive(i)}
            onMouseDown={(e) => {
              e.preventDefault();
              choose(c);
            }}
          >
            <span className="note-picker-title">{c.title || 'Untitled'}</span>
            <span className="hint">{c.folder}</span>
          </li>
        ))}
      </ul>
      <div className="form-actions" style={{ marginTop: '0.6rem' }}>
        <button
          className="primary-btn"
          disabled={!found[active]}
          onClick={() => choose(found[active])}
        >
          {confirmLabel}
        </button>
        <button className="ghost-btn" data-close onClick={onClose}>
          Cancel
        </button>
      </div>
    </Dialog>
  );
}
