import { useCallback, useEffect, useState } from 'react';
import { ipc, onModelsProgress, onModelsReady } from '@/lib/ipc';
import type { EmbeddingStatus } from '@/lib/types';
import { useStackStore } from '@/stores/stackStore';

function mb(bytes: number): string {
  return (bytes / 1_000_000).toFixed(0);
}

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

  const download = async () => {
    setError(null);
    try {
      await ipc.downloadEmbeddingModel();
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  const cancel = async () => {
    if (!status?.download_id) return;
    setError(null);
    try {
      await ipc.cancelDownload(status.download_id);
    } catch (e) {
      setError(String(e));
    }
    await refresh();
  };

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

  const restart = async () => {
    setError(null);
    try {
      await ipc.restartBackend(false);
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

      <h3>Embedding model</h3>
      <div className="card">
        <div className="card-row">
          <div className="grow">
            <div className="card-title">
              EmbeddingGemma 2 · 270M{' '}
              {status.engine_has_model ? (
                <span className="badge badge-ok">loaded</span>
              ) : status.model_on_disk ? (
                <span className="badge badge-warn">on disk, not loaded</span>
              ) : (
                <span className="badge">not installed</span>
              )}
            </div>
            <div className="card-sub">
              {status.path
                ? status.using_kitty_copy
                  ? `Using Kitty's copy read-only: ${status.path}`
                  : status.path
                : 'Apache 2.0 · ~160 MB · no sign-in needed'}
            </div>
          </div>
        </div>
        {status.downloading && (
          <div style={{ marginTop: '0.6rem' }}>
            <div className="card-sub">
              Downloading… {mb(status.received)} MB
              {status.total ? ` of ${mb(status.total)} MB` : ''}
            </div>
            <div
              style={{
                height: 6,
                background: 'var(--surface-2)',
                borderRadius: 3,
                marginTop: '0.3rem',
                overflow: 'hidden',
              }}
              role="progressbar"
              aria-valuenow={
                status.total ? Math.round((status.received / status.total) * 100) : undefined
              }
              aria-valuemin={0}
              aria-valuemax={100}
            >
              <div
                style={{
                  height: '100%',
                  width: status.total ? `${(status.received / status.total) * 100}%` : '5%',
                  background: 'var(--accent)',
                }}
              />
            </div>
          </div>
        )}
        {status.restart_needed && (
          <p className="form-ok" style={{ marginTop: '0.6rem' }}>
            The model is installed. Restart the engine to load it (Bacon started this engine, so the
            restart is safe to ask for).
          </p>
        )}
        <div className="form-actions">
          {!status.model_on_disk && !status.downloading && (
            <button className="primary-btn" onClick={() => void download()}>
              {status.partial ? 'Resume download' : 'Download model'}
            </button>
          )}
          {status.downloading && (
            <button className="ghost-btn" onClick={() => void cancel()}>
              Cancel
            </button>
          )}
          {status.restart_needed && (
            <button className="ghost-btn" onClick={() => void restart()}>
              Restart engine
            </button>
          )}
        </div>
      </div>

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
