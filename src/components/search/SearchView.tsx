import { useEffect, useRef, useState } from 'react';
import { ipc } from '@/lib/ipc';
import type { SearchResponse } from '@/lib/types';
import { useNotesStore } from '@/stores/notesStore';
import { useRouteStore } from '@/stores/routeStore';
import { useToastStore } from '@/stores/toastStore';
import { useContextMenu } from '@/components/shared/ContextMenu';

function snippet(text: string, query: string): string {
  const clean = text.replace(/\s+/g, ' ').trim();
  const first = query
    .split(/\s+/)
    .map((t) => t.toLowerCase())
    .find((t) => t.length > 1 && clean.toLowerCase().includes(t));
  if (!first) return clean.slice(0, 220);
  const at = clean.toLowerCase().indexOf(first);
  const start = Math.max(0, at - 80);
  return (start > 0 ? '…' : '') + clean.slice(start, start + 220) + '…';
}

export default function SearchView() {
  const [query, setQuery] = useState('');
  const [scoped, setScoped] = useState(false);
  const [genreId, setGenreId] = useState('');
  const [subjectId, setSubjectId] = useState('');
  const [response, setResponse] = useState<SearchResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const selectedFolderId = useNotesStore((s) => s.selectedFolderId);
  const genres = useNotesStore((s) => s.genres);
  const subjects = useNotesStore((s) => s.sidebarTaxonomy?.subjects ?? []);
  const openNote = useNotesStore((s) => s.openNote);
  const openSource = useNotesStore((s) => s.openSource);
  const goto = useRouteStore((s) => s.goto);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  useEffect(() => {
    if (query.trim().length < 2) {
      setResponse(null);
      return;
    }
    // An answer that arrives after the query changed (or the view closed)
    // belongs to an old query: it is dropped, and does not clear `busy`.
    let current = true;
    const timer = setTimeout(async () => {
      setBusy(true);
      setError(null);
      try {
        const folder = scoped ? selectedFolderId : null;
        const filters =
          genreId || subjectId
            ? {
                genre_id: genreId || null,
                subject_ids: subjectId ? [subjectId] : [],
              }
            : null;
        const found = await ipc.search(query.trim(), folder, 30, filters);
        if (current) setResponse(found);
      } catch (e) {
        if (current) setError(String(e));
      } finally {
        if (current) setBusy(false);
      }
    }, 300);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [query, scoped, selectedFolderId, genreId, subjectId]);

  // Right-click on a result: open it, or (a note) open it in a new window.
  const hitsRef = useRef<HTMLUListElement>(null);
  useContextMenu(hitsRef, (ctx) => {
    const id = ctx.target.closest<HTMLElement>('[data-chunk-id]')?.dataset.chunkId;
    const hit = response?.hits.find((h) => h.chunk_id === id);
    if (!hit) return null;
    const noteId = hit.note_id;
    return {
      groups: [
        [
          { kind: 'item', label: 'Open', run: () => void openHit(hit.note_id, hit.source_id) },
          ...(noteId
            ? [
                {
                  kind: 'item' as const,
                  label: 'Open in new window',
                  run: () =>
                    void ipc
                      .newWindow(noteId)
                      .catch((e) => useToastStore.getState().show(String(e), 'warn')),
                },
              ]
            : []),
        ],
      ],
      clipboard: false,
      selectAll: false,
    };
  });

  const openHit = async (noteId: string | null, sourceId: string | null) => {
    if (noteId) {
      await openNote(noteId);
      goto('notes');
    } else if (sourceId) {
      await openSource(sourceId);
      goto('notes');
    }
  };

  return (
    <div className="content" style={{ padding: '1rem 1.25rem', overflowY: 'auto' }}>
      <div
        className="field-row"
        style={{ marginBottom: '0.75rem', flexWrap: 'wrap', gap: '0.5rem' }}
      >
        <input
          ref={inputRef}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search notes and sources…"
          aria-label="Search the library"
          style={{ flex: 1, minWidth: '14rem', fontSize: '1rem' }}
        />
        <select
          className="filter-select"
          value={genreId}
          aria-label="Filter results by genre"
          onChange={(e) => setGenreId(e.target.value)}
        >
          <option value="">All genres</option>
          {genres.map((g) => (
            <option key={g.id} value={g.id}>
              {g.name}
            </option>
          ))}
        </select>
        {subjects.length > 0 && (
          <select
            className="filter-select"
            value={subjectId}
            aria-label="Filter results by subject"
            onChange={(e) => setSubjectId(e.target.value)}
          >
            <option value="">All subjects</option>
            {subjects.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        )}
        <label className="field-row" style={{ fontSize: '0.82rem', whiteSpace: 'nowrap' }}>
          <input type="checkbox" checked={scoped} onChange={(e) => setScoped(e.target.checked)} />
          Current folder only
        </label>
      </div>
      {response && !response.embedding_available && (
        <p className="hint" style={{ fontSize: '0.8rem', color: 'var(--text-muted)' }}>
          Keyword search only — no embedding model is loaded.{' '}
          <button
            style={{ textDecoration: 'underline', padding: 0 }}
            onClick={() => goto('settings', 'search')}
          >
            Set up semantic search
          </button>
        </p>
      )}
      {busy && <p className="hint">Searching…</p>}
      {error && <p className="form-error">{error}</p>}
      {response && response.hits.length === 0 && !busy && query.trim().length >= 2 && (
        <div className="empty-state">Nothing in the library matches.</div>
      )}
      <ul className="note-list" style={{ padding: 0 }} ref={hitsRef}>
        {response?.hits.map((hit) => (
          <li key={hit.chunk_id}>
            <button
              data-chunk-id={hit.chunk_id}
              className="note-row"
              style={{ flexDirection: 'column', alignItems: 'stretch', gap: '0.2rem' }}
              onClick={() => void openHit(hit.note_id, hit.source_id)}
            >
              <span className="card-row">
                <span className="note-title">
                  {hit.title || 'Untitled'}
                  {hit.source_id && (
                    <span className="badge" style={{ marginLeft: '0.4rem' }}>
                      source
                    </span>
                  )}
                  {hit.page != null && (
                    <span className="badge" style={{ marginLeft: '0.4rem' }}>
                      p. {hit.page}
                    </span>
                  )}
                  {hit.read_by === 'vision' && (
                    <span className="badge" style={{ marginLeft: '0.4rem' }}>
                      vision
                    </span>
                  )}
                  {hit.genre_name && (
                    <span className="badge" style={{ marginLeft: '0.4rem' }}>
                      {hit.genre_name}
                    </span>
                  )}
                  {(hit.subjects ?? []).slice(0, 2).map((sub) => (
                    <span key={sub} className="badge" style={{ marginLeft: '0.3rem' }}>
                      {sub}
                    </span>
                  ))}
                </span>
              </span>
              <span className="card-sub" style={{ whiteSpace: 'normal' }}>
                {snippet(hit.text, query)}
              </span>
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
