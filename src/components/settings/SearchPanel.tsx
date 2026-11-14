import { useCallback, useEffect, useState } from 'react';
import { ipc, onModelsProgress, onModelsReady } from '@/lib/ipc';
import type { EmbeddingStatus } from '@/lib/types';
import { useStackStore } from '@/stores/stackStore';

export default function SearchPanel() {
  const [status, setStatus] = useState<EmbeddingStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [indexing, setIndexing] = useState(false);
  const status_ = useStackStore((s) => s.status);

  const refresh = useCallback(async () => {
    try {
      setStatus(await ipc.embeddingStatus());
      const idx = await ipc.indexStatus();
      setIndexing(idx.indexing);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
    const un1 = onModelsProgress(() => void refresh());
    const un2 = onModelsReady(() => void refresh());
    const timer = setInterval(() => void refresh(), 5000);
    return () => {
      clearInterval(timer);
      void un1.then((f) => f());
      void un2.then((f) => f());
    };
  }, [refresh, status_]);

  const rebuild = async () => {
    setError(null);
    try {
      await ipc.rebuildIndex();
      setIndexing(true);
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  if (!status) return null;

  return (
    <>
      <h2>Search</h2>
      <p style={{ fontSize: '0.85rem', color: 'var(--text-muted)', marginTop: 0 }}>
        Keyword search (FTS5) always works, even with the engine down. Semantic search adds
        embedding-based recall; it needs the EmbeddingGemma model loaded by the engine.
      </p>
      {error && <p className="form-error">{error}</p>}

      <p className="hint">The embedding model itself is in Settings → Helper models.</p>

      <h3>Index</h3>
      <div className="card">
        <div className="card-sub">
          Notes are chunked and indexed on save. Embeddings are filled in the background when the
          engine has a model; a missing model is a normal state, not an error.
        </div>
        <div className="form-actions">
          <button className="ghost-btn" onClick={() => void rebuild()} disabled={indexing}>
            {indexing ? 'Indexing…' : 'Rebuild embeddings'}
          </button>
        </div>
      </div>
    </>
  );
}
