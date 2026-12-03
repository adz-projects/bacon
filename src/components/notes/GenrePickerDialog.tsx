import { useMemo, useState } from 'react';
import Dialog from '@/components/shared/Dialog';
import { useNotesStore } from '@/stores/notesStore';
import type { GenreInfo } from '@/lib/types';

export default function GenrePickerDialog({
  title = 'Choose genre',
  currentGenreId = null,
  onPick,
  onClose,
}: {
  title?: string;
  currentGenreId?: string | null;
  onPick: (genreId: string, schemaType?: string | null) => Promise<void>;
  onClose: () => void;
}) {
  const genres = useNotesStore((s) => s.genres);
  const [query, setQuery] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const grouped = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const families = new Map<string, GenreInfo[]>();
    for (const g of genres) {
      if (
        needle &&
        !g.name.toLowerCase().includes(needle) &&
        !g.definition.toLowerCase().includes(needle) &&
        !g.family.toLowerCase().includes(needle)
      ) {
        continue;
      }
      const list = families.get(g.family) ?? [];
      list.push(g);
      families.set(g.family, list);
    }
    return Array.from(families.entries());
  }, [genres, query]);

  const choose = async (genreId: string) => {
    setBusy(true);
    setError(null);
    try {
      await onPick(genreId);
      onClose();
    } catch (e) {
      setError(String(e));
      setBusy(false);
    }
  };

  return (
    <Dialog title={title} onClose={onClose}>
      <div className="field">
        <input
          data-autofocus
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Filter genres…"
          aria-label="Filter genres"
        />
      </div>
      <div className="genre-picker-list">
        {grouped.map(([family, list]) => (
          <div key={family} className="genre-family-group">
            <div className="genre-family-heading">{family}</div>
            {list.map((g) => (
              <button
                key={g.id}
                type="button"
                disabled={busy}
                className={`genre-option${currentGenreId === g.id ? ' selected' : ''}`}
                onClick={() => void choose(g.id)}
              >
                <div className="genre-option-top">
                  <strong>{g.name}</strong>
                  <span className="genre-schema-badge">{g.default_schema_type}</span>
                </div>
                <div className="genre-option-def">{g.definition}</div>
              </button>
            ))}
          </div>
        ))}
        {grouped.length === 0 && <p className="hint">No genres match “{query}”.</p>}
      </div>
      {error && <p className="form-error">{error}</p>}
      <div className="form-actions">
        <button type="button" className="ghost-btn" data-close onClick={onClose}>
          Cancel
        </button>
      </div>
    </Dialog>
  );
}
